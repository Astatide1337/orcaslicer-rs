#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include <iostream>
#include <tbb/global_control.h>
#include <cstring>
#include <boost/log/core.hpp>
#include "Model.hpp"
#define private public
#define protected public
#include "Print.hpp"
#undef private
#undef protected
#include "GCode/SeamPlacer.cpp"
#include "GCode/AvoidCrossingPerimeters.cpp"
#include "GCode/RetractWhenCrossingPerimeters.hpp"
using namespace Slic3r;
using namespace Slic3r::SeamPlacerImpl;

unsigned bits(float x) {
    unsigned u;
    memcpy(&u,&x,4);
    return u;
}

static void walls(int width, int height, int inset, int flags) {
    Model model;
    for (int n=0; n<1+bool(flags&1); ++n) {
        auto obj=model.add_object();
        auto part=obj->add_volume(make_cube(width+n,height,0.6),ModelVolumeType::MODEL_PART);
        if (flags&2) {
            part->seam_facets.set_triangle_from_string(5,"4");
            part->seam_facets.set_triangle_from_string(8,"8");
        }
        if (inset) {
            auto cut=obj->add_volume(make_cube(4,4,2),ModelVolumeType::NEGATIVE_VOLUME);
            cut->set_offset(Vec3d(inset==2 ? width : width/2.,height/2.,0.3));
        }
        for (int k=0;k<1+bool(flags&4);++k)
            obj->add_instance()->set_offset(Vec3d(50*n+10,50*k+10,0));
    }
    Print print;
    print.set_status_silent();
    auto config=DynamicPrintConfig::full_print_config();
    config.set_deserialize_strict("spiral_mode",flags&8 ? "1":"0");
    config.set_deserialize_strict("wall_loops",flags&8 ? "1":"3");
    config.set_deserialize_strict("wall_generator",flags&16 ? "arachne":"classic");
    print.apply(model,config);
    std::cout << "W";
    for (PrintObject *o:print.m_objects) {
        o->slice();
        for(auto l:o->layers()) l->restore_untyped_slices();
        for(auto l:o->layers()) l->anchor_bridges_in_neighbours();
        for(auto l:o->layers()) {
            l->make_perimeters();
            for(bool inner:{false,true}) {
            AvoidCrossingPerimeters::Boundary boundary;
            init_boundary(&boundary,to_polygons(inner ? get_boundary(*l,get_perimeter_spacing(*l)) : l->lslices),{Point(-16000000,-16000000),Point(16000000,16000000)});
            RetractWhenCrossingPerimeters retract{};
            for(int j=0;j<4;++j) {
                Point a(-width*500000+170231+j*702113,(flags*712387+j*1098373)%8000000-4000000);
                Point b(width*500000-81327-j*713233,(height*709931+j*729331)%8000000-4000000);
                Polyline path;
                auto count=avoid_perimeters(boundary,a,b,*l,path);
                std::cout << " T" << count << ' ' << retract.travel_inside_internal_regions(*l,Polyline({a,b}))
                          << ' ' << retract.travel_inside_internal_regions(*l,path);
                for(auto &p:path.points) std::cout << ' ' << p.x() << ' ' << p.y();
            }
            }
            std::vector<const LayerRegion*> regions;
            std::vector<std::optional<bool>> holes;
            auto polygons=extract_perimeter_polygons(l,regions,holes,flags&32);
            std::cout << " L" << polygons.size();
            for(size_t i=0;i<polygons.size();++i) {
                auto &poly=polygons[i];
                std::cout << ' ' << (holes[i] ? int(*holes[i]) : -1) << ' ' << poly.size();
                for(auto &p:poly.points) std::cout << ' ' << p.x() << ' ' << p.y();
                if (poly.empty()) continue;
                bool reversed=poly.make_counter_clockwise();
                std::vector<float> lens;
                for(size_t j=0;j<poly.size();++j)
                    lens.push_back((unscale(poly[j])-unscale(poly[(j+1)%poly.size()])).norm());
                lens.back()=std::max(0.1f,lens.back());
                for(float a:calculate_polygon_angles_at_vertices(poly,lens,0.4f))
                    std::cout << ' ' << bits(reversed ? -a : a);
                Polygon box({Point(-2000000,-30000000),Point(2500000,-30000000),Point(2500000,30000000),Point(-2000000,30000000)});
                auto segments=PreciseSeam::extract_perimeter_segments(PreciseSeam::PreparedPerimeter(poly),
                    PreciseSeam::prepare_modifier_regions({ExPolygon(box)}),ModelVolumeType::PRECISE_SEAM_CENTER);
                std::cout << " S" << segments.valid << segments.full_containment << ' ' << segments.discarded_fragments;
                for(auto &s:segments.segments) {
                    auto &p=s.polyline.points;
                    std::cout << ' ' << p.front().x() << ' ' << p.front().y() << ' ' << p.back().x() << ' ' << p.back().y();
                }
            }
        }
    }
    std::cout << '\n';
}

