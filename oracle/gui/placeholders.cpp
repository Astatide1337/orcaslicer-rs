// Prints the rows of EditGCodeDialog::init_params_list: group, name, type, label, tooltip.
#include "PrintConfig.hpp"
#include <iostream>
using namespace Slic3r;

static std::string escaped(const std::string &text)
{
    std::string out;
    for (char c : text) {
        if (c == '\n') out += "\\n";
        else if (c == '\t') out += "\\t";
        else if (c == '\\') out += "\\\\";
        else out += c;
    }
    return out;
}

static void row(const std::string &group, const std::string &key, const ConfigOptionDef &def)
{
    const ConfigOptionType type = def.is_scalar() ? def.type : static_cast<ConfigOptionType>(def.type - coVectorType);
    const char *name = type == coNone ? "none" : type == coFloat ? "float" : type == coInt ? "integer" :
        type == coString ? "string" : type == coPercent ? "percent" : type == coFloatOrPercent ? "float or percent" :
        type == coPoint ? "point" : type == coBool ? "bool" : type == coEnum ? "enum" : "undef";
    if (!def.full_label.empty()) { std::cerr << key << " has a full label\n"; exit(1); }
    std::cout << group << '\t' << key << '\t' << name << (def.is_scalar() ? "" : "[]") << '\t'
              << escaped(def.label) << '\t' << escaped(def.tooltip) << '\n';
}

template<class Definitions> static void group(const char *title)
{
    const Definitions definitions;
    for (const auto &[key, def] : definitions.options) row(title, key, def);
}

int main()
{
    group<ReadOnlySlicingStatesConfigDef>("[Global] Slicing State/Read Only");
    group<ReadWriteSlicingStatesConfigDef>("[Global] Slicing State/Read Write");
    group<OtherSlicingStatesConfigDef>("Slicing State");
    group<PrintStatisticsConfigDef>("Print Statistics");
    group<ObjectsInfoConfigDef>("Objects Info");
    group<DimensionsConfigDef>("Dimensions");
    group<TemperaturesConfigDef>("Temperatures");
    group<TimestampsConfigDef>("Timestamps");
    group<OtherPresetsConfigDef>("Presets");
    for (const auto &[hook, names] : custom_gcode_specific_placeholders())
        for (const auto &name : names)
            if (auto def = custom_gcode_specific_config_def.get(name); def && def->type != coNone) row("@" + hook, name, *def);
}
