#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "GCode/GCodeProcessor.hpp"
#include "Utils.hpp"
#include "Color.hpp"
#include <boost/log/core.hpp>
#include <glad/gl.h>
#include "libvgcode/include/Viewer.hpp"
#include "libvgcode/include/GCodeInputData.hpp"
#define private public
#include "libvgcode/src/ViewerImpl.hpp"
#undef private
#include "wrapper.inc"
using namespace libvgcode;
static unsigned bound, next_id;
static std::map<unsigned,std::vector<uint32_t>> buffers;
static void stubs() {
    glGetIntegerv=[](GLenum,GLint* v){*v=0;};
    glGenBuffers=glGenTextures=[](GLsizei,GLuint* id){*id=++next_id;};
    glBindBuffer=[](GLenum,GLuint id){bound=id;};
    glBindTexture=[](GLenum,GLuint){};
    glBufferData=[](GLenum,GLsizeiptr n,const void* data,GLenum){
        auto& b=buffers[bound]; b.resize(n/4);
        if(n) std::memcpy(b.data(),data,n);
    };
    glDeleteTextures=glDeleteBuffers=[](GLsizei,const GLuint*){};
}
template<class T> void put(T v){std::fwrite(&v,sizeof v,1,stdout);}
void word(size_t v){put(uint32_t(v));}
int main(int argc,char** argv){
    boost::log::core::get()->set_logging_enabled(false);
    Slic3r::set_resources_dir(argv[1]);
    Slic3r::GCodeProcessor::s_IsBBLPrinter=true;
    Slic3r::GCodeProcessor p;
    p.process_file(argv[2]);
    stubs();
    ViewerImpl v;
    v.m_initialized=true;
    Viewer unused;
    v.load(convert(p.result(),{"#16395980","#FFA520"},{"#16395980","#FFA520"},unused,nullptr));
    word(v.m_vertices.size());
    for(auto& x:v.m_vertices){
        put(x.position);put(x.height);put(x.width);put(x.feedrate);put(x.actual_feedrate);
        put(x.mm3_per_mm);put(x.fan_speed);put(x.temperature);put(x.role);put(x.type);
        put(x.gcode_id);put(x.layer_id);put(x.extruder_id);put(x.color_id);put(x.times);
        put(x.layer_duration);put(x.pressure_advance);put(x.acceleration);put(x.jerk);
    }
    put(v.m_total_time);put(v.m_travels_time);
    for(int i=0;i<20;++i)for(int j=0;j<2;++j)
        put(v.m_extrusion_roles.get_time(EGCodeExtrusionRole(i),ETimeMode(j)));
    word(v.m_layers.count());
    for(auto& l:v.m_layers.m_items){put(l.z);put(l.times);put(l.colorprint_options);}
    unsigned view,roles,opts,lo,hi,a,b;
    while(std::cin>>view>>roles>>opts>>lo>>hi>>a>>b && v.m_layers.count()){
        auto& s=v.m_settings;
        s.view_type=EViewType(view);
        for(int i=0;i<20;++i)s.extrusion_roles_visibility[i]=roles>>i&1;
        for(int i=0;i<9;++i)s.options_visibility[i]=opts>>i&1;
        v.m_layers.set_view_range(lo%v.m_layers.count(),hi%v.m_layers.count());
        v.update_view_full_range();
        v.m_view_range.set_visible(a,b);
        v.update_colors();v.update_enabled_entities();
        for(auto x:v.m_view_range.get_full())word(x);
        for(auto x:v.m_view_range.get_visible())word(x);
        if(view>=3 && view<=15)put(v.get_color_range(s.view_type).get_range());
        for(auto c:v.m_vertices_colors)put(c);
        for(auto id:{v.m_enabled_segments_buf_id,v.m_enabled_options_buf_id}){
            word(buffers[id].size());for(auto x:buffers[id])put(x);
        }
    }
}
