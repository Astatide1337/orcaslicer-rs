// Runs the configuration requests on stdin, one JSON object per line, and
// prints what the reference makes of them. crates/config/examples/replay.rs
// answers the same requests.
//   {"json": <document>}  {"json_file": path}  {"ini": text}  {"commented": text}
//   {"gcode": text}  {"gcode_file": path}  {"cli": [arguments]}  {"help": show defaults}
// "project": true returns "inherits" with the header, "save": true adds the saved file.
#include "libslic3r/PrintConfig.hpp"
#include "nlohmann/json.hpp"
#include <boost/log/core.hpp>
#include <fstream>
#include <iostream>
#include <unistd.h>
using namespace Slic3r;
using json = nlohmann::json;

static std::string quoted(const std::string &s) { return json(s).dump(-1, ' ', false, json::error_handler_t::replace); }
static void line(const std::string &name, const std::string &text) { std::cout << name << " " << quoted(text) << "\n"; }

static void print(const DynamicPrintConfig &config, const ConfigSubstitutions &substitutions)
{
    for (auto &s : substitutions) line("substituted " + s.opt_def->opt_key + " " + s.new_value->serialize(), s.old_value);
    for (const std::string &k : config.keys()) {
        // The reference refuses to print NaN.
        try { line(k, config.opt_serialize(k)); } catch (const std::exception &) { std::cout << k << " unprintable\n"; }
    }
}

int main()
{
    boost::log::core::get()->set_logging_enabled(false);
    std::ios::sync_with_stdio(false);
    const std::string tmp = "/tmp/orca-config-" + std::to_string(getpid());
    const auto rule = ForwardCompatibilitySubstitutionRule::Enable;
    auto as_file = [&](const std::string &text) { std::ofstream(tmp, std::ios::binary) << text; return tmp; };
    std::string request;
    while (std::getline(std::cin, request)) {
        const json r = json::parse(request);
        std::cout << "request " << request << "\n";
        if (r.contains("json") || r.contains("json_file")) {
            DynamicPrintConfig config;
            ConfigSubstitutionContext context(rule);
            std::map<std::string, std::string> header;
            std::string reason;
            const std::string file = r.contains("json") ? as_file(r["json"].dump()) : r["json_file"].get<std::string>();
            config.load_from_json(file, context, !r.value("project", false), header, reason);
            std::cout << (reason.empty() ? "ok\n" : "failed\n");
            for (auto &[k, v] : header) line("header " + k, v);
            for (auto &k : context.unrecogized_keys) line("ignored", k);
            print(config, context.substitutions);
            if (r.value("save", false)) {
                std::ostringstream os;
                try { config.save_to_json(os, "a \"name\"", "User", "2.5.5.0"); line("saved", os.str()); } catch (const std::exception &) { std::cout << "unprintable\n"; }
            }
        } else if (r.contains("cli")) {
            DynamicPrintAndCLIConfig config;
            std::vector<std::string> args = r["cli"];
            std::vector<const char*> argv{"orca-slicer"};
            for (auto &a : args) argv.push_back(a.c_str());
            t_config_option_keys extra, keys;
            std::ostringstream errors;
            auto *old = std::cerr.rdbuf(errors.rdbuf());
            const bool ok = config.read_cli(int(argv.size()), argv.data(), &extra, &keys);
            std::cerr.rdbuf(old);
            if (!ok) { line("failed", errors.str()); continue; }
            std::cout << "ok\n";
            for (auto &a : extra) line("extra", a);
            for (auto &k : keys) line("key", k);
            print(config, {});
        } else if (r.contains("help")) {
            for (const ConfigDef *def : {(const ConfigDef*)&cli_actions_config_def, (const ConfigDef*)&cli_transform_config_def, (const ConfigDef*)&cli_misc_config_def, (const ConfigDef*)&print_config_def}) {
                std::ostringstream os;
                def->print_cli_help(os, r["help"]);
                line("help", os.str());
            }
        } else {
            DynamicPrintConfig config;
            ConfigSubstitutions s;
            const bool gcode = r.contains("gcode") || r.contains("gcode_file");
            try {
                if (r.contains("ini")) s = config.load_from_ini_string(r["ini"], rule);
                else if (r.contains("commented")) s = config.load_from_ini_string_commented(r["commented"].get<std::string>(), rule);
                else s = config.load_from_gcode_file(r.contains("gcode") ? as_file(r["gcode"]) : r["gcode_file"].get<std::string>(), rule);
                std::cout << "ok\n";
            } catch (const std::exception &e) {
                if (gcode) std::cout << "failed\n"; else line("failed", e.what());
            }
            print(config, s);
        }
    }
    unlink(tmp.c_str());
}