int main() {
    boost::log::core::get()->set_logging_enabled(false);
    tbb::global_control limit(tbb::global_control::max_allowed_parallelism, 1);
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    int mode, vertex, direction, flags;
    double radius;
    while (std::cin >> mode >> vertex >> direction >> radius >> flags) {
        if(mode==-1) {walls(vertex,direction,int(radius),flags); continue;}
        SeamContour::Layers layers(2);
        Perimeter loop;
        loop.exact_enforced_ends = flags & 1;
        loop.exact_blocked_ends = flags & 2;
        std::vector<SeamCandidate> points;
        for (auto &layer : layers) {
            size_t count;
            std::cin >> count;
            layer.resize(count);
            for (auto &c : layer) {
                size_t n;
                std::cin >> c.hole >> c.reliable >> c.width >> c.nozzle >> n;
                c.points.resize(n);
                for (auto &p : c.points) {
                    std::cin >> p.x() >> p.y();
                    if (&layer == &layers[direction < 0] && &c == &layer.front()) {
                        float angle, visibility, overhang, embedded;
                        int paint, center;
                        std::cin >> angle >> visibility >> overhang >> embedded >> paint >> center;
                        points.emplace_back(Vec3f(p.x(),p.y(),0.2f), loop, angle, EnforcedBlockedSeamPoint(paint));
                        auto &a = points.back();
                        a.visibility = visibility;
                        a.overhang = overhang;
                        a.embedded_distance = embedded;
                        a.central_enforcer = center;
                        loop.flow_width = c.width;
                    }
                }
            }
        }
        loop.end_index = points.size();
        auto projected = place_on_loop(points, vertex, Vec3f(3,-2,0.2));
        auto result = SeamContour::Resolver(std::move(layers)).resolve(direction < 0,0,vertex,direction,radius);
        std::cout << int(result.outcome) << ' ' << int(result.method) << ' ' << result.uncertain;
        for (auto i : result.contours) std::cout << ' ' << i;
        if (mode == spRandom) pick_random_seam_point(points,0);
        else if (mode == spNearest) loop.seam_index = pick_nearest_seam_point_index(points,0,{3,-2});
        else pick_seam_point(points,0,SeamComparator(SeamPosition(mode)));
        Vec3f p = loop.finalized ? loop.final_seam_position : points[loop.seam_index].position;
        std::cout << " | " << loop.seam_index << ' ' << bits(p.x()) << ' ' << bits(p.y()) << ' '
                  << bits(enforced_corner_influence(points,vertex,0.4f,0.8f)) << ' ' << bits(projected.x()) << ' ' << bits(projected.y());
        indexed_triangle_set mesh;
        float w = points[1].position.x(), h = points[2].position.y();
        mesh.vertices = {{0,0,0},{w,0,0},{w,h,0},{0,h,0},{0,h,1},{w,h,1}};
        mesh.indices = {{0,1,2},{0,2,3},{3,2,5},{3,5,4}};
        auto tree = AABBTreeIndirect::build_aabb_tree_over_indexed_triangle_set(mesh.vertices,mesh.indices);
        auto samples = sample_its_uniform_parallel(8,mesh);
        auto visibility = raycast_visibility(tree,mesh,samples,flags&1 ? 2 : 4,SeamPosition(mode));
        for (size_t i=0; i<8; ++i) {
            auto p = samples.positions[i];
            std::cout << ' ' << samples.triangle_indices[i] << ' ' << bits(p.x()) << ' ' << bits(p.y()) << ' ' << bits(p.z()) << ' ' << bits(visibility[i]);
        }
        std::cout << '\n';
    }
}
