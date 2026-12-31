# Notices

This repository is a derivative work of OrcaSlicer (AGPL-3.0, © SoftFever and OrcaSlicer contributors), Bambu Studio (AGPL-3.0, © Bambulab), PrusaSlicer (AGPL-3.0, © Prusa Research), Slic3r (AGPL-3.0, © Alessandro Ranellucci), SuperSlicer (AGPL-3.0, © supermerill) and CuraEngine (LGPL-3.0/AGPL-3.0, © Ultimaker).

Ported third-party libraries:

| Crate | Origin | Licence |
|---|---|---|
| `crates/edit/src/boolean/mcut.rs` | MCUT, © 2021–2022 Floyd M. Chitalu, all rights reserved | [GPL-3.0-or-later](https://www.gnu.org/licenses/gpl-3.0.html) |
| `crates/edit/src/boolean/mcut/cdt.rs` | [CDT](https://github.com/artem-ogre/CDT) as distributed with MCUT | MPL-2.0 or GPL-3.0 |
| `crates/clipper2` | Clipper2 2.0.1, © Angus Johnson 2010-2025 | BSL-1.0 |
| `crates/edit/src/emboss.rs` | Clipper polygon cleaning, © Angus Johnson, via OrcaSlicer's Emboss.cpp | BSL-1.0 |
| `crates/voronoi` | Boost.Polygon Voronoi, © Andrii Sydorchuk 2010-2012 | BSL-1.0 |
| `crates/occt` | Open CASCADE Technology 8.0.1, © OPEN CASCADE SAS | [LGPL-2.1](crates/occt/LICENSE_LGPL_21.txt) with [OCCT exception](crates/occt/OCCT_LGPL_EXCEPTION.txt) |
| `crates/project/src/nano.rs` | NanoSVG, © 2013–2014 Mikko Mononen | [zlib](crates/project/src/nano.rs) |
| `crates/regex` | Boost.Regex 1.84, © John Maddock and Boost contributors | BSL-1.0 |
| `crates/i18n/src/ascii_table.rs` | Apache Lucene ASCIIFoldingFilter 4.5.1, via OrcaSlicer ASCIIFolding.cpp | [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) |
| `crates/project` | OpenCV colour conversion and k-means, © OpenCV contributors | [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) |

Bambu LAN reuses these Cargo dependencies from the workspace lockfile.

| Crate | Licence |
|---|---|
| `rustls` (ring provider) | Apache-2.0 OR ISC OR MIT |
| `socket2` | MIT OR Apache-2.0 |
| `tempfile` | MIT OR Apache-2.0 |

The Boost Software License 1.0 text is at <https://www.boost.org/LICENSE_1_0.txt>.

The emboss font picker reuses [ab_glyph](https://github.com/alexheretic/ab-glyph)
(Apache-2.0) and [ttf-parser](https://github.com/harfbuzz/ttf-parser) (MIT or Apache-2.0).

## Anti-Grain Geometry 2.4

The SLA rasterizer adapts the cell and scanline algorithms of Anti-Grain Geometry.

Copyright (C) 2002-2005 Maxim Shemanarev (http://www.antigrain.com)

Permission to copy, use, modify, sell and distribute this software
is granted provided this copyright notice appears in all copies.
This software is provided "as is" without express or implied
warranty, and with no claim as to its suitability for any purpose.
