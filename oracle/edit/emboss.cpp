#define NANOSVG_IMPLEMENTATION
#include "libslic3r/NSVGUtils.hpp"
#include "libslic3r/Emboss.hpp"
#include "libslic3r/TextConfiguration.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include "libslic3r/TriangleMeshSlicer.hpp"
#include "libslic3r/AABBTreeLines.hpp"
#include "libslic3r/ExPolygonsIndex.hpp"
#include "libslic3r/EmbossShape.hpp"
#include "libslic3r/ClipperUtils.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <iomanip>
#include <cstring>
using namespace Slic3r;
void polygon(const Polygon& p){
    std::cout<<" p";
    for(auto q:p.points)std::cout<<" "<<q.x()<<" "<<q.y();
}
void bits(const indexed_triangle_set& mesh){
    std::cout<<std::hex;
    for(auto &v:mesh.vertices)for(float x:v){uint32_t bits;std::memcpy(&bits,&x,4);std::cout<<" "<<bits;}
    for(auto &f:mesh.indices)for(int x:f)std::cout<<" "<<x;
    std::cout<<std::dec;
}
// The same steps as `TextLinesModel::init` and `create_mesh_per_glyph`, which are closed inside of the window's code.
void glyphs(const indexed_triangle_set& its,const Transform3d& at,const std::string& file,const std::wstring& word,FontProp prop,double depth,double offset){
    using namespace Emboss;
    FontFileWithCache font(create_font_file(file.c_str()));
    const auto& ff=*font.font_file;
    unsigned count=get_count_lines(word);
    double scale=get_text_shape_scale(prop,ff);
    double height=get_line_height(ff,prop)*scale;
    double first=prop.size_in_mm*(1/3.)+get_align_y_offset_in_mm(prop.align.second,count,ff,prop);
    auto shapes=text2vshapes(font,word,prop);
    indexed_triangle_set result;
    size_t next=0;
    for(unsigned i=0;i<count;i++){
        float y=static_cast<float>(first-i*height);
        MeshSlicingParams params;
        params.trafo=(at*Eigen::AngleAxis(-M_PI_2,Vec3d::UnitX())).inverse();
        Polygons cut=slice_mesh(its,y,params);
        if(cut.empty())cut=slice_mesh(its,0.f,params);
        ExPolygons part=union_ex(cut);
        auto lines=to_linesf(part);
        auto tree=AABBTreeLines::build_aabb_tree_over_indexed_lines(lines);
        size_t line=0;Vec2d hit;
        AABBTreeLines::squared_distance_to_indexed_lines(lines,tree,Vec2d(0,0),line,hit);
        ExPolygonsIndices cvt(part);
        auto index=cvt.cvt(static_cast<uint32_t>(line));
        const Polygon& ring=index.is_contour()?part[index.expolygons_index].contour:part[index.expolygons_index].holes[index.hole_index()];
        TextLine tl{ring,PolygonPoint{index.point_index,hit.cast<Point::coord_type>()},y};
        BoundingBoxes boxes;
        size_t start=next;
        for(;next<shapes.size();next++){
            boxes.push_back(shapes[next].expoly.empty()?BoundingBox():get_extents(shapes[next].expoly));
            if(shapes[next].id=='\n'){next++;break;}
        }
        auto samples=sample_slice(tl,boxes,scale);
        auto angles=calculate_angles(static_cast<int32_t>(std::round(scale_(5.))),samples,ring);
        for(size_t k=0;k<boxes.size();k++){
            if(!boxes[k].defined)continue;
            Vec2d mid=boxes[k].center().cast<double>()*scale;
            Eigen::Translation<double,3> zero(-mid.x(),0.,offset);
            Vec2d to=unscale(samples[k].point);
            Transform3d tr=Eigen::Translation<double,3>(to.x(),0.,-to.y())*Eigen::AngleAxisd(angles[k]+M_PI_2,Vec3d::UnitY())*zero*Eigen::Scaling(scale);
            its_merge(result,polygons2model(shapes[start+k].expoly,ProjectTransform(std::make_unique<ProjectZ>(depth/scale),tr)));
        }
    }
    bits(result);
}
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    std::string mode;
    while(std::cin>>mode){
        std::cout<<std::dec<<mode;
        if(mode=="svg"){
            double scale,tol;std::string data;
            std::cin>>scale>>tol;std::getline(std::cin,data);
            auto svg=Slic3r::nsvgParse(data,"mm",96);
            NSVGLineParams params(tol);params.scale=scale;
            for(auto &s:create_shape_with_ids(*svg,params)){
                std::cout<<" s"<<s.id<<" "<<s.is_healed;
                for(auto &e:s.expoly){polygon(e.contour);for(auto &h:e.holes)polygon(h);}
            }
        }else if(mode=="joined" || mode=="glyphs"){
            std::string file,word; FontProp prop;int gap,lines,x,y;
            std::cin>>prop.size_in_mm>>gap>>lines>>x>>y>>word;
            prop.char_gap=gap; prop.line_gap=lines;
            using H=FontProp::HorizontalAlign;
            using V=FontProp::VerticalAlign;
            prop.align={x==0?H::left:(x==1?H::center:H::right),y==0?V::top:(y==1?V::center:V::bottom)};
            for(char& c:word) { if(c=='|')c='\n'; else if(c=='~')c='\t'; else if(c=='_')c=' '; }
            if(mode=="glyphs"){
                // A box, ball or upright tube around a point, and the text turned and moved.
                int kind;double a,b,c,depth,offset;Vec3d mid,place;
                std::cin>>kind>>a>>b>>c>>mid.x()>>mid.y()>>mid.z()>>place.x()>>place.y()>>place.z()>>depth>>offset;
                std::cin>>std::ws;std::getline(std::cin,file);
                auto its=kind==0?its_make_cube(a,b,c):(kind==1?its_make_sphere(a,c):its_make_cylinder(a,b,c));
                its_translate(its,mid.cast<float>());
                Transform3d at=Transform3d::Identity();
                at.translate(place);at.rotate(Eigen::AngleAxisd(M_PI_2,Vec3d::UnitX()));
                glyphs(its,at,file,std::wstring(word.begin(),word.end()),prop,depth,offset);
            }else{
                std::cin>>std::ws;std::getline(std::cin,file);
                Emboss::FontFileWithCache font(Emboss::create_font_file(file.c_str()));
                EmbossShape es;
                es.shapes_with_ids=Emboss::text2vshapes(font,std::wstring(word.begin(),word.end()),prop);
                for(auto& p:union_with_delta(es,Emboss::UNION_DELTA,Emboss::UNION_MAX_ITERATIN)){polygon(p.contour);for(auto& h:p.holes)polygon(h);}
                std::cout<<" "<<es.final_shape.is_healed;
            }
        }else if(mode=="text" || mode=="align" || mode=="font"){
            std::string file,word; FontProp prop;int gap;
            if(mode=="font"){
                unsigned index;
                float bold, skew;
                std::cin>>prop.size_in_mm>>gap>>index>>bold>>skew>>word>>std::ws;
                std::getline(std::cin,file);
                prop.collection_number=index;
                if(bold!=0) prop.boldness=bold;
                if(skew!=0) prop.skew=skew;
            }else{
                std::cin>>file>>prop.size_in_mm>>gap;
            }
            if(mode=="align"){
                int lines,x,y;
                std::cin>>lines>>x>>y;
                prop.line_gap=lines;
                using H=FontProp::HorizontalAlign;
                using V=FontProp::VerticalAlign;
                prop.align={x==0?H::left:(x==1?H::center:H::right),y==0?V::top:(y==1?V::center:V::bottom)};
            }
            if(mode!="font") std::cin>>word;
            prop.char_gap=gap;
            for(char& c:word) { if(c=='|')c='\n'; else if(c=='~')c='\t'; }
            Emboss::FontFileWithCache font(Emboss::create_font_file(file.c_str()));
            if(mode=="font") std::cout<<" "<<std::setprecision(17)<<Emboss::get_text_shape_scale(prop,*font.font_file);
            auto letters=Emboss::text2vshapes(font,std::wstring(word.begin(),word.end()),prop);
            for(auto& l:letters){
                std::cout<<" g"<<l.id;
                for(auto& p:l.expoly){polygon(p.contour);for(auto& h:p.holes)polygon(h);}
            }
        }else{
            double x,y,z,dx,dy,dz,scale;int count;
            std::cin>>x>>y>>z>>dx>>dy>>dz>>scale>>count;
            ExPolygon p;
            for(int i=0;i<count;i++){
                int a,b;std::cin>>a>>b;p.contour.points.emplace_back(a,b);
            }
            Transform3d mat=Transform3d::Identity();
            mat.translate(Vec3d(x,y,z));mat.scale(scale);
            Emboss::OrthoProject proj(mat,Vec3d(dx,dy,dz));
            auto mesh=Emboss::polygons2model({p},proj);
            bits(mesh);
        }
        std::cout<<"\n";
    }
}
