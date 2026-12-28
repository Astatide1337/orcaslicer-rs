// Prints every option definition of the reference as JSON, one object per line.
#include "libslic3r/PrintConfig.hpp"
#include "nlohmann/json.hpp"
#include <cstring>
#include <iostream>
using namespace Slic3r;
using json = nlohmann::ordered_json;

static std::string bits(float f) { uint32_t u; std::memcpy(&u, &f, 4); char b[16]; snprintf(b, 16, "%08x", u); return b; }

static void dump(const char *set, const ConfigDef &def)
{
    // Definition order, which is also the serialization ordinal order.
    for (const auto &[ord, d] : def.by_serialization_key_ordinal) {
        json j;
        j["set"] = set; j["key"] = d->opt_key; j["type"] = int(d->type); j["nullable"] = d->nullable;
        // A new option is a clone of the default, whose class decides about nil.
        j["default_nullable"] = std::unique_ptr<ConfigOption>(d->create_default_option())->nullable();
        if (d->default_value) {
            std::unique_ptr<ConfigOption> o(d->create_default_option());
            if (o->is_vector()) {
                j["default"] = static_cast<ConfigOptionVectorBase*>(o.get())->vserialize();
                if (auto *b = dynamic_cast<ConfigOptionVector<double>*>(o.get())) { json a = json::array(); for (double v : b->values) { char s[40]; snprintf(s, 40, "%.17g", v); a.push_back(s); } j["default_exact"] = a; }
            } else {
                if (o->type() == coString) j["default"] = static_cast<ConfigOptionString*>(o.get())->value;
                else j["default"] = o->serialize();
                if (auto *b = dynamic_cast<ConfigOptionSingle<double>*>(o.get())) { char s[40]; snprintf(s, 40, "%.17g", b->value); j["default_exact"] = s; }
                if (o->type() == coEnum) j["default_int"] = o->getInt();
            }
        }
        j["gui_type"] = int(d->gui_type); j["gui_flags"] = d->gui_flags; j["plugin_type"] = d->plugin_type;
        j["label"] = d->label; j["full_label"] = d->full_label; j["technology"] = int(d->printer_technology);
        j["category"] = d->category; j["tooltip"] = d->tooltip; j["sidetext"] = d->sidetext;
        j["cli"] = d->cli; j["cli_params"] = d->cli_params; j["ratio_over"] = d->ratio_over;
        j["multiline"] = d->multiline; j["full_width"] = d->full_width; j["is_code"] = d->is_code; j["readonly"] = d->readonly;
        j["height"] = d->height; j["width"] = d->width; j["min"] = bits(d->min); j["max"] = bits(d->max);
        char s[40]; snprintf(s, 40, "%.17g", d->max_literal); j["max_literal"] = s;
        j["mode"] = int(d->mode); j["aliases"] = d->aliases; j["shortcut"] = d->shortcut;
        j["enum_values"] = d->enum_values; j["enum_labels"] = d->enum_labels;
        if (d->enum_keys_map) { json m = json::array(); for (auto &[k, v] : *d->enum_keys_map) m.push_back({k, v}); j["enum_map"] = m; }
        std::cout << j.dump() << "\n";
    }
}

int main()
{
    dump("print", print_config_def);
    dump("cli_actions", cli_actions_config_def);
    dump("cli_transform", cli_transform_config_def);
    dump("cli_misc", cli_misc_config_def);
    // Members of the static configs, as the macros list them.
    auto keys = [](const char *name, const ConfigBase &c) { json j; j["static"] = name; j["keys"] = c.keys(); json n = json::array(); for (auto &k : c.keys()) if (c.option(k)->nullable()) n.push_back(k); j["nullable"] = n; std::cout << j.dump() << "\n"; };
    keys("PrintObjectConfig", PrintObjectConfig::defaults());
    keys("PrintRegionConfig", PrintRegionConfig::defaults());
    keys("MachineEnvelopeConfig", MachineEnvelopeConfig::defaults());
    keys("GCodeConfig", GCodeConfig::defaults());
    keys("PrintConfig", PrintConfig::defaults());
    keys("FullPrintConfig", FullPrintConfig::defaults());
}
