// Purge volumes of random colours and settings: main <resources> <seed> <count>. Each line holds a request and the answer.
#include "libslic3r/FlushVolCalc.hpp"
#include "libslic3r/PrintConfig.hpp"
#include "libslic3r/Utils.hpp"
#include <boost/log/trivial.hpp>
#include <boost/format.hpp>
#include <iostream>
#include <random>
using namespace Slic3r;
// run.sh takes these functions out of the program's source.
#include "min_flush_volumes.inc"
#include "rgb2hsv.inc"

int main(int, char **argv)
{
    set_resources_dir(argv[1]);
    std::mt19937 rng(std::stoi(argv[2]));
    auto below = [&](int n) { return int(rng() % n); };
    const unsigned char known[][3] = {{0, 0, 0}, {255, 255, 255}, {193, 46, 31}, {0, 174, 66}, {84, 84, 84}, {209, 211, 213}, {244, 238, 42}, {94, 67, 183}, {0, 86, 184}};
    for (int n = std::stoi(argv[3]); n > 0; --n) {
        if (below(8) == 0) {
            DynamicPrintConfig config;
            std::string text;
            auto set = [&](const char *key, const std::string &value) { config.set_deserialize_strict(key, value); text += std::string(";") + key + "=" + value; };
            auto list = [&](auto value) { std::string s = value(); for (int i = below(3); i > 0; --i) s += "," + value(); return s; };
            const int nozzle = 0;
            set("filament_diameter", list([] { return std::string("1.75"); }));
            if (below(4)) set("nozzle_volume", std::to_string(below(300)) + ".7");
            if (below(4)) set("enable_long_retraction_when_cut", std::to_string(below(3)));
            if (below(4)) set("long_retractions_when_cut", std::to_string(below(2)));
            if (below(4)) set("retraction_distances_when_cut", std::to_string(below(20)) + ".6");
            if (below(4)) set("filament_retraction_distances_when_cut", list([&] { return below(4) ? std::to_string(below(20)) + ".9" : std::string("nil"); }));
            if (below(4)) set("filament_long_retractions_when_cut", list([&] { return below(4) ? std::to_string(below(2)) : std::string("nil"); }));
            std::cout << "min " << text.substr(1);
            for (int v : get_min_flush_volumes(config, nozzle)) std::cout << ' ' << v;
        } else {
            unsigned char c[8];
            for (int k = 0; k < 2; ++k) {
                c[4 * k + 3] = below(6) ? 255 : below(3);
                const auto &base = known[below(9)];
                for (int i = 0; i < 3; ++i) c[4 * k + i] = below(3) ? std::clamp(base[i] + below(9) - 4, 0, 255) : below(256);
            }
            const int dataset = below(4), min = below(200);
            std::cout << "volume " << dataset << ' ' << min;
            for (unsigned char v : c) std::cout << ' ' << int(v);
            std::cout << ' ' << FlushVolCalculator(min, g_max_flush_volume, dataset).calc_flush_vol(c[3], c[0], c[1], c[2], c[7], c[4], c[5], c[6]);
        }
        std::cout << '\n';
    }
}
