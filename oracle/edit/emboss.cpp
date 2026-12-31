#define NANOSVG_IMPLEMENTATION
#include "libslic3r/NSVGUtils.hpp"
#include "libslic3r/Emboss.hpp"
#include "libslic3r/TextConfiguration.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <iomanip>
#include <cstring>
using namespace Slic3r;
void polygon(const Polygon& p){
    std::cout<<" p";
    for(auto q:p.points)std::cout<<" "<<q.x()<<" "<<q.y();
}
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    std::string mode;
    while(std::cin>>mode){
        std::cout<<std::dec<<mode;
        if(mode=="svg"){
            double scale,tol;std::string data;
            std::cin>>scale>>tol;std::getline(std::cin,data);
            auto svg=Slic3r::nsvgParse(data,"px",96);
            NSVGLineParams params(tol);params.scale=scale;
            for(auto &p:to_polygons(*svg,params))polygon(p);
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
            std::cout<<std::hex;
            for(auto &v:mesh.vertices)for(float x:v){uint32_t bits;std::memcpy(&bits,&x,4);std::cout<<" "<<bits;}
            for(auto &f:mesh.indices)for(int x:f)std::cout<<" "<<x;
        }
        std::cout<<"\n";
    }
}
