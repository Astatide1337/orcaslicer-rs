#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/CAD/CadDocument.hpp"
#include "libslic3r/CAD/SketchConstraints.hpp"
#include <iostream>
#include <fstream>
#include <iomanip>
using namespace Slic3r;
int main(int argc, char** argv){
    if (argc == 2 || argc == 3) {
        std::ifstream file(argv[1], std::ios::binary);
        std::string recipe((std::istreambuf_iterator<char>(file)), {});
        CadDocument doc;
        bool ok = doc.deserialize_recipe(recipe);
        if (argc == 3 && std::string(argv[2]) == "--normalize") {
            // The upstream v4/v5 fixtures contain features whose geometry may
            // fail. Compare the deserialized feature records independently.
            if (doc.features.empty()) return 7;
            std::cout << doc.serialize_recipe();
            return 0;
        }
        if (!ok || !doc.recompute()) return 5;
        if (doc.serialize_recipe() != recipe) return 6;
        std::cout << doc.features.size() << " " << doc.bodies.size();
        for (const auto& body : doc.bodies)
            std::cout << " " << std::setprecision(17) << GeometryEngine::mass_properties(body.shape).volume;
        std::cout << "\n";
        return 0;
    }
    int kind; double x,y,w,h,z;
    while(std::cin>>kind>>x>>y>>w>>h>>z){
        CadDocument d;
        SketchPlane plane;
        plane.origin={x,y,0};
        d.checkpoint();
        if(kind==0 || kind==1)
            d.add_sketch(SketchShape(kind),plane,w,h,w,"base");
        else if(kind==2){
            SketchProfile p; p.closed=true; p.points={{0,0},{w,0},{w,h},{0,h}};
            d.add_sketch_profile(p,plane,"base");
        } else {
            SketchEntity line; line.p0={0,0}; line.p1={w,h}; line.construction=true;
            SketchEntity c; c.type=SketchEntity::Type::Circle; c.radius=w;
            d.add_sketch_entities({line,c},plane,"base");
        }
        d.variables["length"]="12";
        d.checkpoint();
        d.add_extrude(0,z,false,BooleanMode::New,"pad");
        d.undo(); d.redo();
        auto blob=d.serialize_recipe();
        for(unsigned char ch:blob) std::cout<<std::hex<<std::setw(2)<<std::setfill('0')<<int(ch);
        SketchConstraints s;
        s.add_point(x,y); s.add_point(x+w,y+h); s.horizontal(0,1);
        if(!s.solve()) return 3;
        std::cout<<std::dec<<std::setprecision(17)<<" "<<s.get_point(0).y()<<" "<<s.get_point(1).y();
        if(!d.recompute() || d.bodies.size()!=1) return 4;
        std::cout<<" "<<GeometryEngine::mass_properties(d.bodies[0].shape).volume<<"\n";
    }
}
