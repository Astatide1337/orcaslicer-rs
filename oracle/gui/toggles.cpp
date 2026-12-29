// Headless adapter for the unchanged ConfigManipulation.cpp body. The
// reference reads a single variant and reports both row and control state.
#include <cmath>
#include <iostream>
#include <map>
#include <set>
#include <string>
#include <vector>
#include "types.inc"
using wxString = std::string;
#define _L(x) x
#define L(x) x
bool is_BBL_Printer, wrapping;
struct DevPrinterConfigUtil {
    static bool support_wrapping_detection(const std::string&) { return wrapping; }
};
template<class T> struct Option {
    T value;
    Option(T v = {}) : value(v) {}
    double get_abs_value(double scale) const { return value * scale / 100.; }
};
template<class T> using ConfigOptionEnum = Option<T>;
using ConfigOptionBool = Option<bool>;
using ConfigOptionInt = Option<int>;
using ConfigOptionFloat = Option<double>;
using ConfigOptionPercent = Option<double>;
struct ConfigOptionFloatOrPercent : Option<double> {
    ConfigOptionFloatOrPercent(double v=0, bool=false) : Option(v) {}
};
struct ConfigOptionFloats : Option<double> { std::vector<double> values; };
struct DynamicPrintConfig {
    std::map<std::string, double> data, changes;
    template<class T> const T* option(const std::string& k) const {
        static T v;
        v.value = static_cast<decltype(v.value)>(data.at(k));
        if constexpr (std::is_same_v<T, ConfigOptionFloats>) v.values = {v.value};
        return &v;
    }
    template<class T> void set_key_value(std::string k, T* v) {
        data[k] = changes[k] = static_cast<double>(v->value);
        delete v;
    }
    bool has(std::string k) const { return data.count(k); }
    bool opt_bool(std::string k) const { return data.at(k); }
    int opt_int(std::string k) const { return data.at(k); }
    double opt_float(std::string k) const { return data.at(k); }
    bool opt_bool_nullable(std::string k, int) const { return opt_bool(k); }
    double opt_float_nullable(std::string k, int) const { return opt_float(k); }
    std::string opt_string(std::string k) const { return data.at(k) ? "x" : ""; }
    template<class T> T opt_enum(std::string k) const { return static_cast<T>(opt_int(k)); }
};
void apply(DynamicPrintConfig* dst, DynamicPrintConfig* src) { *dst = *src; }
struct PresetBundle {
    struct Printer {
        DynamicPrintConfig config;
        Printer& get_edited_preset() { return *this; }
        std::string get_printer_type(PresetBundle*) { return {}; }
    } printers;
};
struct App { PresetBundle* preset_bundle; };
App& wxGetApp() { static PresetBundle b; static App a{&b}; return a; }
struct ConfigManipulation {
    std::map<std::string, bool> states;
    void toggle_field(std::string k, bool v, int = -1, wxString = {}) { states["F"+k] = v; }
    void toggle_line(std::string k, bool v, int = -1, wxString = {}) { states["L"+k] = v; }
    void set_option_label(std::string, std::string) {}
    void toggle_print_fff_options(DynamicPrintConfig*, int, bool);
};
#include "body.inc"
int main() {
    std::vector<std::string> keys;
    std::string key;
    while (std::cin >> key && key != "-") keys.push_back(key);
    bool global;
    while (std::cin >> global >> is_BBL_Printer >> wrapping) {
        DynamicPrintConfig cfg;
        for (auto& k : keys) std::cin >> cfg.data[k];
        wxGetApp().preset_bundle->printers.config = cfg;
        ConfigManipulation m;
        m.toggle_print_fff_options(&cfg, 0, global);
        for (auto& [k,v] : m.states) std::cout << k << '=' << v << ' ';
        for (auto& [k,v] : cfg.changes) std::cout << 'V' << k << '=' << v << ' ';
        std::cout << '\n';
    }
}
