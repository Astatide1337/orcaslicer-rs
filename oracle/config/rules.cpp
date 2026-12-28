// JSON requests for PrintConfig rules. Values use the option's serialized form.
#include "libslic3r/PrintConfig.hpp"
#include "libslic3r/FilamentMixer.hpp"
#include "libslic3r/Utils.hpp"
#include "nlohmann/json.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
using json = nlohmann::json;

template<class T> std::string bits(T value) {
    uint64_t n = 0;
    std::memcpy(&n, &value, sizeof(value));
    std::ostringstream s;
    s << std::hex << n;
    return s.str();
}
DynamicPrintConfig load(const json &values) {
    DynamicPrintConfig c;
    for (auto it = values.begin(); it != values.end(); ++it) {
        if (it.key() == "filament_id") c.set_key_value(it.key(), new ConfigOptionStrings());
        auto *opt = c.option(it.key(), true);
        if (!opt || !opt->deserialize(it.value().get<std::string>()))
            throw std::runtime_error(it.key());
    }
    return c;
}
json run(const json &r) {
    auto c = load(r.at("values"));
    json out = json::object();
    std::string action = r.at("action");
    if (action == "normalize") c.normalize_fdm(r.at("used"));
    if (action == "stages") {
        c.normalize_fdm_1();
        out["changes"] = c.normalize_fdm_2(r.at("objects"), r.at("used"));
    }
    if (action == "sla") handle_legacy_sla(c);
    if (action == "resize") {
        c.set_num_extruders(r.at("n"));
        c.set_num_filaments(r.at("m"));
    }
    if (action == "validate") out["errors"] = c.validate(r.at("cli"));
    if (action == "inspect") {
        int n = 0;
        std::string display;
        out["type"] = c.get_filament_type(display, r.at("id"));
        out["display"] = display;
        out["support"] = c.support_different_extruders(n);
        out["count"] = n;
        out["different"] = c.is_using_different_extruders();
        out["multi"] = c.has_multi_variant_filament();
        out["distance"] = bits(min_object_distance(c));
        out["skirt"] = bits(get_real_skirt_dist(c));
        out["xl"] = is_XL_printer(c);
    }
    if (action == "bed") {
        std::string s = r.at("text");
        out["valid"] = is_valid_bed_exclude_volumes_string(s, r.at("height"));
        out["syntax"] = is_bed_exclusion_volume_syntax(s);
        append_bed_exclude_volumes(c, s);
        out["mode"] = int(active_bed_exclude_volume_mode(c));
        out["regions"] = json::array();
        for (auto &region : get_bed_excluded_regions(c)) {
            json points = json::array();
            for (const auto &p : region.polygon.points) points.push_back({p.x(), p.y()});
            out["regions"].push_back({points, bits(region.z_min), bits(region.z_max),
                                      region.has_z_range, region.is_collision_volume()});
        }
    }
    if (action == "device") {
        auto a = load(r.at("a")), b = load(r.at("b"));
        set_filament_dev_options(c, {&a, &b});
        out["ams"] = save_extruder_ams_count_to_string(get_extruder_ams_count(r.at("ams")));
        out["stats"] = save_extruder_nozzle_stats_to_string(get_extruder_nozzle_stats(r.at("stats")));
        out["supported"] = get_extruder_supported_nozzle_volume_types(c, 0);
        out["volume"] = int(convert_to_nvt_type(r.at("variant")));
        out["base"] = get_config_index_base(nvtHighFlow, etDirectDrive, 1, r.at("variants"), r.at("ids"));
        out["index"] = c.get_index_for_extruder(2, "printer_extruder_id", etDirectDrive,
                                                 nvtHybrid, "printer_extruder_variant", 2);
        PrintConfig cfg;
        cfg.apply(c, true);
        out["diameter"] = bits(nozzle_diameter_for_filament(cfg, 1, true));
        out["map"] = effective_physical_extruder_map(&cfg.filament_map, 2).values;
    }
    if (action == "override") {
        auto old = load(r.at("old"));
        std::vector<int> indices = r.at("indices");
        t_config_option_keys diff;
        DynamicPrintConfig overrides;
        std::string key = r.at("key");
        compute_filament_override_value(key, old.option(key), c.option(key), c.option("filament_" + key),
                                        c, diff, overrides, indices);
        if (!diff.empty()) out["override"] = overrides.opt_serialize(key);
    }
    if (action == "metadata") {
        ensure_filament_variant_columns(c, r.at("n"));
        normalize_filament_values_to_variants(c);
        resize_mixed_filament_metadata(c, r.at("n"), r.at("m"));
    }
    if (action == "static") {
        FullPrintConfig full;
        update_static_print_config_from_dynamic(full, c, r.at("indices"), print_options_with_variant);
        for (const auto &k : c.keys()) out["static"][k] = full.opt_serialize(k);
    }
    if (action == "mix") {
        std::string s = r.at("text");
        auto curve = parse_gradient_curve(s);
        out["curve"] = serialize_gradient_curve(curve);
        out["sample"] = bits(sample_gradient_curve(curve, r.at("t")));
        out["components"] = parse_mixed_components(r.at("components"));
        std::vector<unsigned char> flags{0, 0, 1};
        std::vector<std::string> components{"", "", r.at("components")};
        out["integrity"] = check_mixed_filament_integrity(flags, components, 2);
        out["types"] = check_mixed_filament_type_consistency(flags, components, {"PLA", "PETG"});
        out["expanded"] = expand_mixed_filaments({2, 0, 3}, flags, components);
        remap_mixed_components_on_delete(flags, components, 1);
        out["remapped"] = components;
        out["formatted"] = format_mixed_ratios(r.at("weights"));
        for (double x : parse_mixed_ratios(r.at("ratios"), r.at("n"))) out["ratios"].push_back(bits(x));
        float red, green, blue;
        filament_mixer_lerp_linear_float(.13f, .8f, 1.f, .9f, .1f, .05f, r.at("t"), &red, &green, &blue);
        out["linear"] = {bits(red), bits(green), bits(blue)};
        out["blend"] = blend_color(r.at("a"), r.at("b"), r.at("t"));
        out["multi"] = blend_color_multi(r.at("colors"), r.at("weights"));
    }
    if (action == "restore") {
        auto src = load(r.at("new"));
        std::vector<int> indices = r.at("indices");
        auto *o = dynamic_cast<ConfigOptionVectorBase*>(c.option("nozzle_diameter"));
        o->set_with_restore_2(dynamic_cast<ConfigOptionVectorBase*>(src.option("nozzle_diameter")), indices, r.at("start"), r.at("len"), true);
        out["source"] = src.opt_serialize("nozzle_diameter");
    }
    if (r.contains("new") && action != "restore") {
        auto other = load(r.at("new"));
        std::string id = "print_extruder_id", variant = "print_extruder_variant";
        auto keys = print_options_with_variant;
        std::set<std::string> pairs = printer_options_with_variant_2;
        std::vector<std::string> names = r.at("names");
        if (action == "single") c.update_values_from_single_to_multi(other, keys, id, variant);
        if (action == "multi") c.update_values_from_multi_to_multi(other, keys, id, variant, names);
        if (action == "object") c.update_values_from_multi_to_multi_2(r.at("old"), names, other, keys);
        if (action == "base") {
            std::set<std::string> diff = r.at("diff");
            c.update_non_diff_values_to_base_config(other, c.keys(), diff, id, variant, keys, pairs);
        }
        if (action == "child") c.update_diff_values_to_child_config(other,id,variant,keys,pairs);
        int n = 0;
        other.support_different_extruders(n);
        std::vector<std::vector<NozzleVolumeType>> volumes;
        int total = other.get_extruder_nozzle_volume_count(n,volumes);
        if (action == "printer") out["indices"] = c.update_values_to_printer_extruders(other,n,total,volumes,keys,id,variant);
        if (action == "filaments") c.update_values_to_printer_extruders_for_multiple_filaments(other,n,total,filament_options_with_variant,"filament_self_index","filament_extruder_variant");
        if (action == "slots") {
            std::vector<int> indices;
            std::unordered_map<int, std::vector<FilamentVariantUse>> uses;
            uses[0] = {{etDirectDrive,nvtHighFlow,1}, {etDirectDrive,nvtStandard,0}};
            c.update_filament_config_values_for_multiple_extruders(other,uses,n,total,filament_options_with_variant,"filament_self_index","filament_extruder_variant",&indices);
            out["indices"] = indices;
        }
    }
    for (const auto &k : c.keys()) {
        out["values"][k] = c.opt_serialize(k);
        const auto *o = c.option(k);
        if (auto *v = dynamic_cast<const ConfigOptionFloat*>(o)) out["bits"][k] = bits(v->value);
        if (auto *v = dynamic_cast<const ConfigOptionVector<double>*>(o))
            for (double x : v->values) out["bits"][k].push_back(bits(x));
        if (auto *v = dynamic_cast<const ConfigOptionVector<FloatOrPercent>*>(o))
            for (auto x : v->values) out["bits"][k].push_back(bits(x.value));
        if (auto *v = dynamic_cast<const ConfigOptionPoints*>(o))
            for (auto &p : v->values) out["bits"][k].push_back({bits(p.x()), bits(p.y())});
    }
    return out;
}
int main() {
    set_resources_dir("/ref/resources");
    boost::log::core::get()->set_logging_enabled(false);
    std::string line;
    while (std::getline(std::cin,line)) {
        try { std::cout << run(json::parse(line)).dump() << std::endl; }
        catch (const std::exception &e) { std::cerr << line << "\n" << e.what() << "\n"; return 1; }
    }
}
