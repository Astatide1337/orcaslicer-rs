#include "libslic3r/Fill/AdaptiveInfillField.hpp"
#include "libslic3r/Fill/FillTpmsFK.hpp"
#include "libslic3r/Fill/FillRectilinear.hpp"
#include "libslic3r/Fill/FillCrossHatch.hpp"
#include "libslic3r/Fill/Fill3DHoneycomb.hpp"
#include "libslic3r/Fill/FillGyroid.hpp"
#include "libslic3r/Fill/FillPlanePath.hpp"
#include "libslic3r/Fill/FillSpiralInset.hpp"
#include "libslic3r/Fill/FillTpmsD.hpp"
#include "libslic3r/Fill/FillLine.hpp"
#include "libslic3r/Fill/FillHoneycomb.hpp"
#include "libslic3r/Fill/FillConcentric.hpp"
#include "libslic3r/Surface.hpp"
#include "libslic3r/ExtrusionEntityCollection.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
template<class T> static uint64_t bits(T x) {
    uint64_t b=0;
    memcpy(&b,&x,sizeof(x));
    return b;
}
int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    double spacing, overlap, z;
    int clip, outward, adjust, n, pattern, layer; float angle;
    FillParams params;
    while (std::cin >> pattern >> angle >> layer >> z >> spacing >> overlap >> clip >> params.density >> params.multiline >> outward >> adjust >> params.smooth_factor >> params.resolution >> params.anchor_length >> params.anchor_length_max >> n) {
        Surface s;
        params.extrusion_role = erNone;
        params.can_reverse = true;
        params.using_internal_flow = false;
        for (int i=0; i<n; ++i) {
            int k; std::cin >> k;
            Polygon p;
            while(k--) {
                coord_t x,y; std::cin >> x >> y;
                p.points.emplace_back(x,y);
            }
            if (!i) s.expolygon.contour = std::move(p);
            else s.expolygon.holes.emplace_back(std::move(p));
        }
        FillConcentric concentric; FillHoneycomb honeycomb; FillLine line; FillTpmsD tpms;
        FillCrossHatch cross; Fill3DHoneycomb honey3; FillGyroid gyroid;
        FillHilbertCurve hilbert; FillOctagramSpiral octagram; FillArchimedeanChords arch; FillSpiralInset spiral;
        FillSupportBase support; FillTpmsFK fk; FillGrid grid; FillTriangles triangles; FillStars stars; FillCubic cubic; FillQuarterCubic quarter;
        FillLateralHoneycomb lateral; FillLateralLattice lattice; FillRectilinear rect; FillAlignedRectilinear aligned;
        FillMonotonic monotonic; FillMonotonicLines mono_lines; FillZigZag zig; FillCrossZag zag;
        Fill *patterns[] = {&concentric, &honeycomb, &line, &tpms, &cross, &honey3, &gyroid, &hilbert, &octagram, &arch, &spiral,
            &grid, &triangles, &stars, &cubic, &quarter, &lateral, &lattice, &rect, &aligned, &monotonic, &mono_lines, &zig, &zag, &fk, &gyroid, &support, &tpms, &gyroid, &fk};
        InfillPattern ids[] = {ipGrid,ipTriangles,ipStars,ipCubic,ipQuarterCubic,ipLateralHoneycomb,ipLateralLattice,
            ipRectilinear,ipAlignedRectilinear,ipMonotonic,ipMonotonicLine,ipZigZag,ipCrossZag,ipTpmsFK,ipGyroid,ipSupportBase,ipTpmsD,ipGyroid,ipTpmsFK};
        if (pattern >= 11) params.pattern = ids[pattern-11];
        params.gyroid_optimized = pattern == 25;
        if (pattern >= 18 && pattern <= 23) {
            patterns[pattern]->link_max_length = layer % 3 ? 0 : 1500000;
            params.horiz_move = pattern == 23 ? float(layer % 7) * 131031.2f : 0.f;
            params.symmetric_infill_y_axis = layer % 7 == 0;
            params.symmetric_y_axis = s.expolygon.contour.bounding_box().center().x();
        }
        params.lateral_lattice_angle_1 = layer % 65;
        params.lateral_lattice_angle_2 = -double(layer%53);
        params.infill_overhang_angle = 15 + layer%60;
        Fill &f = *patterns[pattern];
        f.z = z;
        std::unique_ptr<AdaptiveInfillField> field;
        if (pattern >= 27 && pattern <= 29) {
            ExPolygons body{s.expolygon};
            body.front().translate(-s.expolygon.contour.bounding_box().center());
            auto box = body.front().contour.bounding_box();
            std::vector<AdaptiveInfillField::Slice> slices{{z-2.,z+1.5,&body}};
            params.adaptive_infill_mode = AdaptiveInfillMode(1 + layer%7);
            params.adaptive_infill_gradient = AdaptiveInfillGradient(layer%3);
            params.adaptive_infill_interior_density = .11f + .04f*(layer%13);
            field = std::make_unique<AdaptiveInfillField>(slices,box,params.adaptive_infill_mode,[]{});
            f.adaptive_infill_field = field.get();
        }
        params.layer_height = .1 + .01 * (layer % 14);
        params.infill_complete_top = layer % 3 == 0;
        if (pattern == 5) s.thickness_layers = 1 + layer % 4;
        f.layer_id = layer;
        if (pattern >= 7) f.bounding_box = s.expolygon.contour.bounding_box();
        f.spacing = spacing;
        f.overlap = overlap;
        f.angle = angle;
        f.loop_clipping = clip;
        params.dont_adjust = !adjust;
        params.fill_order = static_cast<SurfaceFillOrder>(outward);
        if (layer % 2) {
            params.flow = Flow(float(spacing + .05), float(.1 + .01 * (layer % 14)), .4f);
            params.extrusion_role = layer % 3 ? erInternalInfill : erSolidInfill;
            params.can_reverse = layer % 5 != 0;
            params.using_internal_flow = layer % 7 == 0;
            ExtrusionEntityCollection out;
            f.fill_surface_extrusion(&s,params,out.entities);
            std::cout << bits(f.spacing) << ' ' << out.size();
            for (auto *e:out.entities) {
                auto &c=*static_cast<ExtrusionEntityCollection*>(e);
                std::cout << ' ' << c.no_sort << ' ' << c.size();
                for(auto *child:c.entities) {
                    auto &p=*static_cast<ExtrusionPath*>(child);
                    std::cout << ' ' << int(p.role()) << ' ' << p.can_reverse() << ' ' << bits(p.width)
                              << ' ' << bits(p.height) << ' ' << bits(p.mm3_per_mm) << ' ' << p.polyline.size();
                    for (auto &q:p.polyline.points) std::cout << ' ' << q.x() << ' ' << q.y();
                }
            }
            std::cout << '\n';
            continue;
        }
        auto paths = f.fill_surface(&s,params);
        uint64_t bits; memcpy(&bits,&f.spacing,sizeof(bits));
        std::cout << bits << ' ' << paths.size();
        for (auto &p: paths) {
            std::cout << ' ' << p.size();
            for (auto &q:p.points) std::cout << ' ' << q.x() << ' ' << q.y();
        }
        std::cout << '\n';
    }
}
