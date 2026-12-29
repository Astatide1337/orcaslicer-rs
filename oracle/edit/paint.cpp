#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/Model.hpp"
#include <boost/log/core.hpp>
#include <iostream>
using namespace Slic3r;
#include <queue>
struct TrianglePatch {
    float area;
    EnforcerBlockerType type;
    std::vector<int> facet_indices,triangle_indices;
    std::vector<float> patch_vertices;
    std::set<EnforcerBlockerType> neighbor_types;
    bool is_fragment() const;
};
struct TriangleSelectorPatch : TriangleSelector {
    using TriangleSelector::TriangleSelector;
    inline static float gap_area;
    static constexpr float GapAreaMax=5.f;
    std::vector<TrianglePatch> m_triangle_patches;
    void update_selector_triangles();
    void update_triangles_per_patch();
};
// PATCH_METHODS
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    float x,y,z,r,angle;
    int tool,facet,state,split,partial;
    std::string path;
    using TS=TriangleSelector;
    while(std::cin>>x>>y>>z>>r>>angle>>tool>>facet>>state>>split>>partial>>path){
        TriangleMesh mesh;
        if(path=="-"||path=="@") mesh=TriangleMesh(its_make_cube(x,y,z));
        else if(!mesh.ReadSTLFile(path.c_str())) { std::cout<<"load-error\n"; continue; }
        TriangleSelectorPatch sel(mesh);
        TS::ClippingPlane clip;
        auto t=Transform3d::Identity();
        int channel=0;float highlight=0;
        if(path=="@"){
            float sx,sy,sz;
            std::cin>>channel>>sx>>sy>>sz>>clip.offset>>highlight;
            t.scale(Vec3d(sx,sy,sz));
        }
        auto f=mesh.its.indices.at(facet);
        Vec3f hit=(mesh.its.vertices[f[0]]+mesh.its.vertices[f[1]]+mesh.its.vertices[f[2]])/3.f;
        Vec3f eye=hit+Vec3f(2,3,5);
        auto color=EnforcerBlockerType(state);
        if(tool<3||tool==7||tool==8){
            std::unique_ptr<TS::Cursor> brush;
            if(tool==0) brush=std::make_unique<TS::Sphere>(hit,eye,r,t,clip);
            if(tool==1) brush=std::make_unique<TS::Circle>(hit,eye,r,t,clip);
            if(tool==2) brush=std::make_unique<TS::HeightRange>(hit.z(),eye,r,t,clip);
            Vec3f end=mesh.its.vertices[f[1]];
            if(tool==7) brush=std::make_unique<TS::Capsule3D>(hit,end,eye,r,t,clip);
            if(tool==8) brush=std::make_unique<TS::Capsule2D>(hit,end,eye,r,t,clip);
            sel.select_patch(facet,std::move(brush),color,t,split,highlight,Vec3f::UnitZ(),partial);
        }else{
            sel.set_facet(0,EnforcerBlockerType(1));
            if(tool>=5){
                sel.select_patch(facet,std::make_unique<TS::Sphere>(hit,eye,r,t,clip),EnforcerBlockerType(2),t,true);
            }
            if(tool==5){
                sel.gap_area=r;
                sel.update_triangles_per_patch();
                sel.update_selector_triangles();
            }else{
            if(tool==3)sel.seed_fill_select_triangles(hit,facet,t,clip,angle);
            else sel.bucket_fill_select_triangles(hit,facet,clip,angle,split);
            sel.seed_fill_apply_on_triangles(color);
            }
        }
        Model model;
        auto *v=model.add_object()->add_volume(mesh);
        auto &paint=channel==0?v->mmu_segmentation_facets:channel==1?v->supported_facets:channel==2?v->seam_facets:v->fuzzy_skin_facets;
        paint.set(sel);
        for(size_t i=0;i<mesh.its.indices.size();i++)std::cout<<paint.get_triangle_as_string(i)<<'/';
        std::cout<<'\n';
    }
}
