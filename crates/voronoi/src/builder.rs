// SPDX-License-Identifier:BSL-1.0

// Boost.Polygon library voronoi_builder.hpp

//          Copyright Andrii Sydorchuk 2010-2012.
// Distributed under the Boost Software License, Version 1.0.
//    (See accompanying file LICENSE_1_0.txt or copy at
//          http://www.boost.org/LICENSE_1_0.txt)

// See http://www.boost.org for updates, documentation, and revision history of C++ code..

// Ported from C++ boost 1.76.0 to Rust in 2020/2021 by Eadf (github.com/eadf)

//! Contains the builder code.

use crate::beach_line as vb;
use crate::circle_event as vc;
use crate::diagram as vd;
use crate::end_point as vep;
use crate::predicate as vp;
use crate::site_event as vse;

use crate::{
    BvError, InputType,
    geometry::{Line, Point},
};

use crate::{
    beach_line::{BeachLineNodeKey as Key, END},
    site_event::SiteEvent,
};
use std::collections::BinaryHeap;

/// The sweepline algorithm implementation to compute Voronoi diagram of
/// points and non-intersecting segments (excluding endpoints).
/// Complexity - O(N*logN), memory usage - O(N), where N is the total number
/// of input geometries.
///
/// CONTRACT:
/// 1) Input geometries should be of signed integer type (e.g. i32, i64).
/// 2) Input geometries should never intersect except at their endpoints.
///
/// IMPLEMENTATION DETAILS:
/// Each input point creates one input site. Each input segment creates three
/// input sites: two for its endpoints and one for the segment itself (this is
/// made to simplify output construction). All the site objects are constructed
/// and sorted at the algorithm initialization step. Priority queue is used to
/// dynamically hold circle events. At each step of the algorithm execution the
/// leftmost event is retrieved by comparing the current site event and the
/// topmost element from the circle event queue. A threaded AVL tree
/// holds the beach line. The keys
/// correspond to the neighboring sites that form a bisector and values map to
/// the corresponding Voronoi edges in the output data structure.
pub struct Builder<I: InputType> {
    pub(crate) site_events_: Vec<vse::SiteEvent<I>>,
    circle_events_: vc::CircleEventQueue,
    end_points_: BinaryHeap<vep::EndPointPair<I>>,
    pub(crate) beach_line_: vb::BeachLine<I>,
    // The number of input sites if points and segments are counted as one.
    // (segments generate three site events so we can't use the length of the list)
    index_: u32,
    segments_added_: bool, // make sure eventual vertices are added before segments
}

impl<I: InputType> Default for Builder<I> {
    fn default() -> Self {
        Self {
            site_events_: Vec::new(),
            beach_line_: vb::BeachLine::default(),
            index_: 0,
            end_points_: BinaryHeap::new(),
            circle_events_: vc::CircleEventQueue::default(),
            segments_added_: false,
        }
    }
}

impl<I: InputType> Builder<I> {
    /// Inserts vertices.
    /// This should be done before inserting segments.
    /// This method accepts iterators of anything that implements `Into<orca_voronoi::prelude::Point>`
    pub fn with_vertices<T, IT>(mut self, vertices: T) -> Result<Self, BvError>
    where
        T: IntoIterator<Item = IT>,
        IT: Copy + Into<Point<I>>,
    {
        if self.segments_added_ {
            return Err(BvError::VerticesGoesFirst(
                "Vertices should be added before segments".to_string(),
            ));
        }
        for v in vertices.into_iter().map(|v| -> Point<I> { v.into() }) {
            let mut s = vse::SiteEvent::<I>::new(vse::Site::Point(v), self.index_);
            s.or_source_category(vd::ColorBits::SINGLE_POINT__BIT);
            self.site_events_.push(s);
            self.index_ += 1;
        }
        Ok(self)
    }

    /// Inserts segments.
    /// This should be done after inserting vertices.
    /// This method accepts iterators of anything that implements `Into<orca_voronoi::prelude::Line>`
    pub fn with_segments<T, IT>(mut self, segments: T) -> Result<Self, BvError>
    where
        T: IntoIterator<Item = IT>,
        IT: Copy + Into<Line<I>>,
    {
        type Cb = vd::ColorBits;
        for line in segments.into_iter().map(|s| -> Line<I> { s.into() }) {
            // Boost emits all three sites even after narrowing collapses
            // the endpoints. Sorting decides which category survives.
            for (p, category) in [
                (line.start, Cb::SEGMENT_START_POINT__BIT),
                (line.end, Cb::SEGMENT_END_POINT__BIT),
            ] {
                let mut event = SiteEvent::new(vse::Site::Point(p), self.index_);
                event.or_source_category(category);
                self.site_events_.push(event);
            }
            let (site, category) = if line.start == line.end {
                (vse::Site::Point(line.start), Cb::REVERSE_SEGMENT)
            } else if vp::point_comparison::point_comparison(line.start, line.end) {
                (vse::Site::from(line), Cb::INITIAL_SEGMENT)
            } else {
                (vse::Site::from(line).reverse(), Cb::REVERSE_SEGMENT)
            };
            let mut se = SiteEvent::new(site, self.index_);
            se.or_source_category(category);
            self.site_events_.push(se);
            self.index_ += 1;
        }
        self.segments_added_ = true;
        Ok(self)
    }

