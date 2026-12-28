// JSON lines. "settings" uses serialized config values, "vars" adds slicing variables.
#include "libslic3r/PrintConfig.hpp"
#include "libslic3r/PlaceholderParser.hpp"
#include "nlohmann/json.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <fstream>
#include <unistd.h>
using namespace Slic3r;
using json = nlohmann::json;
int main() {
    boost::log::core::get()->set_logging_enabled(false);
    const auto defaults = DynamicPrintConfig::full_print_config();
    PlaceholderParser::ContextData ctx;
    std::string line;
    while (std::getline(std::cin,line)) {
        json r=json::parse(line);
        if (!r.value("continue",false)) {
            ctx = {};
            ctx.global_config=std::make_unique<DynamicConfig>();
        }
        DynamicPrintConfig config=defaults, external;
        if (r.contains("profile")) {
            const std::string path = "/tmp/profile-" + std::to_string(getpid()) + ".json";
            std::ofstream(path) << r["profile"].dump();
            ConfigSubstitutionContext sub(ForwardCompatibilitySubstitutionRule::Enable);
            std::map<std::string,std::string> header;
            std::string reason;
            DynamicPrintConfig profile;
            profile.load_from_json(path,sub,true,header,reason);
            config += std::move(profile);
        }
        for (auto &[k,v]:r["settings"].items())
            config.set_deserialize_strict(k,v.get<std::string>());
        if (r.contains("map"))
            external.set_key_value("filament_map",new ConfigOptionInts(r["map"].get<std::vector<int>>()));
        DynamicConfig outputs;
        PlaceholderParser p(&external);
        p.apply_config(config);
        for (auto &[k,v]:r["vars"].items()) {
            if(k=="position") outputs.set_key_value(k,new ConfigOptionFloats(v.get<std::vector<double>>()));
            else if(k=="is_extruder_used") p.set(k,new ConfigOptionBools(v.get<std::vector<unsigned char>>()));
            else if(v.is_boolean()) p.set(k,v.get<bool>());
            else if(v.is_number_integer()) p.set(k,v.get<int>());
            else if(v.is_number_float()) p.set(k,v.get<double>());
            else if(v.is_array()) p.set(k,new ConfigOptionFloats(v.get<std::vector<double>>()));
            else p.set(k,v.get<std::string>());
        }
        for(auto &[k,v]:r["tags"].items()) p.set_deferred(k,v.get<std::string>());
        PlaceholderParser::check_inactive_branches=r.value("check",false);
        const std::string s=r.at("text");
        try {
            std::string out=r.value("bool",false) ?
                (PlaceholderParser::evaluate_boolean_expression(s,p.config())?"true":"false") :
                p.process(s,r.value("id",0),nullptr,&outputs,r.value("context",true)?&ctx:nullptr);
            std::cout<<json({{"ok",out}}).dump()<<'\n';
        } catch(const std::exception &e) { std::cout<<json({{"error",e.what()}}).dump()<<'\n'; }
    }
}
