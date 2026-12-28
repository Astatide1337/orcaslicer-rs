#include "Thread.hpp"
#include "PresetBundle.hpp"
#include "AppConfig.hpp"
#include "Utils.hpp"
#include <nlohmann/json.hpp>
#include <iostream>
#include <fstream>
#include <tbb/global_control.h>
using namespace Slic3r;
using Json = nlohmann::json;
static std::string exact(const ConfigOption *o) {
    std::string s=o->serialize();
    auto add=[&](double d) {
        uint64_t bits;
        memcpy(&bits,&d,sizeof bits);
        char buf[18];
        snprintf(buf,sizeof buf,"#%016llx",(unsigned long long)bits);
        s+=buf;
    };
    if(auto v=dynamic_cast<const ConfigOptionFloat*>(o)) add(v->value);
    if(auto v=dynamic_cast<const ConfigOptionVector<double>*>(o)) for(double d:v->values) add(d);
    if(auto v=dynamic_cast<const ConfigOptionVector<FloatOrPercent>*>(o)) for(auto d:v->values) add(d.value);
    if(auto v=dynamic_cast<const ConfigOptionPoint*>(o)) {add(v->value.x());add(v->value.y());}
    if(auto v=dynamic_cast<const ConfigOptionPoint3*>(o)) {add(v->value.x());add(v->value.y());add(v->value.z());}
    if(auto v=dynamic_cast<const ConfigOptionPoints*>(o)) for(auto &p:v->values){add(p.x());add(p.y());}
    if(auto v=dynamic_cast<const ConfigOptionPointsGroups*>(o)) for(auto &g:v->values) for(auto &p:g){add(p.x());add(p.y());}
    return s;
}
int main(int argc,char **argv) {
    tbb::global_control limit(tbb::global_control::max_allowed_parallelism, 3);
    set_data_dir(argv[1]);
    std::ofstream out(argv[2]);
    PresetBundle bundle;
    auto dump = [&](std::string kind, const Preset &p) {
        Json c = Json::object();
        for (auto &k : p.config.keys()) c[k] = exact(p.config.option(k));
        out << Json::array({kind,p.name,p.alias,p.renamed_from,p.filament_id,p.setting_id,c}).dump() << '\n';
    };
    if(argc==3) {
        save_main_thread_id(); AppConfig app; if(app.load_if_exists().empty()) app.save(); else return 3;
        dump("machine",bundle.printers.default_preset());
        dump("filament",bundle.filaments.default_preset());
        dump("process",bundle.prints.default_preset());
        return 0;
    }
    if(argc==4){ ConfigSubstitutionContext ctx{ForwardCompatibilitySubstitutionRule::Enable}; DynamicPrintConfig delta; std::map<std::string,std::string> header; std::string reason; delta.load_from_json(argv[3],ctx,true,header,reason); out << (reason.empty()?"ok":"error"); return 0; }
    std::vector<PresetBundle::VendorSource> sources;
    for(int i=4;i<argc;i++) sources.push_back({argv[i],argv[3]});
    auto result = bundle.load_vendors(sources,ForwardCompatibilitySubstitutionRule::Enable,false);
    std::cerr << result.second;
    for(auto &p:bundle.printers.get_presets()) if(p.is_system) dump("machine",p);
    for(auto &p:bundle.filaments.get_presets()) if(p.is_system) dump("filament",p);
    for(auto &p:bundle.prints.get_presets()) if(p.is_system) dump("process",p);
    std::string line;
    while(std::getline(std::cin,line)){
        auto req=Json::parse(line);
        std::string printer=req[0], filament=req[1], process=req[2];
        bundle.printers.select_preset_by_name(printer,true);
        bundle.filaments.select_preset_by_name(filament,true);
        bundle.prints.select_preset_by_name(process,true);
        bundle.filament_presets={filament};
        auto &edit=bundle.prints.get_edited_preset();
        edit.config.opt_int("wall_loops")=req[3].get<int>();
        auto p=bundle.printers.get_edited_preset_with_vendor_profile();
        auto f=bundle.filaments.get_edited_preset_with_vendor_profile();
        auto s=bundle.prints.get_edited_preset_with_vendor_profile();
        out << Json::array({bundle.prints.current_dirty_options(), is_compatible_with_printer(s,p),is_compatible_with_printer(f,p),is_compatible_with_print(f,s,p)}).dump() << '\n';
        for(bool secure:{false,true}){
            auto cfg=secure?bundle.full_config_secure():bundle.full_config();
            Json c=Json::object();
            for(auto &k:cfg.keys()) c[k]=exact(cfg.option(k));
            out << c.dump() << '\n';
        }
        if(req.size()>4){
            std::string name=req[4], dir=argv[1];
            auto user=edit;
            user.is_system=false; user.vendor=nullptr; user.name=name;
            user.file=dir+"/cpp/"+name+".json";
            user.config.opt_string("inherits")=process;
            if(!user.save(&bundle.prints.get_selected_preset().config)) return 1;
            ConfigSubstitutionContext ctx{ForwardCompatibilitySubstitutionRule::Enable};
            DynamicPrintConfig delta;
            std::map<std::string,std::string> header;
            std::string reason;
            delta.load_from_json(dir+"/rust/"+name+".json",ctx,true,header,reason);
            if(!reason.empty()) return 2;
            auto merged=bundle.prints.get_selected_preset().config;
            merged.apply(delta);
            out << Json::array({header["name"],merged.opt_string("inherits"),merged.opt_int("wall_loops")}).dump() << '\n';
        }
    }
}
