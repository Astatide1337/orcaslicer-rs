// Replays PublishSettings.cpp. One JSON request per line.
#include "PresetBundle.hpp"
#include "PublishSettings.hpp"
#include "Utils.hpp"
#include <iostream>
#include <nlohmann/json.hpp>
using namespace Slic3r;
using Json = nlohmann::json;
static DynamicPrintConfig config(const Json &j) {
  DynamicPrintConfig c;
  for (auto &[k, v] : j.items())
    c.set_deserialize_strict(k, v.get<std::string>());
  return c;
}
static Json dump(const DynamicPrintConfig &c) {
  Json out = Json::object();
  for (auto &k : c.keys())
    out[k] = c.option(k)->serialize();
  return out;
}
static Json index(std::optional<size_t> i) { return i ? Json(*i) : Json(); }
static PublishedMaterialEntry material(const Json &j) {
  PublishedMaterialEntry m;
  m.slot = j["slot"].is_null() ? -1 : j["slot"].get<int>();
  m.keys = j["keys"].get<std::vector<std::string>>();
  m.full = j["full"];
  m.full_keys = j["full_keys"].get<std::vector<std::string>>();
  return m;
}
static Json diff(const Json &before, const Json &after) {
  Json out = Json::object();
  for (auto &[k, v] : after.items())
    if (!before.contains(k) || before[k] != v)
      out[k] = v;
  for (auto &[k, v] : before.items())
    if (!after.contains(k))
      out[k] = nullptr;
  return out;
}
static void set(DynamicPrintConfig &c, const Json &j) {
  for (auto &[k, v] : j.items())
    c.set_deserialize_strict(k, v.get<std::string>());
}
static Json import(const Json &j) {
  PresetBundle b;
  auto add = [](PresetCollection &all, const Json &p) {
    DynamicPrintConfig c(all.default_preset().config);
    set(c, p["config"]);
    Preset &out = all.load_preset("", p["name"], c, false);
    // load_preset drops what the default preset lacks, such as a colour an earlier import wrote.
    set(out.config, p["config"]);
    out.alias = p.value("alias", "");
    out.filament_id = p.value("filament_id", "");
    out.setting_id = p.value("setting_id", "");
    out.is_visible = p.value("visible", true);
  };
  auto select = [](PresetCollection &all, const Json &name, const Json &edits) {
    all.select_preset_by_name(name, true);
    set(all.get_edited_preset().config, edits);
  };
  DynamicPrintConfig source;
  for (PresetCollection *all : {static_cast<PresetCollection *>(&b.printers), &b.prints, &b.filaments})
    source.apply(all->default_preset().config);
  const Json defaults = dump(b.filaments.default_preset().config);
  add(b.printers, j["printer"]);
  add(b.prints, j["process"]);
  for (auto &p : j["filaments"])
    add(b.filaments, p);
  select(b.printers, j["printer"]["name"], j["printer"]["edits"]);
  select(b.prints, j["process"]["name"], j["process"]["edits"]);
  select(b.filaments, j["selected"], j["edits"]);
  for (PresetCollection *all : {static_cast<PresetCollection *>(&b.printers), &b.prints, &b.filaments})
    for (auto it = all->begin(); it != all->end(); ++it)
      if (it->is_default)
        it->is_visible = false;
  b.filament_presets = j["slots"].get<std::vector<std::string>>();
  set(b.project_config, j["project"]);
  b.update_compatible(PresetSelectCompatibleType::Never);

  set(source, j["config"]);
  Preset::normalize(source);
  set(source, j["config"]);
  PublishedConfig pub;
  pub.published = true;
  pub.published_keys = j["keys"].get<std::vector<std::string>>();
  auto layout = [&](const char *key) {
    return PublishedExtruderLayout{j[key][0].get<std::vector<int>>(), j[key][1].get<std::vector<std::string>>()};
  };
  pub.printer_layout = layout("printer_layout");
  pub.print_layout = layout("print_layout");
  for (auto &m : j["materials"]) {
    auto e = material(m);
    e.filament_type = m["type"];
    e.filament_vendor = m["vendor"];
    e.filament_id = m["filament_id"];
    e.setting_id = m["setting_id"];
    e.preset_name = m["name"];
    e.publish_type = m["publish_type"];
    e.publish_type_value = m["required_type"];
    e.publish_color = m["publish_color"];
    e.color = m["color"];
    pub.material_keys.push_back(e);
  }
  std::map<std::string, Json> before;
  for (auto it = b.filaments.begin(); it != b.filaments.end(); ++it)
    before[it->name] = dump(it->config);
  const Json printer = dump(b.printers.get_edited_preset().config), process = dump(b.prints.get_edited_preset().config),
             filament = dump(b.filaments.get_edited_preset().config);
  Json out;
  if (j["full"].get<bool>())
    out["before"] = {printer, process, filament, dump(b.project_config), dump(source)};
  try {
    b.load_config_model("test.3mf", source, Semver(), &pub);
  } catch (const std::exception &) {
    out["error"] = true;
    return out;
  }
  out["skipped"] = pub.skipped_keys;
  out["replacements"] = pub.material_replacements;
  out["relocations"] = Json::array();
  for (auto &[from, to] : pub.mixed_slot_relocations)
    out["relocations"].push_back({from, to});
  out["materials"] = Json::array();
  for (auto &m : pub.material_keys)
    out["materials"].push_back({m.slot, m.mixed_placeholder});
  out["slots"] = b.filament_presets;
  out["project"] = dump(b.project_config);
  out["printer"] = diff(printer, dump(b.printers.get_edited_preset().config));
  out["process"] = diff(process, dump(b.prints.get_edited_preset().config));
  auto &edited = b.filaments.get_edited_preset();
  out["selected"] = edited.name;
  out["edited"] = diff(before.count(edited.name) ? before[edited.name] : defaults, dump(edited.config));
  out["filaments"] = Json::object();
  for (auto it = b.filaments.begin(); it != b.filaments.end(); ++it)
    if (!it->is_default)
      out["filaments"][it->name] = {diff(before.count(it->name) ? before[it->name] : defaults, dump(it->config)),
                                    it->alias, it->filament_id, it->setting_id, it->is_project_embedded};
  return out;
}
int main() {
  set_logging_level(0);
  std::string line;
  while (std::getline(std::cin, line)) {
    Json j = Json::parse(line), out;
    if (j.contains("slots")) {
      std::cout << import(j).dump() << "\n";
      continue;
    }
    DynamicPrintConfig c = config(j["config"]);
    std::vector<PublishedMaterialEntry> entries;
    for (auto &m : j["materials"])
      entries.push_back(material(m));
    auto keys = j["keys"].get<std::vector<std::string>>();
    out["raw"] = dump(filter_published_config(c, keys, entries));
    std::vector<std::string> notices;
    publish_normalize_material_entries(entries, c, &notices);
    out["notices"] = notices;
    out["normalized"] = Json::array();
    for (auto &m : entries)
      out["normalized"].push_back(m.keys);
    out["filtered"] = dump(filter_published_config(c, keys, entries));
    out["columns"] = Json::array();
    for (size_t slot = 0; slot < 6; ++slot) {
      auto r = publish_resolved_column(c, slot);
      out["columns"].push_back({publish_filament_columns(c, slot), index(r.file_column), r.exact, r.required_variant,
                                r.used_variant, index(publish_match_variant(c, slot, "Bowden High Flow")),
                                index(publish_filament_local_to_file(c, slot, 1))});
    }
    out["match"] = index(publish_match_variant(c, std::nullopt, "Direct Drive High Flow"));
    PublishedExtruderLayout author;
    author.extruder_ids = j["ids"].get<std::vector<int>>();
    author.variants = j["variants"].get<std::vector<std::string>>();
    out["extruders"] = Json::array();
    for (size_t i = 0; i < 6; ++i)
      out["extruders"].push_back(
          {resolve_published_extruder_slot(author, i, c, c),
           resolve_published_extruder_slot(author, i, c, c, c, "print_extruder_id", "print_extruder_variant")});
    out["names"] = Json::array();
    for (std::string s : j["names"])
      out["names"].push_back(
          {normalize_filament_type(s), publish_material_base_name(s), publish_base_key(s), publish_key_index(s)});
    make_publish_universal(c);
    out["universal"] = dump(c);
    std::cout << out.dump() << "\n";
  }
  Json lists;
  lists["structural"] = publish_structural_keys();
  lists["mixed"] = publish_mixed_keys();
  for (auto &o : publishable_printer_retraction_options())
    lists["retraction"].push_back({o.key, o.icon});
  for (auto &o : publishable_printer_z_hop_options())
    lists["z_hop"].push_back({o.key, o.icon});
  std::cout << lists.dump() << "\n";
}
