#include "PresetBundle.hpp"
#include "AppConfig.hpp"
#include "Utils.hpp"
#include <nlohmann/json.hpp>
#include <iostream>
#include <fstream>
#include <tbb/global_control.h>
using namespace Slic3r;
using Json = nlohmann::json;
int main(int argc,char **argv) {
    tbb::global_control limit(tbb::global_control::max_allowed_parallelism, 3);
    set_data_dir(argv[1]);
    std::ofstream out(argv[2]);
    PresetBundle bundle;
    auto dump = [&](std::string kind, const Preset &p) {
        Json c = Json::object();
        for (auto &k : p.config.keys()) c[k] = p.config.opt_serialize(k);
        out << Json::array({kind,p.name,p.alias,p.renamed_from,p.filament_id,p.setting_id,c}).dump() << '\n';
    };
    if(argc==3) {
        dump("machine",bundle.printers.default_preset());
        dump("filament",bundle.filaments.default_preset());
        dump("process",bundle.prints.default_preset());
        return 0;
    }
    std::vector<PresetBundle::VendorSource> sources;
    for(int i=4;i<argc;i++) sources.push_back({argv[i],argv[3]});
    auto result = bundle.load_vendors(sources,ForwardCompatibilitySubstitutionRule::Enable,false);
    std::cerr << result.second;
    for(auto &p:bundle.printers.get_presets()) if(p.is_system) dump("machine",p);
    for(auto &p:bundle.filaments.get_presets()) if(p.is_system) dump("filament",p);
    for(auto &p:bundle.prints.get_presets()) if(p.is_system) dump("process",p);
}
