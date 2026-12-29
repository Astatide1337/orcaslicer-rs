#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "GCode/GCodeProcessor.hpp"
#include "Utils.hpp"
#include "Color.hpp"
#include <boost/log/core.hpp>
#include <boost/log/trivial.hpp>
#include <boost/nowide/cstdio.hpp>
#include "LocalesUtils.hpp"
#include <filesystem>
#include <fstream>
#include <unistd.h>
#include <glad/gl.h>
#include <EGL/egl.h>
#include "libvgcode/include/Viewer.hpp"
#include "libvgcode/include/GCodeInputData.hpp"
#define private public
#include "libvgcode/src/ViewerImpl.hpp"
#undef private
#include "wrapper.inc"
#include "obj.inc"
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
    // The program knows this from the selected printer.
    {
        std::ifstream file(argv[2]);
        const std::string key="; printer_model = ";
        std::string line;
        Slic3r::GCodeProcessor::s_IsBBLPrinter=true;
        while(std::getline(file,line))
            if(line.rfind(key,0)==0)
                Slic3r::GCodeProcessor::s_IsBBLPrinter=line.size()==key.size()||line.rfind("Bambu Lab",key.size())==key.size();
    }
    Slic3r::GCodeProcessor p;
    p.process_file(argv[2]);
    ViewerImpl v;
    if(argc==4){
        auto display=eglGetDisplay(EGL_DEFAULT_DISPLAY);
        if(!eglInitialize(display,nullptr,nullptr)||!eglBindAPI(EGL_OPENGL_API))return 2;
        EGLint attrs[]={EGL_SURFACE_TYPE,EGL_PBUFFER_BIT,EGL_RENDERABLE_TYPE,EGL_OPENGL_BIT,
            EGL_RED_SIZE,8,EGL_GREEN_SIZE,8,EGL_BLUE_SIZE,8,EGL_ALPHA_SIZE,8,EGL_DEPTH_SIZE,24,EGL_NONE};
        EGLConfig config; EGLint count;
        if(!eglChooseConfig(display,attrs,&config,1,&count)||!count)return 3;
        EGLint size[]={EGL_WIDTH,512,EGL_HEIGHT,512,EGL_NONE};
        auto surface=eglCreatePbufferSurface(display,config,size);
        auto context=eglCreateContext(display,config,EGL_NO_CONTEXT,nullptr);
        if(!eglMakeCurrent(display,surface,surface,context))return 4;
        v.init("4.5");
        std::cerr<<glGetString(GL_RENDERER)<<std::endl;
        for(auto key:{EGL_RED_SIZE,EGL_GREEN_SIZE,EGL_BLUE_SIZE,EGL_ALPHA_SIZE}){EGLint bits;eglGetConfigAttrib(display,config,key,&bits);std::cerr<<bits<<" ";}std::cerr<<std::endl;
    }else{
        stubs();
        v.m_initialized=true;
    }
    Viewer unused;
    v.load(convert(p.result(),{"#16395980","#FFA520"},{"#16395980","#FFA520"},unused,nullptr));
    if(argc==4){
        glEnable(GL_DEPTH_TEST);
        glClearColor(0,0,0,1);
        glClear(GL_COLOR_BUFFER_BIT|GL_DEPTH_BUFFER_BIT);
        v.render({1,0,0,0, 0,1,0,0, 0,0,1,0, -16,-16,-50,1},
                 {0.0625,0,0,0, 0,0.0625,0,0, 0,0,-0.02f,0, 0,0,-1,1});
        std::vector<unsigned char> pixels(512*512*4);
        glReadPixels(0,0,512,512,GL_RGBA,GL_UNSIGNED_BYTE,pixels.data());
        for(int i=511;i>=0;--i)std::fwrite(&pixels[i*2048],1,2048,stdout);
        return glGetError()!=GL_NO_ERROR;
    }
    // The legend selects processor estimates in preference to the libvgcode sum.
    const auto& res = p.result();
    const auto& stats = res.print_statistics;
    for (const auto& mode : stats.modes) {
        put(mode.time);
        put(mode.prepare_time);
    }
    std::map<size_t,std::array<double,8>> usage;
    std::map<size_t,double> costs;
    int column = 0;
    for (auto volumes : {&stats.model_volumes_per_extruder, &stats.support_volumes_per_extruder,
                         &stats.flush_per_filament, &stats.wipe_tower_volumes_per_extruder}) {
        for (auto [id, volume] : *volumes) {
            if (id >= res.filament_diameters.size() || id >= res.filament_densities.size()) continue;
            double radius = 0.5 * res.filament_diameters[id];
            if (radius <= 0) continue;
            usage[id][column] = 0.001 * volume / (M_PI * (radius * radius));
            const double grams = volume * res.filament_densities[id] * 0.001;
            usage[id][column+1] = grams;
            if (id < res.filament_costs.size()) costs[id] += grams * res.filament_costs[id] * 0.001;
        }
        column += 2;
    }
    word(usage.size());
    for (const auto& [id, row] : usage) {
        word(id);
        put(row);
        put(costs[id]);
    }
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
        s.top_layer_only_view_range=opts&512;
        for(int i=0;i<20;++i)s.extrusion_roles_visibility[i]=roles>>i&1;
        for(int i=0;i<9;++i)s.options_visibility[i]=opts>>i&1;
        v.m_layers.set_view_range(lo%v.m_layers.count(),hi%v.m_layers.count());
        v.update_view_full_range();
        v.m_view_range.set_visible(a,b);
        v.update_colors();v.update_enabled_entities();
        for(auto x:v.m_view_range.get_full())word(x);
        for(auto x:v.m_view_range.get_enabled())word(x);
        for(auto x:v.m_view_range.get_visible())word(x);
        if(view>=3 && view<=15){
            const auto& range=v.get_color_range(s.view_type);
            put(range.get_range());
            auto values=range.get_values();
            word(values.size());
            for(auto x:values)put(x);
        }
        for(auto c:v.m_vertices_colors)put(c);
        for(auto id:{v.m_enabled_segments_buf_id,v.m_enabled_options_buf_id}){
            word(buffers[id].size());for(auto x:buffers[id])put(x);
        }
        // Large plates would only repeat the same cases many million times.
        if(v.m_vertices.size()<20000){
            const auto dir=std::filesystem::path("/tmp/orca-obj-"+std::to_string(getpid()));
            std::filesystem::create_directory(dir);
            Slic3r::GUI::ToolpathsObjExporter(v).export_to((dir/"toolpaths.obj").string());
            for(auto name:{"toolpaths.obj","toolpaths.mtl"}){
                std::ifstream file(dir/name,std::ios::binary);
                std::string text((std::istreambuf_iterator<char>(file)),{});
                word(text.size());std::fwrite(text.data(),1,text.size(),stdout);
            }
            std::filesystem::remove_all(dir);
        }
    }
}
