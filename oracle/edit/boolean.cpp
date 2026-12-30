#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/MeshBoolean.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
int main(int argc, char **argv){
    boost::log::core::get()->set_logging_enabled(false);
    int engine,op;
    float x,y,z,a,b,c,dx,dy,dz;
    while(std::cin>>engine>>op){
        TriangleMesh left, right;
        if (engine == 2) {
            for (auto *mesh : {&left, &right}) {
                indexed_triangle_set its;
                size_t nv, nf;
                std::cin >> nv >> nf;
                its.vertices.resize(nv);
                its.indices.resize(nf);
                for (auto &p : its.vertices) for (float &v : p) std::cin >> v;
                for (auto &f : its.indices) for (int &v : f) std::cin >> v;
                *mesh = TriangleMesh(std::move(its));
            }
            engine = 0;
        } else {
            std::cin>>x>>y>>z>>a>>b>>c>>dx>>dy>>dz;
            left = TriangleMesh(its_make_cube(x,y,z));
            right = TriangleMesh(its_make_cube(a,b,c));
            right.translate(dx,dy,dz);
        }
        if (argc == 2 && std::strcmp(argv[1], "--shear") == 0)
            for (auto *mesh : {&left, &right})
                for (auto &v : mesh->its.vertices)
                    v[0] += v[1];
        try{
            if(engine==0){
                std::vector<TriangleMesh> res;
                const char *modes[]={"UNION","A_NOT_B","INTERSECTION"};
                MeshBoolean::mcut::make_boolean(left,right,res,modes[op]);
                left=res.empty()?TriangleMesh():std::move(res.front());
            }else{
                if(op==0)MeshBoolean::cgal::plus(left,right);
                if(op==1)MeshBoolean::cgal::minus(left,right);
                if(op==2)MeshBoolean::cgal::intersect(left,right);
            }
            auto &m=left.its;
            std::cout<<m.vertices.size()<<' '<<m.indices.size()<<' ';
            for(auto &p:m.vertices)for(float v:p){
                uint32_t u;std::memcpy(&u,&v,4);std::cout<<std::hex<<u<<std::dec<<' ';
            }
            for(auto &f:m.indices)for(int v:f)std::cout<<v<<' ';
            std::cout<<"end"<<std::endl;
        }catch(const std::exception& e){std::cout<<"error "<<e.what()<<std::endl;}
    }
}