    /// Run sweep-line algorithm and fill output data structure.
    pub fn build(mut self) -> Result<vd::Diagram, BvError> {
        let mut out = vd::Diagram::new(self.site_events_.len());
        crate::site_sort::sort(&mut self.site_events_);
        self.site_events_.dedup();
        for (i, s) in self.site_events_.iter_mut().enumerate() {
            s.set_sorted_index(i as u32)
        }
        if self.site_events_.len() < 2 {
            if let Some(site) = self.site_events_.first() {
                out.process_single_site_(site)
            }
            return Ok(out);
        }
        let first = self.site_events_[0];
        let mut i = self
            .site_events_
            .iter()
            .take_while(|s| s.x0() == first.x0() && s.is_vertical())
            .count();
        if i == 1 {
            self.arc(first, first, self.site_events_[1], END, &mut out);
            i += 1
        } else {
            for pair in self.site_events_[..i].windows(2) {
                let edge = out.insert_new_edge_2_(pair[0], pair[1]).0;
                self.beach_line_
                    .insert(END, Key(pair[0], pair[1]), Some(edge));
            }
        }
        while i < self.site_events_.len() || !self.circle_events_.is_empty() {
            if self.site_events_.get(i).is_some_and(|s| {
                self.circle_events_
                    .peek()
                    .is_none_or(|e| vp::event_comparison_predicate::event_comparison_bif(s, e))
            }) {
                i = self.site(i, &mut out)
            } else {
                self.circle(&mut out)
            }
            self.circle_events_.pop_inactive_at_top()
        }
        out.finish();
        Ok(out)
    }
    fn arc(
        &mut self,
        a: SiteEvent<I>,
        b: SiteEvent<I>,
        s: SiteEvent<I>,
        pos: usize,
        out: &mut vd::Diagram,
    ) -> usize {
        let (left, right) = out.insert_new_edge_2_(b, s);
        let mut inverse = s;
        if s.is_segment() {
            inverse.inverse();
        }
        let mut h = self.beach_line_.insert(pos, Key(inverse, b), Some(right));
        if s.is_segment() {
            h = self.beach_line_.insert(h, Key(s, inverse), None);
            self.end_points_.push(vep::EndPointPair::new(s.point1(), h));
        }
        self.beach_line_.insert(h, Key(a, s), Some(left))
    }
    fn site(&mut self, mut i: usize, out: &mut vd::Diagram) -> usize {
        let first = self.site_events_[i];
        if !first.is_segment() {
            while self
                .end_points_
                .peek()
                .is_some_and(|e| e.site() == first.point0())
            {
                self.beach_line_
                    .remove(*self.end_points_.pop().unwrap().beachline_index());
            }
        }
        let mut right = self.beach_line_.lower_bound(first);
        loop {
            let mut s = self.site_events_[i];
            i += 1;
            let left = if right == END {
                self.beach_line_.last
            } else {
                self.beach_line_.nodes[right].prev
            };
            let a = if left != END {
                self.beach_line_.nodes[left].key.1
            } else {
                self.beach_line_.nodes[right].key.0
            };
            let b = if right != END {
                self.beach_line_.nodes[right].key.0
            } else {
                a
            };
            if left != END && right != END {
                self.cancel(right)
            }
            let h = self.arc(a, b, s, right, out);
            if left != END {
                self.activate(self.beach_line_.nodes[left].key.0, a, s, h)
            }
            if right != END {
                if s.is_segment() {
                    s.inverse();
                }
                self.activate(s, b, self.beach_line_.nodes[right].key.1, right)
            }
            right = h;
            if !first.is_segment()
                || !self
                    .site_events_
                    .get(i)
                    .is_some_and(|t| t.is_segment() && t.point0() == first.point0())
            {
                return i;
            }
        }
    }
    fn circle(&mut self, out: &mut vd::Diagram) {
        let e = self.circle_events_.peek().unwrap();
        let nodes = &mut self.beach_line_.nodes;
        let j = e.beach_line_index();
        let i = nodes[j].prev;
        let a = nodes[i].key.0;
        let mut c = nodes[j].key.1;
        if !a.is_segment() && c.is_segment() && c.point1() == a.point0() {
            c.inverse();
        }
        nodes[i].key.1 = c;
        nodes[i].edge = Some(
            out.insert_new_edge_5_(a, c, e, nodes[i].edge.unwrap(), nodes[j].edge.unwrap())
                .0,
        );
        let (p, n) = (nodes[i].prev, nodes[j].next);
        self.beach_line_.remove(j);
        self.circle_events_.pop_and_destroy();
        if p != END {
            self.cancel(i);
            self.activate(self.beach_line_.nodes[p].key.0, a, c, i)
        }
        if n != END {
            self.cancel(n);
            self.activate(a, c, self.beach_line_.nodes[n].key.1, n)
        }
    }
    fn cancel(&mut self, i: usize) {
        self.circle_events_
            .deactivate(self.beach_line_.nodes[i].event.take())
    }
    fn activate(&mut self, a: SiteEvent<I>, b: SiteEvent<I>, c: SiteEvent<I>, i: usize) {
        if let Some(e) = vp::circle_formation_predicate::circle_formation(&a, &b, &c, i) {
            self.beach_line_.nodes[i].event = Some(self.circle_events_.associate_and_push(e))
        }
    }
}
