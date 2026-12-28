// SPDX-License-Identifier:BSL-1.0

// Boost.Polygon library voronoi_diagram.hpp

//          Copyright Andrii Sydorchuk 2010-2012.
// Distributed under the Boost Software License, Version 1.0.
//    (See accompanying file LICENSE_1_0.txt or copy at
//          http://www.boost.org/LICENSE_1_0.txt)

// See http://www.boost.org for updates, documentation, and revision history of C++ code.

// Ported from C++ boost 1.76.0 to Rust in 2020/2021, 2025 by Eadf (github.com/eadf)

//! Index-based half-edge topology for the completed diagram.
//! See <https://www.boost.org/doc/libs/1_84_0/libs/polygon/doc/voronoi_diagram.htm> for diagram description.

mod cell_impl;
mod colorbits_impl;
mod diagram_cell_impl;
mod diagram_edge_impl;
mod diagram_impl;
mod diagram_vertex_impl;
mod edge_impl;
mod iterator_impl;
mod trait_impl;
mod vertex_impl;

/// Typed newtype for voronoi `Source` indices
#[derive(Copy, Clone, Hash, PartialEq, Eq, Default)]
pub struct SourceIndex(pub(crate) u32);

// Keep the zero-based external index while fitting optional links in four bytes.
macro_rules! index {
    ($name:ident) => {
        #[derive(Copy, Clone, Hash, PartialEq, Eq, PartialOrd, Ord)]
        pub struct $name(std::num::NonZeroU32);
        impl $name {
            fn new(value: u32) -> Self {
                Self(std::num::NonZeroU32::new(value.wrapping_add(1)).expect("diagram too large"))
            }
            pub fn u32(self) -> u32 {
                self.0.get() - 1
            }
            pub fn usize(self) -> usize {
                self.u32() as usize
            }
        }
    };
}
index!(CellIndex);
index!(EdgeIndex);
index!(VertexIndex);

pub type ColorType = usize;

/// Represents category of the input source that forms Voronoi cell.

#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) struct ColorBits(pub ColorType);

/// Represents the type of input geometry a voronoi `Cell` was created from
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum SourceCategory {
    /// The source was a single point
    SinglePoint,
    /// The source was a start point of a segment
    SegmentStart,
    /// The source was an end point of a segment
    SegmentEnd,
    /// The source was a segment
    Segment = 8,
    ReverseSegment = 9,
}

/// Represents a Voronoi cell.
///
/// Data members:
///   1) index of the source within the initial input set
///   2) id of the incident edge
///   3) mutable color member
///      Cell may contain point or segment site inside.

#[derive(Copy, Clone)]
pub struct Cell {
    // sorted_index of the site event
    id_: CellIndex,
    // source_index/initial_index of the site event
    source_index_: SourceIndex,
    incident_edge_: Option<EdgeIndex>,
    color_: ColorType,
}

/// Represents Voronoi vertex aka. Circle event.
///
/// Data members:
///   1) vertex coordinates
///   2) id of the incident edge
///   3) mutable color member
#[derive(Copy, Clone)]
pub struct Vertex {
    pub(crate) id_: VertexIndex,
    pub(crate) x_: f64,
    pub(crate) y_: f64,
    pub(crate) incident_edge_: Option<EdgeIndex>,
    pub(crate) color_: ColorType,
}

/// Half-edge data structure. Represents a Voronoi edge.
///
/// Data members:
///   1) id of the corresponding cell
///   2) id of to the vertex that is the starting
///      point of the half-edge (optional)
///   3) id of to the twin edge
///   4) id of the CCW next edge
///   5) id of to the CCW prev edge
///   6) mutable color member
#[derive(Copy, Clone)]
pub struct Edge {
    id_: EdgeIndex,
    cell_: Option<CellIndex>,
    vertex_: Option<VertexIndex>,
    twin_: Option<EdgeIndex>,
    next_ccw_: Option<EdgeIndex>,
    prev_ccw_: Option<EdgeIndex>,
    color_: ColorType,
}

/// Voronoi diagram with contiguous storage for each element type.
///
/// CCW ordering is used on the faces perimeter and around the vertices.
/// Mandatory reading: <https://www.boost.org/doc/libs/1_84_0/libs/polygon/doc/voronoi_diagram.htm>
#[derive(Default, Debug)]
pub struct Diagram {
    cells_: Vec<Cell>,      // indexed by CellIndex
    vertices_: Vec<Vertex>, // indexed by VertexIndex
    edges_: Vec<Edge>,      // indexed by EdgeIndex
}
impl Cell {
    pub fn get_color(&self) -> ColorType {
        self.color_ >> 5
    }
    pub fn set_color(&mut self, value: ColorType) {
        self.color_ = (self.color_ & 31) | (value << 5)
    }
}
impl Diagram {
    pub fn cell_mut(&mut self, id: CellIndex) -> &mut Cell {
        &mut self.cells_[id.usize()]
    }
    pub fn edge_mut(&mut self, id: EdgeIndex) -> &mut Edge {
        &mut self.edges_[id.usize()]
    }
    pub fn vertex_mut(&mut self, id: VertexIndex) -> &mut Vertex {
        &mut self.vertices_[id.usize()]
    }
}
