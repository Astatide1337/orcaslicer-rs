// SPDX-License-Identifier:BSL-1.0

// Boost.Polygon library detail/voronoi_structures.hpp header file

//          Copyright Andrii Sydorchuk 2010-2012.
// Distributed under the Boost Software License, Version 1.0.
//    (See accompanying file LICENSE_1_0.txt or copy at
//          http://www.boost.org/LICENSE_1_0.txt)

// See http://www.boost.org for updates, documentation, and revision history of C++ code.

// Ported from C++ boost 1.76.0 to Rust in 2020/2021, 2025 by Eadf (github.com/eadf)

//! Threaded AVL tree. The comparator is valid only for a fresh search key.
//! Insertions use the known successor and circle events update a key in
//! place. Rotations and deletion move links, never the surviving handles.
use crate::{
    InputType, circle_event::CircleEventIndex, diagram::EdgeIndex,
    predicate::node_comparison_predicate::node_comparison, site_event::SiteEvent,
};
pub type BeachLineIndex = usize;
pub const END: usize = usize::MAX;
#[derive(Clone, Copy, Debug)]
pub struct BeachLineNodeKey<I: InputType>(pub SiteEvent<I>, pub SiteEvent<I>);
impl<I: InputType> BeachLineNodeKey<I> {
    pub fn left_site(&self) -> &SiteEvent<I> {
        &self.0
    }
    pub fn right_site(&self) -> &SiteEvent<I> {
        &self.1
    }
}
pub struct Node<I: InputType> {
    pub key: BeachLineNodeKey<I>,
    pub edge: Option<EdgeIndex>,
    pub event: Option<CircleEventIndex>,
    pub prev: usize,
    pub next: usize,
    parent: usize,
    child: [usize; 2],
    height: i16,
}
pub struct BeachLine<I: InputType> {
    pub nodes: Vec<Node<I>>,
    root: usize,
    pub last: usize,
    free: usize,
}
impl<I: InputType> Default for BeachLine<I> {
    fn default() -> Self {
        Self {
            nodes: vec![],
            root: END,
            last: END,
            free: END,
        }
    }
}
impl<I: InputType> BeachLine<I> {
    pub fn lower_bound(&self, site: SiteEvent<I>) -> usize {
        let key = BeachLineNodeKey(site, site);
        let mut i = self.root;
        let mut answer = END;
        while i != END {
            let node = &self.nodes[i];
            let less = node_comparison(&node.key, &key);
            if !less {
                answer = i
            }
            i = node.child[less as usize];
        }
        answer
    }
    fn height(&self, i: usize) -> i16 {
        if i == END { 0 } else { self.nodes[i].height }
    }
    fn balance(&self, i: usize) -> i16 {
        let [l, r] = self.nodes[i].child;
        self.height(r) - self.height(l)
    }
    fn update(&mut self, i: usize) {
        let [l, r] = self.nodes[i].child;
        self.nodes[i].height = 1 + self.height(r).max(self.height(l))
    }
    fn link(&mut self, p: usize, d: usize, i: usize) {
        if p == END {
            self.root = i
        } else {
            self.nodes[p].child[d] = i
        }
        if i != END {
            self.nodes[i].parent = p
        }
    }
    fn replace(&mut self, i: usize, j: usize) {
        let p = self.nodes[i].parent;
        self.link(p, (p != END && self.nodes[p].child[1] == i) as usize, j);
    }
    fn rotate(&mut self, i: usize, d: usize) -> usize {
        let j = self.nodes[i].child[d];
        let b = self.nodes[j].child[1 - d];
        self.replace(i, j);
        self.link(i, d, b);
        self.link(j, 1 - d, i);
        self.update(i);
        self.update(j);
        j
    }
    fn fix(&mut self, mut i: usize, inserting: bool) {
        while i != END {
            let old_height = self.nodes[i].height;
            let b = self.balance(i);
            if b.abs() > 1 {
                let d = (b > 0) as usize;
                let j = self.nodes[i].child[d];
                if b * self.balance(j) < 0 {
                    self.rotate(j, 1 - d);
                }
                i = self.rotate(i, d);
            } else {
                self.update(i);
            }
            if inserting && old_height == self.nodes[i].height {
                break;
            }
            i = self.nodes[i].parent;
        }
    }
    pub fn insert(
        &mut self,
        next: usize,
        key: BeachLineNodeKey<I>,
        edge: Option<EdgeIndex>,
    ) -> usize {
        let prev = if next == END {
            self.last
        } else {
            self.nodes[next].prev
        };
        let node = Node {
            key,
            edge,
            event: None,
            prev,
            next,
            parent: END,
            child: [END; 2],
            height: 1,
        };
        let i = if self.free == END {
            self.nodes.push(node);
            self.nodes.len() - 1
        } else {
            let i = self.free;
            self.free = self.nodes[i].next;
            self.nodes[i] = node;
            i
        };
        if prev != END {
            self.nodes[prev].next = i
        }
        if next != END {
            self.nodes[next].prev = i
        } else {
            self.last = i
        }
        let (p, d) = if next != END && self.nodes[next].child[0] == END {
            (next, 0)
        } else {
            (prev, 1)
        };
        self.link(p, d, i);
        self.fix(p, true);
        i
    }
    pub fn remove(&mut self, i: usize) {
        let Node {
            prev,
            next,
            parent,
            child: [l, r],
            ..
        } = self.nodes[i];
        if prev != END {
            self.nodes[prev].next = next
        }
        if next != END {
            self.nodes[next].prev = prev
        } else {
            self.last = prev
        }
        if l == END || r == END {
            self.replace(i, l.min(r));
            self.fix(parent, false)
        } else {
            let p = self.nodes[next].parent;
            if p != i {
                self.replace(next, self.nodes[next].child[1]);
                self.link(next, 1, r)
            }
            self.replace(i, next);
            self.link(next, 0, l);
            self.fix(if p == i { next } else { p }, false);
        }
        self.nodes[i].next = self.free;
        self.free = i
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{geometry::Point, site_event::Site};
    fn check(tree: &BeachLine<i32>, i: usize, parent: usize, order: &mut Vec<usize>) -> i16 {
        if i == END {
            return 0;
        }
        let node = &tree.nodes[i];
        assert_eq!(node.parent, parent);
        let l = check(tree, node.child[0], i, order);
        order.push(i);
        let r = check(tree, node.child[1], i, order);
        assert!((l - r).abs() <= 1);
        assert_eq!(node.height, 1 + l.max(r));
        node.height
    }
    #[test]
    fn rotations_preserve_handles_and_neighbor_links() {
        let mut tree = BeachLine::default();
        let mut sequence = vec![];
        let mut seed = 255u32;
        for j in 0..2000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            if j < 1000 && j % 3 != 2 {
                let at = seed as usize % (sequence.len() + 1);
                let site = SiteEvent::new(Site::Point(Point::new(j, 0)), j as u32);
                let h = tree.insert(
                    sequence.get(at).copied().unwrap_or(END),
                    BeachLineNodeKey(site, site),
                    None,
                );
                sequence.insert(at, h);
            } else if !sequence.is_empty() {
                let at = seed as usize % sequence.len();
                tree.remove(sequence.remove(at));
            } else {
                break;
            }
            let mut order = Vec::new();
            check(&tree, tree.root, END, &mut order);
            assert_eq!(sequence, order);
            assert_eq!(tree.last, order.last().copied().unwrap_or(END));
            for (k, &id) in order.iter().enumerate() {
                assert_eq!(tree.nodes[id].prev, if k == 0 { END } else { order[k - 1] });
                assert_eq!(
                    tree.nodes[id].next,
                    order.get(k + 1).copied().unwrap_or(END)
                );
            }
        }
        assert!(sequence.is_empty());
    }
}
