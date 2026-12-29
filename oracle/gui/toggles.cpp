// Headless adapter for the unchanged ConfigManipulation.cpp body. The
// reference reads a single variant and reports both row and control state.
#include <algorithm>
#include <cmath>
#include <iomanip>
#include <iostream>
#include <map>
#include <set>
#include <string>
#include <type_traits>
#include <vector>

#include "types.inc"
using wxString = std::string;
#define _L(x) x
#define L(x) std::string(x)
#define _(x) x
constexpr int wxYES = 1, wxNO = 2, wxOK = 4, wxICON_WARNING = 8, wxID_YES = 1,
              comExpert = 2, ptSLA = 1;
constexpr double EPSILON = 0.0001, IRONING_SPACING_MIN = 0.05;
bool is_approx(double a, double b) { return std::abs(a - b) < EPSILON; }
bool expert, yes, dual;
struct MessageDialog {
  MessageDialog(void *, std::string, std::string, int) {}
  int ShowModal() { return yes ? wxID_YES : wxNO; }
  void show_dsa_button() {}
  bool get_checkbox_state() { return false; }
};
struct AnyOption {
  virtual ~AnyOption() = default;
  virtual AnyOption *clone() const { return nullptr; }
};
bool is_BBL_Printer, wrapping;
struct DevPrinterConfigUtil {
  static bool support_wrapping_detection(const std::string &) {
    return wrapping;
  }
};
template <class T> struct Option : AnyOption {
  int getInt() const { return static_cast<int>(value); }
  T value;
  Option(T v = {}) : value(v) {}
  double get_abs_value(double scale) const { return value * scale / 100.; }
};
template <class T> using ConfigOptionEnum = Option<T>;
using ConfigOptionBool = Option<bool>;
using ConfigOptionInt = Option<int>;
using ConfigOptionFloat = Option<double>;
using ConfigOptionPercent = Option<double>;
struct ConfigOptionFloatOrPercent : Option<double> {
  ConfigOptionFloatOrPercent(double v = 0, bool = false) : Option(v) {}
};
template <class T> struct List : Option<T> {
  std::vector<T> values;
  List(std::vector<T> v = {}) : values(v) {
    if (!v.empty())
      this->value = v[0];
  }
  size_t size() const { return values.size(); }
  T get_at(int i) const { return values.at(i); }
  List *clone() const override { return new List(*this); }
  static T nil_value() { return std::numeric_limits<T>::max(); }
};
using ConfigOptionFloats = List<double>;
using ConfigOptionInts = List<int>;
using ConfigOptionIntsNullable = List<int>;
using ConfigOptionBools = List<char>;
using ConfigOptionPercents = List<double>;
using ConfigOptionEnumsGeneric = List<int>;
struct DynamicPrintConfig {
  std::map<std::string, double> data, changes;
  double read(std::string k) const {
    if (!data.count(k))
      throw std::runtime_error("Missing " + k);
    return data.at(k);
  }
  template <class T> const T *option(const std::string &k) const {
    static T v;
    v.value = static_cast<decltype(v.value)>(read(k));
    if constexpr (std::is_same_v<T, ConfigOptionFloats> ||
                  std::is_same_v<T, ConfigOptionInts> ||
                  std::is_same_v<T, ConfigOptionBools>)
      v.values.assign(k == "nozzle_diameter" && dual ? 2 : 1, v.value);
    return &v;
  }
  const AnyOption *option(std::string k) const {
    if (k == "wipe")
      return option<ConfigOptionBools>(k);
    if (k == "initial_layer_fan_speed")
      return option<ConfigOptionInts>(k);
    return option<ConfigOptionPercents>(k);
  }
  ConfigOptionInt *option(std::string k, bool) {
    static ConfigOptionInt x;
    x.value = opt_int(k);
    return &x;
  }
  double get_abs_value(std::string k) const { return read(k); }
  ZHopType opt_enum(std::string k, int) const {
    return static_cast<ZHopType>(opt_int(k));
  }
  template <class T> void set_key_value(std::string k, T *v) {
    if constexpr (std::is_same_v<T, ConfigOptionBools> ||
                  std::is_same_v<T, ConfigOptionPercents>)
      v->value = v->values.at(0);
    data[k] = changes[k] = static_cast<double>(v->value);
    delete v;
  }
  bool has(std::string k) const { return data.count(k); }
  bool opt_bool(std::string k, int = 0) const { return read(k); }
  int opt_int(std::string k, int = 0) const { return read(k); }
  double opt_float(std::string k, int = 0) const { return read(k); }
  bool opt_bool_nullable(std::string k, int) const { return opt_bool(k); }
  double opt_float_nullable(std::string k, int) const { return opt_float(k); }
  std::string opt_string(std::string k, int = 0) const {
    return read(k) ? "x" : "";
  }
  template <class T> T opt_enum(std::string k) const {
    return static_cast<T>(opt_int(k));
  }
};
void apply(DynamicPrintConfig *dst, DynamicPrintConfig *src) { *dst = *src; }
using DynamicConfig = DynamicPrintConfig;
struct PresetBundle {
  DynamicConfig project_config;
  std::vector<int> filament_presets = {1, 2};
  bool is_bbl_vendor() { return is_BBL_Printer; }
  bool is_mixed_filament(int i) { return i == 1; }
  size_t get_printer_extruder_count() { return dual ? 2 : 1; }
  struct Printer {
    DynamicPrintConfig config;
    Printer &get_edited_preset() { return *this; }
    std::string get_printer_type(PresetBundle *) { return {}; }
  } printers;
};
struct Settings {
  std::string get(std::string) { return "0"; }
  void set(std::string, std::string) {}
} settings;
struct Object {
  struct Profile {
    std::vector<double> get() const { return {}; }
  } layer_height_profile;
};
struct Model {
  std::vector<Object *> objects;
};
struct Plater {
  DynamicConfig *config() { return nullptr; }
} plater;
struct App {
  PresetBundle *preset_bundle;
  Settings *app_config = &settings;
  Plater *plater() { return &::plater; }
  Model model() { return {}; }
};
App &wxGetApp() {
  static PresetBundle b;
  static App a{&b};
  return a;
}
namespace GUI {
using ::wxGetApp;
}
struct ConfigManipulation {
  bool is_msg_dlg_already_exist = false,
       m_support_material_overhangs_queried = false;
  void *m_msg_dlg_parent = nullptr;
  void update_print_fff_config(DynamicPrintConfig *, bool, bool);
  int show_spiral_mode_settings_dialog(bool);
  std::map<std::string, bool> states;
  void toggle_field(std::string k, bool v, int = -1, wxString = {}) {
    states["F" + k] = v;
  }
  void toggle_line(std::string k, bool v, int = -1, wxString = {}) {
    states["L" + k] = v;
  }
  void set_option_label(std::string, std::string) {}
  void toggle_print_fff_options(DynamicPrintConfig *, int, bool);
};
struct Page {
  std::string name;
  std::string title() { return name; }
};
struct Field {
  virtual ~Field() = default;
};
struct wxArrayString {
  void Add(std::string) {}
};
namespace boost {
struct any {
  any(int) {}
};
} // namespace boost
struct Choice : Field {
  void set_values(wxArrayString) {}
  void set_value(boost::any, bool) {}
  void set_applicable(bool) {}
};
int imex_cfg_int(DynamicConfig &c, std::string k) { return c.opt_int(k); }
template <class T> T imex_cfg_enum(DynamicConfig &c, std::string k) {
  return c.opt_enum<T>(k);
}
struct Tab : ConfigManipulation {
  PresetBundle *m_preset_bundle = wxGetApp().preset_bundle;
  DynamicConfig *m_config = nullptr;
  Page page;
  Page *m_active_page = &page;
  Choice choice, *m_imex_modes_ctrl = &choice;
  Choice *get_field(std::string) { return &choice; }
  Tab *m_presets = this;
  Tab &get_edited_preset() { return *this; }
  int printer_technology() { return 0; }
  size_t m_extruders_count = dual ? 2 : 1;
  int m_mode = expert ? comExpert : 0;
  int selected_variant_index() { return 0; }
  int extruder_variant_index(int) { return 0; }
  int get_current_active_extruder() { return 0; }
  void load_config(DynamicConfig &c) { *m_config = c; }
  void reload_config() {}
  void update_dirty() {}
  void update_filament_overrides_page(DynamicConfig *) {}
  void update_input_shaper_menu(GCodeFlavor) {}
  void *parent() { return nullptr; }
  void toggle_option(std::string k, bool v, int = -1, wxString = {}) {
    toggle_field(k, v);
  }
};
struct TabPrinter : Tab {
  void toggle_options();
};
struct TabFilament : Tab {
  void toggle_options();
};
#include "body.inc"
int main() {
  std::vector<std::string> keys;
  std::string key;
  while (std::cin >> key && key != "-")
    keys.push_back(key);
  bool global;
  while (std::cin >> global >> is_BBL_Printer >> wrapping >> expert >> yes >>
         dual) {
    DynamicPrintConfig cfg;
    for (auto &k : keys)
      std::cin >> cfg.data[k];
    wxGetApp().preset_bundle->printers.config = cfg;
    wxGetApp().preset_bundle->project_config = cfg;
    DynamicConfig printer = cfg, filament = cfg, updated = cfg;
    TabPrinter p;
    p.m_config = &printer;
    for (auto title : {"Basic information", "Machine G-code", "Multimaterial",
                       "Extruder", "Motion ability"}) {
      p.page.name = title;
      p.toggle_options();
    }
    TabFilament f;
    f.m_config = &filament;
    for (auto title : {"Cooling", "Filament", "Multimaterial"}) {
      f.page.name = title;
      f.toggle_options();
    }
    ConfigManipulation u;
    u.update_print_fff_config(&updated, global, false);
    ConfigManipulation m;
    m.toggle_print_fff_options(&cfg, 0, global);
    for (auto &[k, v] : m.states)
      std::cout << k << '=' << v << ' ';
    for (auto &[k, v] : cfg.changes)
      std::cout << 'V' << k << '=' << v << ' ';
    for (auto &[k, v] : p.states)
      std::cout << "P" << k << '=' << v << ' ';
    for (auto &[k, v] : f.states)
      std::cout << "T" << k << '=' << v << ' ';
    for (auto &[k, v] : updated.data)
      if (v != wxGetApp().preset_bundle->project_config.read(k))
        std::cout << "U" << k << '=' << v << ' ';
    for (auto &[k, v] : printer.data)
      if (v != wxGetApp().preset_bundle->project_config.read(k))
        std::cout << "X" << k << '=' << v << ' ';
    for (auto &[k, v] : filament.data)
      if (v != wxGetApp().preset_bundle->project_config.read(k))
        std::cout << "Y" << k << '=' << v << ' ';
    std::cout << '\n';
  }
}
