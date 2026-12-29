#!/usr/bin/env python3
"""Sizes purge bars with the text of BeltPurgeTower.cpp itself, inside small stand-ins for the config and the plate.

belt_tower.py REFERENCE SEED COUNT > cases.jsonl
"""
import json, math, pathlib, random, subprocess, sys, tempfile

STUBS = r"""
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdio>
#include <iostream>
#include <limits>
#include <map>
#include <set>
#include <sstream>
#include <string>
#include <vector>
constexpr double EPSILON = 1e-4;
enum class BeltRotationAxis { None, X, Y, Z };
struct Vec2d { double v[2]; double x() const { return v[0]; } double y() const { return v[1]; } };
struct Vec3d { double v[3]; Vec3d(double a = 0, double b = 0, double c = 0) : v{a, b, c} {} static Vec3d Zero() { return {}; }
  double x() const { return v[0]; } double y() const { return v[1]; } double operator[](int i) const { return v[i]; } };
struct BoundingBoxf { bool defined = false; Vec2d max{}; };
struct ConfigOptionBool { bool value; };
struct ConfigOptionFloat { double value; };
struct ConfigOptionFloats { std::vector<double> values; double get_at(size_t i) const { return i < values.size() ? values[i] : values.front(); } };
struct ConfigOptionPoints { std::vector<Vec2d> values; };
template<class T> struct ConfigOptionEnum { T value; };
BoundingBoxf get_extents(const std::vector<Vec2d> &p) { BoundingBoxf b; b.defined = true; b.max = p[0];
  for (auto &q : p) for (int i : {0, 1}) b.max.v[i] = std::max(b.max.v[i], q.v[i]); return b; }
namespace Geometry { template<typename T> constexpr T deg2rad(T angle) { return T(M_PI) * angle / T(180.0); } }
std::vector<double> get_flush_volumes_matrix(const std::vector<double> &all, int id, size_t n) {
  size_t part = all.size() / n; return {all.begin() + id * part, all.begin() + (id + 1) * part}; }
struct DynamicPrintConfig {
  std::map<std::string, std::vector<double>> v; mutable std::map<std::string, std::shared_ptr<void>> made;
  bool has(const char *k) const { return v.count(k); }
  bool opt_bool(const char *k) const { return v.at(k)[0] != 0; }
  double opt_float(const char *k) const { return v.at(k)[0]; }
  template<class T> const T *option(const char *k) const {
    if (!has(k)) return nullptr;
    auto t = std::make_shared<T>(); const auto &x = v.at(k);
    if constexpr (std::is_same_v<T, ConfigOptionFloats>) t->values = x;
    else if constexpr (std::is_same_v<T, ConfigOptionPoints>) { for (size_t i = 0; i + 1 < x.size(); i += 2) t->values.push_back({{x[i], x[i + 1]}}); }
    else t->value = static_cast<decltype(t->value)>(x[0]);
    made[k] = t; return t.get(); } };
struct Bundle { size_t n; size_t get_printer_extruder_count() { return n; } };
struct App { Bundle *preset_bundle; } app; App &wxGetApp() { return app; }
struct PartPlate { Vec3d o; Vec3d get_origin() { return o; } };
struct BeltPurgeSignature { bool valid = false; int filament_count = 0; std::array<long, 14> key{}; };
int main() {
  for (std::string line; std::getline(std::cin, line);) {
    std::istringstream in(line); size_t heads, options; in >> heads >> options;
    Bundle bundle{heads}; app.preset_bundle = &bundle; DynamicPrintConfig full_cfg;
    while (options--) { std::string k; size_t n; in >> k >> n; auto &x = full_cfg.v[k]; x.resize(n); for (auto &d : x) in >> d; }
    std::set<int> filaments; size_t n; in >> n; while (n--) { int f; in >> f; filaments.insert(f); }
    double x_min, x_max, y_min, y_max, z_max, ox, oy; in >> x_min >> y_min >> x_max >> y_max >> z_max >> ox >> oy;
    PartPlate the_plate{Vec3d(ox, oy, 0)}, *plate = &the_plate;
    const DynamicPrintConfig &printer_config = full_cfg, &print_config = full_cfg, &project_config = full_cfg;
@HEAD@
    struct Plan { bool wanted = false; BeltPurgeSignature sig; int n_islands = 1; double w_sub = 0., length = 0., height = 0.; Vec3d center; } plan;
@BODY@
    printf("%d", plan.sig.filament_count); for (long k : plan.sig.key) printf(" %ld", k);
    printf(" %d %.17g %.17g %.17g %.17g %.17g\n", plan.n_islands, plan.w_sub, plan.length, plan.height, plan.center.x(), plan.center.y());
  }
}
"""


