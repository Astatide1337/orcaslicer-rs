#include "AppConfig.hpp"
#include "PresetBundle.hpp"
#include "Thread.hpp"
#include "Utils.hpp"
#include <fstream>
#include <iostream>
#include <nlohmann/json.hpp>
#include <tbb/global_control.h>
using namespace Slic3r;
using Json = nlohmann::json;
static std::string exact(const ConfigOption *o) {
  std::string s = o->serialize();
  auto add = [&](double d) {
    uint64_t bits;
    memcpy(&bits, &d, sizeof bits);
    char buf[18];
    snprintf(buf, sizeof buf, "#%016llx", (unsigned long long)bits);
    s += buf;
  };
  if (auto v = dynamic_cast<const ConfigOptionFloat *>(o))
    add(v->value);
  if (auto v = dynamic_cast<const ConfigOptionVector<double> *>(o))
    for (double d : v->values)
      add(d);
  if (auto v = dynamic_cast<const ConfigOptionVector<FloatOrPercent> *>(o))
    for (auto d : v->values)
      add(d.value);
  if (auto v = dynamic_cast<const ConfigOptionPoint *>(o)) {
    add(v->value.x());
    add(v->value.y());
  }
  if (auto v = dynamic_cast<const ConfigOptionPoint3 *>(o)) {
    add(v->value.x());
    add(v->value.y());
    add(v->value.z());
  }
  if (auto v = dynamic_cast<const ConfigOptionPoints *>(o))
    for (auto &p : v->values) {
      add(p.x());
      add(p.y());
    }
  if (auto v = dynamic_cast<const ConfigOptionPointsGroups *>(o))
    for (auto &g : v->values)
      for (auto &p : g) {
        add(p.x());
        add(p.y());
      }
  return s;
}
int main(int argc, char **argv) {
  tbb::global_control limit(tbb::global_control::max_allowed_parallelism, 3);
  set_data_dir(argv[1]);
  std::ofstream out(argv[2]);
  PresetBundle bundle;
  auto dump = [&](std::string kind, const Preset &p) {
    Json c = Json::object();
    for (auto &k : p.config.keys())
      c[k] = exact(p.config.option(k));
    out << Json::array({kind, p.name, p.alias, p.renamed_from, p.filament_id,
                        p.setting_id, c})
               .dump()
        << '\n';
  };
  if (argc == 3) {
    save_main_thread_id();
    AppConfig app;
    if (app.load_if_exists().empty())
      app.save();
    else
      return 3;
    dump("machine", bundle.printers.default_preset());
    dump("filament", bundle.filaments.default_preset());
    dump("process", bundle.prints.default_preset());
    return 0;
  }
  if (argc == 4 && std::string(argv[3]) == "physical") {
    save_main_thread_id();
    auto &printers = bundle.physical_printers;
    PresetsConfigSubstitutions substitutions;
    printers.load_printers(argv[1], "physical_printer", substitutions,
                           ForwardCompatibilitySubstitutionRule::Enable);
    std::string line;
    while (std::getline(std::cin, line)) {
      auto req = Json::parse(line);
      std::string op = req.at(0), name = req.at(1);
      if (op == "save") {
        PhysicalPrinter printer(name, printers.default_config());
        printer.preset_names = req.at(2).get<std::set<std::string>>();
        printer.config.opt_string("print_host") = req.at(3).get<std::string>();
        printers.save_printer(printer, req.size() > 4 ? req.at(4).get<std::string>() : "");
      } else if (op == "select") {
        printers.select_printer(name);
      } else if (op == "delete") {
        printers.select_printer(name);
        if (!printers.delete_selected_printer())
          return 6;
      } else if (op == "unlink") {
        printers.delete_preset_from_printers(name);
      } else {
        return 7;
      }
      Json state = Json::object();
      for (auto &p : printers) {
        std::ifstream file(p.file);
        if (!file)
          return 8;
        std::string bytes((std::istreambuf_iterator<char>(file)), {});
        Json config = Json::object();
        for (auto &k : p.config.keys())
          config[k] = exact(p.config.option(k));
        state[p.name] = Json::array({p.preset_names, config, bytes});
      }
      out << Json::array({printers.get_selected_full_printer_name(), state}).dump() << '\n';
    }
    return 0;
  }
  if (argc == 4) {
    std::string path = argv[3];
    if (path == "installed") {
      // The window completes files that it loads, the command line leaves them alone.
      bundle.load_user_presets("default", ForwardCompatibilitySubstitutionRule::Enable,
                               std::getenv("COMPLETE_FILES") == nullptr);
      for (auto &p : bundle.filaments.get_presets()) {
        if (!p.is_default) {
          Json values = Json::object();
          for (auto &k : p.config.keys())
            values[k] = exact(p.config.option(k));
          out << Json::array({p.name, values}).dump() << '\n';
        }
      }
      return 0;
    }
    if (path.find(".gcode") != std::string::npos) {
      ConfigSubstitutions substitutions;
      auto cfg = bundle.config_from_gcode(
          path, ForwardCompatibilitySubstitutionRule::Enable, substitutions);
      Json values = Json::object();
      for (auto &k : cfg.keys())
        values[k] = exact(cfg.option(k));
      out << values.dump();
      return 0;
    }
    const bool dialogs = path.size() >= 12 && path.substr(path.size() - 12) == "/dialogs.zip";
    if (dialogs || path.find("interchange.") != std::string::npos) {
      save_main_thread_id();
      AppConfig app;
      bundle.setup_directories();
      std::vector<std::string> files{path};
      const char *given = std::getenv("IMPORT_ANSWERS");
      std::string answers = given ? given : "3";
      std::string asked;
      size_t next = 0;
      // Presets of an earlier import, so that some exist.
      if (given)
        bundle.load_user_presets("default", ForwardCompatibilitySubstitutionRule::Enable, true);
      bundle.import_presets(
          files,
          [&](const std::string &name) {
            asked += name + "\n";
            return answers[next++ % answers.size()] - '0';
          },
          ForwardCompatibilitySubstitutionRule::Enable, app);
      if (given) {
        out << asked << files.size() << '\n';
        return 0;
      }
      if (dialogs) {
        Json rows = Json::object();
        auto record = [&](auto &collection, const std::string &kind, const std::string &key) {
          for (auto &preset : collection.get_presets()) {
            if (preset.is_default) continue;
            rows[kind] = Json::array({preset.name, preset.config.opt_serialize(key)});
            auto copy = preset;
            copy.file = std::string(argv[1]) + "/" + kind + ".json";
            if (!copy.save(nullptr)) throw std::runtime_error("cannot save preset");
          }
        };
        record(bundle.printers, "machine", "nozzle_diameter");
        record(bundle.filaments, "filament", "filament_vendor");
        record(bundle.prints, "process", "wall_loops");
        out << rows.dump();
        return 0;
      }
      for (auto &p : bundle.filaments.get_presets()) {
        if (!p.is_default) {
          out << Json::array({p.config.opt_serialize("filament_cost"),
                              p.config.opt_serialize("filament_type")})
                     .dump();
          auto copy = p;
          copy.name = "Returned";
          copy.file = std::string(argv[1]) + "/returned.json";
          if (!copy.save(nullptr))
            return 4;
          return 0;
        }
      }
      return 5;
    }
    ConfigSubstitutionContext ctx{ForwardCompatibilitySubstitutionRule::Enable};
    DynamicPrintConfig delta;
    std::map<std::string, std::string> header;
    std::string reason;
    delta.load_from_json(argv[3], ctx, true, header, reason);
    out << (reason.empty() ? "ok" : "error");
    return 0;
  }
  save_main_thread_id();
  std::vector<PresetBundle::VendorSource> sources;
  for (int i = 4; i < argc; i++)
    sources.push_back({argv[i], argv[3]});
  auto result = bundle.load_vendors(
      sources, ForwardCompatibilitySubstitutionRule::Enable, std::getenv("OPC") != nullptr);
  std::cerr << result.second;
  for (const auto &[id, v] : bundle.vendors) {
    Json models = Json::object();
    for (auto &m : v.models) {
      std::vector<std::string> variants;
      for (auto &n : m.variants)
        variants.push_back(n.name);
      models[m.id] = Json::array(
          {m.name, m.model_id, m.technology == ptSLA, m.family, variants,
           m.default_materials, m.not_support_bed_types, m.bed_model,
           m.bed_texture, m.image_bed_type, m.bottom_texture_end_name,
           m.use_double_extruder_default_texture, m.bottom_texture_rect,
           m.bottom_texture_rect_longer, m.middle_texture_rect,
           m.hotend_model});
    }
    out << Json::array({id, v.name, v.config_version.to_string(),
                        v.config_update_url, models})
               .dump()
        << '\n';
  }
  for (auto &p : bundle.printers.get_presets())
    if (p.is_system)
      dump("machine", p);
  for (auto &p : bundle.filaments.get_presets())
    if (p.is_system)
      dump("filament", p);
  for (auto &p : bundle.prints.get_presets())
    if (p.is_system)
      dump("process", p);
  std::string line;
  while (std::getline(std::cin, line)) {
    auto req = Json::parse(line);
    std::string printer = req[0], filament = req[1], process = req[2];
    bundle.printers.select_preset_by_name(printer, true);
    bundle.filaments.select_preset_by_name(filament, true);
    bundle.prints.select_preset_by_name(process, true);
    bundle.filament_presets = {filament};
    if (req.size() > 5)
      for (auto &item : req[5])
        bundle.filament_presets.push_back(item.get<std::string>());
    auto &edit = bundle.prints.get_edited_preset();
    edit.config.opt_int("wall_loops") = req[3].get<int>();
    auto p = bundle.printers.get_edited_preset_with_vendor_profile();
    auto f = bundle.filaments.get_edited_preset_with_vendor_profile();
    auto s = bundle.prints.get_edited_preset_with_vendor_profile();
    auto cond = bundle.filaments.get_edited_preset();
    cond.config.option<ConfigOptionStrings>("compatible_printers")
        ->values.clear();
    cond.config.option<ConfigOptionStrings>("compatible_prints")
        ->values.clear();
    cond.config.opt_string("compatible_printers_condition") =
        "num_extruders > 1 or nozzle_diameter[0] == 0.4";
    cond.config.opt_string("compatible_prints_condition") = "wall_loops > 5";
    PresetWithVendorProfile candidate(cond, nullptr);
    out << Json::array({is_compatible_with_printer(candidate, p),
                        is_compatible_with_print(candidate, s, p)})
               .dump()
        << '\n';
    out << Json::array({bundle.prints.current_dirty_options(),
                        is_compatible_with_printer(s, p),
                        is_compatible_with_printer(f, p),
                        is_compatible_with_print(f, s, p)})
               .dump()
        << '\n';
    for (bool secure : {false, true}) {
      auto cfg = secure ? bundle.full_config_secure() : bundle.full_config();
      Json c = Json::object();
      for (auto &k : cfg.keys())
        c[k] = exact(cfg.option(k));
      out << c.dump() << '\n';
    }
    if (req.size() > 4 && req[4].is_string()) {
      std::string name = req[4], dir = argv[1];
      AppConfig app;
      app.set("app", "slicer_uuid", "00112233-4455-4677-8899-000011112222");
      bundle.export_selections(app);
      app.save();
      std::ifstream settings(dir + "/OrcaSlicer.conf");
      if (!settings)
        return 9;
      out << Json(std::string((std::istreambuf_iterator<char>(settings)), {})).dump() << '\n';
      auto user = edit;
      user.is_system = false;
      user.vendor = nullptr;
      user.name = name;
      user.file = dir + "/cpp/" + name + ".json";
      user.config.opt_string("inherits") = process;
      user.config.opt_string("print_settings_id") = name;
      if (!user.save(&bundle.prints.get_selected_preset().config))
        return 1;
      ConfigSubstitutionContext ctx{
          ForwardCompatibilitySubstitutionRule::Enable};
      DynamicPrintConfig delta;
      std::map<std::string, std::string> header;
      std::string reason;
      delta.load_from_json(dir + "/rust/" + name + ".json", ctx, true, header,
                           reason);
      if (!reason.empty())
        return 2;
      auto merged = bundle.prints.get_selected_preset().config;
      merged.apply(delta);
      out << Json::array({header["name"], merged.opt_string("inherits"),
                          merged.opt_int("wall_loops")})
                 .dump()
          << '\n';
      Preset project(Preset::TYPE_PRINT, name);
      project.is_project_embedded = true;
      project.config = delta;
      Preset material(Preset::TYPE_FILAMENT, name);
      material.is_project_embedded = true;
      material.config.set_key_value("inherits", new ConfigOptionString(filament));
      material.config.set_key_value("filament_settings_id", new ConfigOptionStrings({name}));
      Preset machine(Preset::TYPE_PRINTER, name);
      machine.is_project_embedded = true;
      machine.config.set_key_value("inherits", new ConfigOptionString(printer));
      machine.config.set_key_value("printer_settings_id", new ConfigOptionString(name));
      bundle.load_project_embedded_presets({&project, &material, &machine},
                                           ForwardCompatibilitySubstitutionRule::Enable);
      auto config_dump = [&](const Preset *item) {
        Json values = Json::object();
        for (auto &k : item->config.keys())
          values[k] = exact(item->config.option(k));
        out << Json::array({item->name, item->filament_id, values}).dump() << '\n';
      };
      config_dump(bundle.prints.find_preset(name, false));
      config_dump(bundle.filaments.find_preset(name, false));
      config_dump(bundle.printers.find_preset(name, false));
      for (auto item : bundle.get_current_project_embedded_presets()) {
        config_dump(item);
        delete item;
      }
      bundle.reset_project_embedded_presets();
      bundle.prints.update_user_presets_directory(dir, "saved-cpp");
      bundle.prints.save_current_preset(name, false, false);
      out << Json::array({bundle.prints.get_selected_preset_name(),
                          bundle.prints.current_dirty_options()}).dump() << '\n';
    }
  }
}
