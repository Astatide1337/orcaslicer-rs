"""Build the reference logic for AMS inlet advice without opening a C++ window."""
from pathlib import Path
import subprocess
import sys

reference = Path.home() / '.local/share/orcaslicer-rs/reference/src/slic3r/GUI/SelectMachine.cpp'
output = Path(sys.argv[1]).resolve()
source = output.with_suffix('.cpp')
body = reference.read_text().split('if (pos2group.size() == 1) {', 1)[1].split('return suggest_pos_map;', 1)[0]
source.write_text('''
#include "MultiNozzleUtils.hpp"
#include <nlohmann/json.hpp>
#include <iostream>
#include <map>
#include <set>
using nlohmann::json;

struct DevFilaSwitch { enum SwitchPos { POS_IN_A, POS_IN_B }; };

json compare(const json& request)
{
    using namespace Slic3r::MultiNozzleUtils;
    auto assignment = request["assignment"].get<std::vector<int>>();
    auto used = request["used"].get<std::vector<int>>();
    auto groups = request["groups"].get<std::vector<int>>();
    auto filaments = request["filaments"].get<std::vector<int>>();
    auto heads = request["heads"].get<std::vector<int>>();
    double load = request["load"], unload = request["unload"];
    FilamentChangeTimeParams params{float(load / 2), float(unload / 2), float(load), float(unload)};
    std::vector<NozzleInfo> nozzles{
        {"0.4", Slic3r::nvtStandard, 0, 0}, {"0.4", Slic3r::nvtStandard, 1, 1}
    };
    if (request.contains("mounts")) {
        nozzles.clear();
        for (int head : request.at("mounts").get<std::vector<int>>())
            nozzles.push_back({"0.4", Slic3r::nvtStandard, head, int(nozzles.size())});
        auto preload = request.at("preload").get<std::vector<bool>>();
        const auto r = simulate_filament_change_time(used, nozzles, filaments, heads, groups, params, preload, true);
        return json::array({r.actual_time, r.sliced_time});
    }
    auto result = simulate_filament_change_time(used, nozzles, filaments, heads, groups, params, {false, false}, true);

    struct Item { int id; };
    std::vector<Item> m_ams_mapping_result;
    std::map<int, std::set<int>> pos2group;
    std::set<int> in_a_fila_set, in_b_fila_set;
    std::map<int, DevFilaSwitch::SwitchPos> suggest_pos_map;
    for (size_t i = 0; i < used.size(); ++i) {
        const int filament = used[i];
        m_ams_mapping_result.push_back({filament});
        pos2group[assignment.at(filament)].insert(filament);
        (groups[i] == 0 ? in_a_fila_set : in_b_fila_set).insert(filament);
    }
    if (pos2group.size() == 1) {
''' + body + '''
    return json{{"target", suggest_pos_map}, {"gap", float(result.actual_time - result.sliced_time)}};
}

int main()
{
    json input, output = json::array();
    std::cin >> input;
    for (const auto& request : input)
        output.push_back(compare(request));
    std::cout << output << std::endl;
}
''')
subprocess.run(['oracle/reference_program.sh', source, output], check=True)
