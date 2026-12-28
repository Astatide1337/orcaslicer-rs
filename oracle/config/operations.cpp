// Value and vector operations of the configuration, answered by the reference.
// crates/config/examples/operations.rs answers the same rows.
// Each row holds an operation, four destination ints, four source ints and two indices (-1..1).
#include "libslic3r/PrintConfig.hpp"
#include <iostream>
using namespace Slic3r;

int main() {
    auto keys = FullPrintConfig::defaults().keys();
    std::cout << "keys " << keys.size() << " " << keys.front() << '\n';
    std::vector<int> idx(2);
    ConfigOptionInt x(1), y(2);
    std::cout << "scalar " << x.apply_override(&y, idx) << " " << x.value << '\n';
    DynamicPrintConfig a, b;
    b.set_key_value("nozzle_diameter", new ConfigOptionFloats{0.4, 0.6});
    a.apply_only(b, {"nozzle_diameter#1"}, false);
    std::cout << "indexed " << a.get_abs_value_at("nozzle_diameter", 1) << " " << a.equal(b).size() << '\n';
    a.option("layer_height", true);
    a.option("filament_self_index", true)->deserialize("1,1,2");
    a.option("filament_flow_ratio", true)->deserialize("1,2");
    normalize_filament_values_to_variants(a);
    std::cout << "variants " << a.option("filament_flow_ratio")->serialize() << " " << a.get_abs_value("layer_height") << '\n';
    a.null_nullables();
    std::cout << "nil " << a.option("filament_flow_ratio")->serialize() << " " << a.remove_nil_options() << '\n';
    b.option("nozzle_diameter")->deserialize("0.8");
    std::cout << "diff " << a.diff(b).size() << '\n';
    FullPrintConfig full;
    ConfigOptionPercent percent(50);
    try { full.option("layer_height")->set(&percent); } catch (const std::exception &) {}
    std::cout << "typed " << full.option("layer_height")->serialize() << '\n';
    int op;
    while (std::cin >> op) {
        ConfigOptionIntsNullable dst, src;
        dst.values.resize(4);
        src.values.resize(4);
        for (auto *v : {&dst.values, &src.values, &idx})
            for (int &i : *v) std::cin >> i;
        ConfigOptionInts plain(dst.values);
        bool flag = false;
        try {
            switch (op) {
            case 0: dst.set(&src); break;
            case 1: dst.set_at(&src, 5, 7); break;
            case 2: dst.append(&src); break;
            case 3: dst.set(std::vector<const ConfigOption*>{&src, &y}); break;
            case 4: dst.set(&src, 1, 2); break;
            case 5: dst.set_with_restore(&src, idx, 2); break;
            case 6: dst.set_only_diff(&src, idx, 2, false); break;
            case 7: dst.set_to_index(&src, idx, 2); break;
            case 8: dst.set_with_nil(&src, &plain, 2); break;
            case 9: dst.resize(7); break;
            case 10: flag = dst == src; break;
            case 11: flag = plain.overriden_by(&src); break;
            case 12: flag = plain.apply_override(&src, idx); dst.set(&plain); break;
            case 13: dst.set(&src, 3, 2); break;
            case 14: src.clear(); dst.set_at(&src, 5, 0); break;
            }
        } catch (const std::exception &) { flag = true; }
        std::cout << op << " " << flag << " " << dst.serialize() << '\n';
    }
}