def case(r):
    heads, total = r.choice([1, 1, 1, 2]), r.randint(2, 7)
    c = {
        "belt_slice_rotation": [r.randint(0, 3)],
        "belt_slice_rotation_angle": [r.choice([45, -45, 0, 35, 90, 2, 120, round(r.uniform(-90, 90), 3)])],
        "belt_purge_tower_width": [r.choice([35, 10, 3, round(r.uniform(1, 90), 2)])],
        "layer_height": [r.choice([0.2, 0.08, 0.28, 0.4])],
        "prime_volume": [r.choice([45, 15, round(r.uniform(0, 200), 1)])],
        "purge_in_prime_tower": [r.randint(0, 1)],
        "single_extruder_multi_material": [int(r.random() < 0.7)],
        "printable_height": [r.choice([250, 5, 60, 400])],
        "nozzle_diameter": [0.4] * heads,
        "flush_volumes_matrix": [0 if i == j else r.choice([0, r.randint(20, 900)]) for _ in range(heads) for i in range(total) for j in range(total)],
        "flush_multiplier": [round(r.uniform(0.3, 2), 2) for _ in range(heads)],
    }
    x, y = r.choice([200, 250, 330]), r.choice([200, 1000, 2000])
    c["printable_area"] = r.choice([[0, 0, x, 0, x, y, 0, y], [0, 0, x, 0, x, y, 0, y], [-5, -3, x, 0, x - 7, y]])
    origin = [r.choice([0, x * 1.2]), r.choice([0, -y * 1.2])]
    low = [origin[0] + r.uniform(0, x), origin[1] + r.uniform(0, y)]
    high = [low[0] + r.uniform(0.1, 150), low[1] + r.uniform(0.1, 400)]
    filaments = sorted(r.sample(range(1, total + 2), r.randint(2, total)))
    return heads, c, filaments, low, high, r.uniform(0.2, 200), origin


def main():
    reference, seed, count = pathlib.Path(sys.argv[1]), int(sys.argv[2]), int(sys.argv[3])
    source = (reference / "src/slic3r/GUI/BeltPurgeTower.cpp").read_text()

    def between(a, b):
        start = source.index(a)
        return source[start : source.index(b, start)]

    head = between("    const double gap     = 1.0;", "    // What each plate needs, decided")
    body = between("        // --- Sizing ---", "\n    }\n\n    // --- Decide ---")
    code = STUBS.replace("#include <map>", "#include <map>\n#include <memory>").replace("@HEAD@", head).replace("@BODY@", body)
    r = random.Random(seed)
    cases = [case(r) for _ in range(count)]
    lines = []
    for heads, c, filaments, low, high, top, origin in cases:
        words = [heads, len(c)]
        for k, v in c.items():
            words += [k, len(v), *v]
        lines.append(" ".join(map(str, [*words, len(filaments), *filaments, *low, *high, top, *origin])))
    with tempfile.TemporaryDirectory() as tmp:
        (tmp := pathlib.Path(tmp)).joinpath("a.cpp").write_text(code)
        subprocess.run(["g++", "-std=c++17", "-O1", "-o", tmp / "a", tmp / "a.cpp"], check=True)
        out = subprocess.run([tmp / "a"], input="\n".join(lines) + "\n", text=True, capture_output=True, check=True).stdout
    for (_, c, filaments, low, high, top, origin), line in zip(cases, out.splitlines(), strict=True):
        v = line.split()
        print(json.dumps({
            "config": c, "filaments": filaments, "min": low, "max": high, "top": top, "origin": origin,
            "key": [int(k) for k in v[:15]], "bars": int(v[15]), "size": [float(x) for x in v[16:19]], "center": [float(x) for x in v[19:]],
        }, separators=(",", ":")))


main()
