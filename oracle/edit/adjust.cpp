#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/TextureDisplacement.hpp"
#include <boost/log/core.hpp>
#include <iostream>
using namespace Slic3r;
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    DecodedHeightTexture image;
    TextureAdjustments a;
    unsigned seed;int channels;
    while(std::cin>>image.width>>image.height>>channels>>seed>>a.brightness>>a.contrast>>a.sharpness>>a.blur>>a.hue_deg){
        image.pixels.resize(image.width*image.height);
        image.rgb.resize(channels==3?image.pixels.size()*3:0);
        for(auto& x:image.pixels)x=(seed=1664525*seed+1013904223)>>24;
        for(auto& x:image.rgb)x=(seed=1664525*seed+1013904223)>>24;
        auto out=apply_texture_adjustments(image,a);
        const char *hex="0123456789abcdef";
        for(auto* buf:{&out.pixels,&out.rgb})for(unsigned char b:*buf)std::cout<<hex[b>>4]<<hex[b&15];
        std::cout<<"\n";
    }
}
