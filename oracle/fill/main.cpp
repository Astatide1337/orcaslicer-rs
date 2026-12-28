#include "libslic3r/ShortestPath.hpp"
#include "libslic3r/VariableWidth.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include "libslic3r/Fill/FillAdaptive.hpp"
#include "libslic3r/Fill/FillLightning.hpp"
#include "libslic3r/Fill/Lightning/Layer.hpp"
#include "libslic3r/Fill/Lightning/TreeNode.hpp"
#include "libslic3r/Fill/FillCornerSmoothing.hpp"
#include "libslic3r/ClipperUtils.hpp"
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
// Supply plain layer contours in place of the PrintObject constructor.
struct LightningReplay : FillLightning::Filler {
    FillLightning::Layer trees;
    void build(const Surface& s, const FillParams& p, int layer, double width) {
        auto contours = to_polygons(s.expolygon);
        auto box = get_extents(contours);
        EdgeGrid::Grid grid(box.inflated(SCALED_EPSILON));
        grid.create(contours, scaled<coord_t>(4.));
        coord_t wall = scaled<coord_t>(.1+.01*(layer%14));
        coord_t radius = coord_t(scale_(width)) * p.multiline / std::min(.22,double(p.density));
        auto upper=layer%3==0 || layer%2==0 ? contours : offset(contours,-float(3*wall));
        EdgeGrid::Grid top_grid(box.inflated(SCALED_EPSILON));
        top_grid.create(upper,scaled<coord_t>(4.));
        trees.generateNewTrees(diff(offset(upper,-float(wall)),Polygons{}),upper,get_extents(upper),top_grid,radius,wall,[]{});
        for(int i=0;i<layer%3;++i) {
            FillLightning::Layer lower;
            for(auto &tree:trees.tree_roots)
                tree->propagateToNextLayer(lower.tree_roots,contours,grid,wall,wall,scaled<coord_t>(2.));
            auto roots=lower.tree_roots;
            auto overhang=diff(offset(contours,-float(wall)),upper);
            lower.generateNewTrees(overhang,contours,box,grid,radius,wall,[]{});
            upper=contours;
            lower.reconnectRoots(roots,contours,box,grid,radius,wall);
            trees=std::move(lower);
        }
    }
    void _fill_surface_single(const FillParams& p, unsigned, const std::pair<float,Point>&, ExPolygon region, Polylines& out) override {
        auto lines=trees.convertToLines(to_polygons(region),scaled<coord_t>(.5*spacing-overlap));
        double width=scaled<double>(spacing)*p.multiline;
        smooth_polylines_corners(lines,p.corner_smoothing(),.5*(p.multiline>1?width:width/std::max(double(p.density),EPSILON)));
        multiline_fill(lines,p,spacing);
        lines=intersection_pl(std::move(lines),region);
        join_cut_outlines(lines,p);
        chain_or_connect_infill(std::move(lines),region,out,spacing,p);
    }
};
struct FloatBits { uint64_t value; };
static std::ostream &operator<<(std::ostream &out, FloatBits v) {
    return out << std::hex << v.value << std::dec;
}
template<class T> static FloatBits bits(T x) {
    uint64_t b=0;
    memcpy(&b,&x,sizeof(x));
    return {b};
}
#include "walls.hpp"
int main(int argc, char **argv) {
    std::ofstream wall_data; if(argc>1) wall_data.open(argv[1]);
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
        if(pattern>=35) { params.fill_order=static_cast<SurfaceFillOrder>(outward); walls(wall_data,pattern,s,params,spacing,overlap,clip); continue; }
        if(pattern==34) {
            ThickPolyline p;
            p.points=s.expolygon.contour.points;
            if(layer%2) p.points.push_back(p.points.front());
            for(size_t i=0;i+1<p.points.size();++i) {
                for(size_t j=i;j<=i+1;++j)
                    p.width.push_back(180000.+((j+layer)*71237)%310000);
            }
            ExtrusionEntityCollection c;
            variable_width({p},erGapFill,Flow(float(spacing+.05),.2f,.4f),c.entities);
            std::cout << c.size();
            auto emit=[](const ExtrusionPath& e) {
                std::cout << ' ' << bits(e.width) << ' ' << bits(e.height) << ' ' << bits(e.mm3_per_mm) << ' ' << e.polyline.size();
                for(auto &q:e.polyline.points) std::cout << ' ' << q.x() << ' ' << q.y();
            };
            for(auto *e:c.entities) {
                if(auto *loop=dynamic_cast<ExtrusionLoop*>(e)) {
                    std::cout << ' ' << loop->paths.size();
                    for(auto &part:loop->paths) emit(part);
                } else {
                    std::cout << " 1"; emit(*static_cast<ExtrusionPath*>(e));
                }
            }
            std::cout << '\n';
            continue;
        }
        FillConcentric concentric; FillHoneycomb honeycomb; FillLine line; FillTpmsD tpms;
        FillCrossHatch cross; Fill3DHoneycomb honey3; FillGyroid gyroid;
        FillHilbertCurve hilbert; FillOctagramSpiral octagram; FillArchimedeanChords arch; FillSpiralInset spiral;
        FillAdaptive::Filler adaptive; LightningReplay lightning; FillSupportBase support; FillTpmsFK fk; FillGrid grid; FillTriangles triangles; FillStars stars; FillCubic cubic; FillQuarterCubic quarter;
        FillLateralHoneycomb lateral; FillLateralLattice lattice; FillRectilinear rect; FillAlignedRectilinear aligned;
        FillMonotonic monotonic; FillMonotonicLines mono_lines; FillLockedZag locked; FillZigZag zig; FillCrossZag zag;
        Fill *patterns[] = {&concentric, &honeycomb, &line, &tpms, &cross, &honey3, &gyroid, &hilbert, &octagram, &arch, &spiral,
            &grid, &triangles, &stars, &cubic, &quarter, &lateral, &lattice, &rect, &aligned, &monotonic, &mono_lines, &zig, &zag, &fk, &gyroid, &support, &tpms, &gyroid, &fk, &lightning, &adaptive, &adaptive, &locked};
        InfillPattern ids[] = {ipGrid,ipTriangles,ipStars,ipCubic,ipQuarterCubic,ipLateralHoneycomb,ipLateralLattice,
            ipRectilinear,ipAlignedRectilinear,ipMonotonic,ipMonotonicLine,ipZigZag,ipCrossZag,ipTpmsFK,ipGyroid,ipSupportBase,ipTpmsD,ipGyroid,ipTpmsFK,ipLightning,ipAdaptiveCubic,ipSupportCubic,ipLockedZag};
        if (pattern >= 11) params.pattern = ids[pattern-11];
        params.gyroid_optimized = pattern == 25;
        if ((pattern >= 18 && pattern <= 23) || pattern == 33) {
            patterns[pattern]->link_max_length = layer % 3 ? 0 : 1500000;
            params.horiz_move = pattern == 23 || pattern == 33 ? float(layer % 7) * 131031.2f : 0.f;
            params.symmetric_infill_y_axis = layer % 7 == 0;
            params.symmetric_y_axis = s.expolygon.contour.bounding_box().center().x();
        }
        params.lateral_lattice_angle_1 = layer % 65;
        params.lateral_lattice_angle_2 = -double(layer%53);
        params.infill_overhang_angle = 15 + layer%60;
        Fill &f = *patterns[pattern];
        FillAdaptive::OctreePtr octree;
        if (pattern == 31 || pattern == 32) {
            indexed_triangle_set mesh;
            auto box=s.expolygon.contour.bounding_box();
            auto rot=FillAdaptive::transform_to_octree();
            for(int i=0;i<8;++i) {
                Vec3d pt(unscaled((i&1?box.max:box.min).x()),unscaled((i&2?box.max:box.min).y()),z+(i&4?2.5:-3.));
                mesh.vertices.emplace_back((rot*pt).cast<float>());
            }
            mesh.indices={{0,2,3},{0,3,1},{4,5,7},{4,7,6},{0,1,5},{0,5,4},{2,6,7},{2,7,3},{0,4,6},{0,6,2},{1,3,7},{1,7,5}};
            octree=FillAdaptive::build_octree(mesh,{},spacing/(params.density*0.333333333f)*params.multiline,pattern==32);
            f.adapt_fill_octree=octree.get();
        }
        if (pattern==30) lightning.build(s,params,layer,spacing);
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
        if (layer % 2 || pattern==33) {
            params.flow = Flow(float(spacing + .05), float(.1 + .01 * (layer % 14)), .4f);
            if (pattern==33) {
                params.locked_zag=true;
                params.skin_infill_depth=spacing*2000000;
                params.infill_lock_depth=spacing*450000;
                auto &lock=locked.lock_param;
                lock.skeleton_density_params[params.density]={s.expolygon};
                lock.skin_density_params[.7f]={s.expolygon};
                lock.skeleton_flow_params[params.flow]={s.expolygon};
                lock.skin_flow_params[Flow(float(spacing+.1),.2f,.4f)]={s.expolygon};
            }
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
        std::cout << bits(f.spacing) << ' ' << paths.size();
        for (auto &p: paths) {
            std::cout << ' ' << p.size();
            for (auto &q:p.points) std::cout << ' ' << q.x() << ' ' << q.y();
        }
        std::cout << '\n';
    }
}
