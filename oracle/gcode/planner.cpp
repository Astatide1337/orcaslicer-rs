#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "libslic3r/PrintConfig.hpp"
#include "libslic3r/GCode/ExclusionVolumePathCheck.hpp"
#include "libslic3r/GCode/MachineFrameTransform.hpp"
#include "libslic3r/GCodeReader.hpp"
#include "libslic3r/BuildVolume.hpp"
#include "libslic3r/MultiNozzleUtils.hpp"
#include <iostream>
#include <cstring>
// Observe the queue before the processor discards its motion blocks.
#define private public
#include "GCode/GCodeProcessor.hpp"
#undef private
using namespace Slic3r;
template<class T> void bits(T x) {
    uint64_t u=0;
    std::memcpy(&u,&x,sizeof x);
    std::cout<<std::hex<<u<<' '<<std::dec;
}
int main(){
    unsigned klipper,n,keep;
    while(std::cin>>klipper>>n>>keep){
        GCodeProcessor::TimeMachine m;
        m.reset(); m.enabled=true; m.klipper=klipper;
        GCodeProcessorResult r;
        r.moves.resize(n+1);
        for(unsigned i=1;i<=n;++i){
            GCodeProcessor::TimeBlock b;
            std::cin>>b.distance>>b.acceleration>>b.max_entry_speed>>b.safe_feedrate
                    >>b.max_mcr_entry_speed_sqr>>b.mcr_delta_v2>>b.feedrate_profile.entry
                    >>b.feedrate_profile.cruise>>b.flags.nominal_length;
            b.flags.recalculate=true;
            b.layer_id=i%3;
            b.flags.prepare_stage=i%2;
            b.move_id=b.g1_line_id=i;
            b.move_type=r.moves[i].type=i%3?EMoveType::Extrude:EMoveType::Travel;
            r.moves[i].position={i*1.7f,i*0.4f,i*0.05f};
            r.moves[i].width=i*0.35f;
            b.calculate_trapezoid();
            m.blocks.push_back(b);
        }
        using Mode=PrintEstimatedStatistics::ETimeMode;
        m.calculate_time(r,Mode::Normal,keep,1.7f,EMoveType::Travel);
        bits(m.time);bits(m.prepare_time);bits(m.first_layer_time);bits(m.gcode_time.cache);
        bits(unsigned(m.blocks.size()));
        for(auto &b:m.blocks){bits(b.feedrate_profile.entry);bits(b.feedrate_profile.exit);bits(b.max_entry_speed);}
        m.calculate_time(r,Mode::Normal,0,0,EMoveType::Noop,true);
        bits(m.time);bits(m.prepare_time);bits(m.first_layer_time);bits(m.gcode_time.cache);
        for(auto &v:r.moves){bits(v.time[0]);bits(v.actual_feedrate);}
        for(auto &v:m.actual_speed_moves){
            bits(v.move_id);bits(v.actual_feedrate);
            if(v.position){for(int j=0;j<3;++j)bits((*v.position)[j]);bits(*v.width);}
        }
        std::cout<<'\n';
    }
}
