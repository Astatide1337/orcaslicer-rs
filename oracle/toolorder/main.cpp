#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include <nlohmann/json.hpp>
#include <iostream>
#include <numeric>
#include "FilamentGroupUtils.hpp"
#include "FilamentGroup.hpp"
#include "FlushVolPredictor.hpp"
#include "GCode/ToolOrderUtils.hpp"
using namespace Slic3r;
using namespace FilamentGroupUtils;
using json = nlohmann::json;
using Ids = std::vector<int>;
using Tools = std::vector<unsigned>;
using Layers = std::vector<Tools>;
using Limits = std::unordered_map<int, Ids>;

json run(const json &q) {
    auto m = q.at("m").get<std::vector<FlushMatrix>>();
    auto l = q.at("l").get<Ids>(), r = q.at("r").get<Ids>(), g = q.at("g").get<Ids>();
    auto a = q.at("a").get<Limits>(), b = q.at("b").get<Limits>();
    auto caps = q.at("caps").get<Ids>();
    auto groups = q.at("groups").get<std::vector<std::pair<std::set<int>, int>>>();
    json out = json::array();
    out.push_back(MaxFlowSolver(l, r, a, b, {}, caps, groups).solve());
    out.push_back(GeneralMinCostSolver(m[0], l, r).solve());
    out.push_back(MinFlushFlowSolver(m[0], l, r, a, b, {}, caps, groups).solve());
    out.push_back(MatchModeGroupSolver(m[0], l, r, caps, b).solve());
    for (int i : q.at("dummy").get<Ids>())
        r[i] = -1;
    out.push_back(GroupMinCostFlowSolver(m, l, r, g, a, b).solve());
    out.push_back(GeneralMinCostLowerBoundsSolver(m, l, r, g, a, b).solve());
    auto layers = q.at("layers").get<Layers>();
    auto custom = q.at("custom").get<std::vector<Ids>>();
    auto seq = [&](int i, Ids &v) {
        v = custom[i];
        return !v.empty();
    };
    int start = q.at("start");
    float cost = 0;
    auto order =
        get_extruders_order(m[0], q.at("current").get<Tools>(), layers.front(),
                            start < 0 ? std::nullopt : std::optional<unsigned>(start), q.at("forecast"), &cost);
    uint32_t bits;
    memcpy(&bits, &cost, 4);
    out.push_back({order, bits});
    Tools used(m.front().size());
    std::iota(used.begin(), used.end(), 0);
    Layers result;
    auto map = q.at("map").get<Ids>();
    auto loaded = q.at("loaded").get<Ids>();
    int total = reorder_filaments_for_minimum_flush_volume(used, map, layers, m, seq, &result,
                                                           {{0, loaded[0]}, {1, loaded[1]}});
    out.push_back({total, result});
    std::vector<MultiNozzleUtils::NozzleInfo> nozzles;
    MultiNozzleUtils::NozzleStatusRecorder status;
    for (int i = 0; i < 4; ++i) {
        MultiNozzleUtils::NozzleInfo n{};
        n.group_id = i;
        n.extruder_id = i % 2;
        nozzles.push_back(n);
        if (loaded[i] >= 0)
            status.set_nozzle_status(i, loaded[i], i % 2);
    }
    status.set_current_extruder_id(q.at("ext"));
    auto ng = MultiNozzleUtils::LayeredNozzleGroupResult::create(q.at("nozzles").get<Ids>(), nozzles, used);
    total = reorder_filaments_for_multi_nozzle_extruder(used, *ng, layers, m, seq, &result, status);
    out.push_back({total, result});
    auto dynamic = MultiNozzleUtils::LayeredNozzleGroupResult::create(
        std::vector<Ids>(layers.size(), q.at("nozzles").get<Ids>()), nozzles, used, layers);
    out.push_back({get_estimate_extruder_change_count(layers, *dynamic),
                   get_estimate_nozzle_change_count(layers, *dynamic),
                   get_estimate_extruder_filament_change_count(*dynamic), build_extruder_nozzle_list(nozzles)});
    using Sets = std::vector<std::set<int>>;
    Sets physical = q.at("physical"), geometric = q.at("geometric"), limits;
    bool ok = collect_unprintable_limits(physical, geometric, limits);
    std::map<int, int> indices;
    extract_unprintable_limit_indices(physical, layers[0], indices);
    out.push_back(
        {ok, limits, indices, check_printable(geometric, indices), update_used_filament_values(l, caps, layers[0])});
    std::vector<std::vector<DynamicPrintConfig>> slots(2);
    for (auto &slot : q.at("slots")) {
        DynamicPrintConfig c;
        int i = 1;
        for (const char *key : {"filament_colour", "filament_type", "tray_name", "filament_id"})
            c.set_key_value(key, new ConfigOptionStrings(std::vector<std::string>{slot[i++].get<std::string>()}));
        c.set_key_value("filament_is_support", new ConfigOptionBools(1, slot[5].get<bool>()));
        slots[slot[0].get<int>()].push_back(c);
    }
    bool ignore = q.at("ignore");
    std::vector<std::map<int, int>> counts = {{{4, caps[0]}}, {{1, caps.back()}}};
    out.push_back(calc_max_group_size(counts, ignore));
    json trays = json::array();
    for (auto &row : build_machine_filaments(slots, counts, ignore))
        for (auto &f : row)
            trays.push_back(
                {f.extruder_id, f.color.to_hex_str(true), f.type, f.is_extended, f.filament_id, f.is_support});
    out.push_back(trays);
    auto active = collect_sorted_used_filaments(layers);
    FlushDistanceEvaluator dist(m, active, layers);
    std::vector<uint64_t> distances;
    for (int e = 0; e < 2; e++)
        for (int i = 0; i < active.size(); i++)
            for (int j = 0; j < active.size(); j++) {
                double v = dist.get_distance(i, j, e);
                uint64_t bits;
                memcpy(&bits, &v, 8);
                distances.push_back(bits);
            }
    out.push_back(distances);
    FilamentGroupContext ctx{};
    ctx.model_info.layer_filaments = layers;
    ctx.model_info.flush_matrix = m;
    ctx.model_info.unprintable_filaments = physical;
    ctx.model_info.filament_info.resize(used.size());
    ctx.machine_info.max_group_size = {caps[0], caps.back()};
    ctx.machine_info.master_extruder_id = map[0];
    ctx.machine_info.prefer_non_model_filament = {true, false};
    ctx.group_info.has_filament_switcher = q.at("switcher");
    ctx.group_info.total_filament_num = used.size();
    ctx.group_info.max_gap_threshold = 0.15;
    ctx.group_info.strategy = ignore ? BestFit : BestCost;
    ctx.group_info.filament_volume_map = q.at("volume").get<Ids>();
    ctx.speed_info.group_with_time = q.at("timed");
    ctx.speed_info.change_time_params = {2.3f, 3.7f, 11.1f, 9.9f};
    ctx.speed_info.ams_preload_enabled = {true, ignore};
    for (int i : used) {
        ctx.speed_info.filament_print_time[i] = {{0, m[0][i][0]}, {1, m[1][i][0]}};
        if (map[i])
            ctx.model_info.filament_info[i].usage_type = SupportOnly;
        if (geometric[0].count(i))
            ctx.model_info.unprintable_volumes[i].insert(nvtStandard);
        if (geometric[1].count(i))
            ctx.model_info.unprintable_volumes[i].insert(nvtTPUHighFlow);
    }
    int nozzle_count = q.at("count");
    for (int i = 0; i < nozzle_count; i++) {
        nozzles[i].volume_type = i ? nvtTPUHighFlow : nvtStandard;
        ctx.nozzle_info.nozzle_list.push_back(nozzles[i]);
        ctx.nozzle_info.extruder_nozzle_list[i % 2].push_back(i);
        ctx.nozzle_info.nozzle_status[i] = loaded[i];
    }
    FilamentGroup grouping(ctx);
    int volume = 0;
    auto best = grouping.calc_filament_group_for_flush(&volume);
    out.push_back({best, volume, grouping.get_memoryed_groups(), grouping.calc_filament_group_for_tpu()});
    ctx.machine_info.machine_filament_info = build_machine_filaments(slots, counts, ignore);
    std::vector<uint32_t> color_bits;
    for (int i : used) {
        auto &f = ctx.model_info.filament_info[i];
        auto &row = q.at("model")[i];
        f.color = FilamentGroupUtils::Color(row[0].get<std::string>());
        f.type = row[1].get<std::string>();
        f.is_support = row[2].get<bool>();
        ctx.model_info.filament_ids.push_back(row[3].get<std::string>());
        for (auto &ext : ctx.machine_info.machine_filament_info)
            for (auto &slot : ext) {
                auto a = f.color, b = slot.color;
                float x = FlushPredict::calc_color_distance(FlushPredict::RGBColor(a.r, a.g, a.b),
                                                            FlushPredict::RGBColor(b.r, b.g, b.b));
                uint32_t v;
                memcpy(&v, &x, 4);
                color_bits.push_back(v);
            }
    }
    out.push_back(color_bits);
    ctx.group_info.mode = MatchMode;
    FilamentGroup matching(ctx);
    out.push_back(matching.calc_filament_group());
    out.push_back(matching.calc_filament_group_for_flush());
    json plans = json::array();
    for (auto &plan : plan_filament_nozzle_mapping_and_order(ctx))
        plans.push_back({plan.fil_order, plan.fil_nozzle_match});
    out.push_back(plans);
    out.push_back(calc_filament_group_for_manual_multi_nozzle(map, ctx));
    if (!color_bits.empty())
        out.push_back(calc_filament_group_for_match_multi_nozzle(ctx));
    return out;
}
int main() {
    std::string line;
    while (std::getline(std::cin, line))
        std::cout << run(json::parse(line)).dump() << '\n';
}
