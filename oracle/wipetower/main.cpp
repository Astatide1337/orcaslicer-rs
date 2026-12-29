#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include <nlohmann/json.hpp>
#include <iostream>
#include "PrintConfig.hpp"
#include "Print.hpp"
#include "MultiNozzleUtils.hpp"
#include "GCode/WipeTower.hpp"
#include "GCode/WipeTower2.hpp"
#include "GCode/WipeTowerEstimate.hpp"
using namespace Slic3r;
using json = nlohmann::json;
uint64_t bits(double x) {
    uint64_t b;
    memcpy(&b, &x, 8);
    return b;
}
Point point(const json &v) { return Point(v[0].get<int>(), v[1].get<int>()); }
json xy(Vec2f p){return {bits(p.x()),bits(p.y())};}
json path(const std::vector<Vec2f> &points){
    json v=json::array();
    for(auto p:points)v.push_back(xy(p));
    return v;
}
json change(WipeTower::ToolChangeResult &t){
    json ex=json::array();
    for(auto &e:t.extrusions)ex.push_back({xy(e.pos),bits(e.width),e.tool});
    auto &n=t.nozzle_change_result;
    json nozzle={n.gcode,path(n.wipe_path),n.is_extruder_change};
    if(!n.gcode.empty())nozzle.push_back({xy(n.start_pos),xy(n.end_pos),xy(n.origin_start_pos)});
    return {bits(t.print_z),bits(t.layer_height),t.gcode,ex,xy(t.start_pos),xy(t.end_pos),bits(t.elapsed_time),
        t.priming,t.is_tool_change,xy(t.tool_change_start_pos),path(t.wipe_path),bits(t.purge_volume),t.initial_tool,t.new_tool,
        t.is_finish_first,t.is_contact,nozzle,t.combined_away,t.force_travel,t.unretract_on_arrival,bits(t.total_extrusion_length_in_plane())};
}
json prime(const DynamicPrintConfig &c,const json &q){
    PrintConfig config;
    PrintRegionConfig region;
    config.apply(c,true);
    region.apply(c,true);
    auto tools=q.at("tools").get<std::vector<unsigned>>();
    auto matrix=WipeTower2::extract_wipe_volumes(c);
    WipeTower2 tower(config,region,0,Vec3d::Zero(),matrix,tools.front());
    for(size_t i=0;i<matrix.size();i++)tower.set_extruder(i,config);
    auto res=tower.prime(q.at("prime_height"),tools,false);
    json changes=json::array(),used=json::array();
    for(auto &t:res)changes.push_back(change(t));
    for(float x:tower.get_used_filament())used.push_back(bits(x));
    return {changes,used,tower.get_number_of_toolchanges(),bits(tower.get_depth()),bits(tower.get_brim_width()),
        bits(tower.get_rib_width()),bits(tower.get_rib_length()),WipeTower2::use_gap_wall(config),WipeTower2::wait_for_temp_enabled(config)};
}
json generate(const DynamicPrintConfig &c,const json &q){
    PrintConfig config;
    PrintRegionConfig region;
    config.apply(c,true);
    region.apply(c,true);
    auto matrix=WipeTower2::extract_wipe_volumes(c);
    WipeTower2 tower(config,region,0,Vec3d::Zero(),matrix,0);
    for(size_t i=0;i<matrix.size();i++) tower.set_extruder(i,config);
    float z=0;
    unsigned current=0;
    for(auto &layer:q.at("plan")){
        float h=layer[0];
        z+=h;
        tower.plan_toolchange(z,h,current,current);
        for(auto &v:layer[1]){
            unsigned next=v[0];
            tower.plan_toolchange(z,h,current,next,v[1]);
            current=next;
        }
    }
    std::vector<std::vector<WipeTower::ToolChangeResult>> layers;
    tower.generate(layers);
    json changes=json::array(),used=json::array(),pairs=json::array(),history=json::array(),compact=json::array();
    for(auto &row:layers){
        json v=json::array();
        for(auto &t:row)v.push_back(change(t));
        changes.push_back(v);
    }
    for(float x:tower.get_used_filament())used.push_back(bits(x));
    for(auto [z,d]:tower.get_z_and_depth_pairs())pairs.push_back({bits(z),bits(d)});
    for(auto [z,values]:tower.get_used_filament_until_layer()){
        json v=json::array();
        for(float x:values)v.push_back(bits(x));
        history.push_back({bits(z),v});
    }
    for(float x:compute_compacted_wipe_tower_z(layers,0.1f))compact.push_back(bits(x));
    return {changes,used,tower.get_number_of_toolchanges(),bits(tower.get_depth()),bits(tower.get_brim_width()),
            bits(tower.get_rib_width()),bits(tower.get_rib_length()),pairs,history,compact,xy(tower.get_rib_offset())};
}
json bambu(const DynamicPrintConfig &c,const json &q){
    PrintConfig cfg;
    cfg.apply(c,true);
    std::vector<unsigned> ids;
    std::vector<int> map;
    for(int x:cfg.filament_map.values){
        ids.push_back(ids.size());
        map.push_back(x-1);
    }
    std::vector<MultiNozzleUtils::NozzleInfo> nozzles;
    for(int i=0;i<cfg.nozzle_diameter.size();++i)
        nozzles.push_back({"0.4",nvtStandard,i,i});
    if(c.has("filament_nozzle_map")){
        nozzles.clear();
        for(size_t i=0;i<map.size();++i){
            int group=cfg.filament_nozzle_map.get_at(i)-1;
            if(group==int(nozzles.size()))nozzles.push_back({"0.4",nvtStandard,map[i],group});
            map[i]=group;
        }
    }
    auto groups=MultiNozzleUtils::LayeredNozzleGroupResult::create(map,nozzles,ids);
    if(!groups)throw std::runtime_error("invalid map");
    float height=0;
    for(auto &l:q.at("bambu"))height+=l[0].get<float>();
    WipeTower tower(cfg,0,Vec3d::Zero(),0,height,ids);
    tower.set_nozzle_group_result(*groups);
    tower.set_first_layer_flow_ratio(1);
    tower.set_accelerations({0},{0},{0},{0});
    tower.set_used_filament_ids(std::vector<int>(ids.begin(),ids.end()));
    tower.set_filament_categories(cfg.filament_adhesiveness_category.values);
    for(auto id:ids)tower.set_extruder(id,cfg);
    float z=0;
    unsigned tool=0;
    for(auto &l:q.at("bambu")){
        float h=l[0];z+=h;
        tower.plan_toolchange(z,h,tool,tool);
        for(auto &x:l[1]){
            unsigned next=x[0];
            tower.plan_toolchange(z,h,tool,next,x[1],x[1],x[2]);
            tool=next;
        }
    }
    std::vector<std::vector<WipeTower::ToolChangeResult>> layers;
    tower.generate_new(layers);
    json changes=json::array(),used=json::array(),walls=json::array();
    for(auto &layer:layers){
        json row=json::array();
        for(auto &t:layer)row.push_back(change(t));
        changes.push_back(row);
    }
    for(float f:tower.get_used_filament())used.push_back(bits(f));
    for(auto &[z,paths]:tower.get_outer_wall()){
        json row=json::array();
        for(auto &pl:paths){
            json line=json::array();
            for(auto &p:pl.points)line.push_back({p.x(),p.y()});
            row.push_back(line);
        }
        walls.push_back({bits(z),row});
    }
    return {changes,used,tower.get_number_of_toolchanges(),bits(tower.width()),bits(tower.get_depth()),bits(tower.get_brim_width()),bits(tower.get_rib_width()),bits(tower.get_rib_length()),walls,xy(tower.get_rib_offset())};
}
template <class T>
json whole(T &tower, const PrintConfig &cfg, const json &q, json priming) {
  constexpr bool second = std::is_same_v<T, WipeTower2>;
  // ToolOrdering propagates partitions down from the last actual change.
  size_t partitions_end = 0, index = 0;
  for (auto &l : q.at("whole")) {
    ++index;
    for (auto &v : l[3])
      if (v[0] != v[1])
        partitions_end = index;
  }
  index = 0;
  for (auto &l : q.at("whole")) {
    float z = l[0], h = l[1];
    unsigned a = l[2];
    tower.plan_toolchange(z, h, a, a);
    for (auto &v : l[3]) {
      if constexpr (second)
        tower.plan_toolchange(z, h, v[0], v[1], v[2]);
      else
        tower.plan_toolchange(z, h, v[0], v[1], v[2], v[3], v[4]);
    }
    ++index;
    if constexpr (!second) {
      if (!q.at("reaches").get<bool>() && index > partitions_end &&
          (cfg.enable_wrapping_detection ||
           cfg.timelapse_type.value == TimelapseType::tlSmooth))
        tower.set_last_layer_extruder_fill(false);
    }
  }
  static Print print;
  auto &data = const_cast<WipeTowerData &>(print.wipe_tower_data());
  data.clear();
  float height;
  json pairs = json::array(), walls = json::array(), rows = json::array(),
       used = json::array(), bottom = json::array(), last = nullptr;
  if constexpr (second) {
    tower.generate(data.tool_changes);
    height = tower.get_wipe_tower_height();
    for (auto [z, d] : tower.get_z_and_depth_pairs())
      pairs.push_back({bits(z), bits(d)});
  } else {
    tower.set_used_filament_ids(q.at("used").get<std::vector<int>>());
    tower.set_filament_categories(cfg.filament_adhesiveness_category.values);
    tower.generate_new(data.tool_changes);
    height = tower.get_height();
    for (auto &[z, paths] : tower.get_outer_wall()) {
      json row = json::array();
      for (auto &pl : paths) {
        json line = json::array();
        for (auto &p : pl.points)
          line.push_back({p.x(), p.y()});
        row.push_back(line);
      }
      walls.push_back({bits(z), row});
    }
  }
  auto bb = tower.get_bbx();
  data.rib_offset = tower.get_rib_offset();
  bool reaches = q.at("reaches");
  double top = q.at("top"), h = q.at("height");
  if (reaches || (second && cfg.single_extruder_multi_material)) {
    if (!reaches || tower.layer_finished())
      tower.set_layer(float(top + (reaches ? h : 0)), float(h), 0, false, true);
    auto t = tower.tool_change(unsigned(-1));
    // Type1 never initializes the unload-only writer start. Do not serialize
    // stack bytes.
    if constexpr (!second) {
      t.start_pos.setZero();
      t.tool_change_start_pos.setZero();
    }
    last = change(t);
  }
  auto wall = cfg.wipe_tower_wall_type.value;
  data.construct_mesh(tower.width(), tower.get_depth(), height,
                      tower.get_brim_width(), wall == WipeTowerWallType::wtwRib,
                      tower.get_rib_width(), tower.get_rib_length(),
                      cfg.wipe_tower_fillet_wall.value,
                      second && wall == WipeTowerWallType::wtwCone
                          ? float(cfg.wipe_tower_cone_angle.value)
                          : 0.f);
  for (auto p : data.wipe_tower_mesh_data->bottom.points)
    bottom.push_back({p.x(), p.y()});
  uint64_t hash = 0xcbf29ce484222325;
  size_t faces = 0;
  for (auto *mesh : {&data.wipe_tower_mesh_data->real_wipe_tower_mesh,
                     &data.wipe_tower_mesh_data->real_brim_mesh})
    for (auto &face : mesh->its.indices) {
      ++faces;
      for (int i : face)
        for (int k = 0; k < 3; k++)
          hash = (hash ^ bits(mesh->its.vertices[i][k])) * 0x100000001b3;
    }
  for (auto &layer : data.tool_changes) {
    json row = json::array();
    for (auto &t : layer)
      row.push_back(change(t));
    rows.push_back(row);
  }
  for (float x : tower.get_used_filament())
    used.push_back(bits(x));
  return {priming,
          rows,
          last,
          used,
          tower.get_number_of_toolchanges(),
          bits(tower.width()),
          bits(tower.get_depth()),
          bits(height),
          bits(tower.get_brim_width()),
          xy(data.rib_offset),
          bits(tower.get_rib_width()),
          bits(tower.get_rib_length()),
          {{bits(bb.min.x()), bits(bb.min.y())},
           {bits(bb.max.x()), bits(bb.max.y())}},
          bottom,
          pairs,
          walls,
          {faces, hash}};
}
json build(const DynamicPrintConfig &c, const json &q) {
  PrintConfig cfg;
  PrintRegionConfig region;
  PrintObjectConfig obj;
  cfg.apply(c, true);
  region.apply(c, true);
  obj.apply(c, true);
  unsigned n = cfg.filament_colour.size(), first = q.at("first");
  auto tools = q.at("tools").get<std::vector<unsigned>>();
  if (resolve_wipe_tower_type(c) == WipeTowerType::Type2) {
    std::vector<std::vector<float>> matrix(n, std::vector<float>(n));
    for (unsigned i = 0; i < n * n; i++) {
      float v = cfg.flush_volumes_matrix.values.at(i);
      if (v > 0 &&
          (!cfg.purge_in_prime_tower || !cfg.single_extruder_multi_material))
        v = cfg.prime_volume;
      matrix[i / n][i % n] = v;
    }
    WipeTower2 tower(cfg, region, 0, Vec3d::Zero(), matrix, first);
    for (unsigned i = 0; i < n; i++)
      tower.set_extruder(i, cfg);
    json priming = json::array();
    for (auto &t : tower.prime(q.at("prime_height"), tools, false))
      priming.push_back(change(t));
    return whole(tower, cfg, q, priming);
  }
  WipeTower tower(cfg, 0, Vec3d::Zero(), first, q.at("top"), tools);
  tower.set_first_layer_flow_ratio(
      obj.set_other_flow_ratios ? float(region.first_layer_flow_ratio) : 1.f);
  tower.set_has_tpu_filament(q.at("tpu"));
  std::vector<int> map;
  std::vector<MultiNozzleUtils::NozzleInfo> nozzles;
  for (unsigned i = 0; i < n; i++) {
    int g = c.has("filament_nozzle_map") ? cfg.filament_nozzle_map.get_at(i) - 1
                                         : cfg.filament_map.get_at(i) - 1;
    map.push_back(g);
    if (g == int(nozzles.size()))
      nozzles.push_back(
          {"0.4", nvtStandard, cfg.filament_map.get_at(i) - 1, g});
  }
  auto groups =
      MultiNozzleUtils::LayeredNozzleGroupResult::create(map, nozzles, tools);
  tower.set_nozzle_group_result(*groups);
  std::vector<double> travel;
  for (size_t i = 0; i < cfg.initial_layer_travel_acceleration.size(); i++)
    travel.push_back(
        cfg.initial_layer_travel_acceleration.get_at(i).get_abs_value(
            obj.travel_acceleration.get_at(i)));
  tower.set_accelerations(obj.default_acceleration.values,
                          obj.initial_layer_acceleration.values,
                          obj.travel_acceleration.values, travel);
  tower.set_has_filament_switcher(c.has("has_filament_switcher") &&
                                  c.opt_bool("has_filament_switcher"));
  Polygon bed;
  for (auto &p : cfg.printable_area.values)
    bed.points.push_back(Point::new_scale(p.x(), p.y()));
  tower.set_shared_print_bed({bed});
  for (unsigned i = 0; i < n; i++)
    tower.set_extruder(i, cfg);
  return whole(tower, cfg, q, json::array());
}
json run(const json &q) {
    SCALING_FACTOR = q.at("large").get<bool>() ? SCALING_FACTOR_INTERNAL_LARGE_PRINTER : SCALING_FACTOR_INTERNAL;
    DynamicPrintConfig c;
    for (auto &[key, v] : q.at("config").items())
        c.set_deserialize_strict(key, v.get<std::string>());
    if(q.contains("whole"))return build(c,q);
    if(q.contains("bambu"))return bambu(c,q);
    if(q.contains("plan"))return generate(c,q);
    if(q.contains("tools"))return prime(c,q);
    auto type = resolve_wipe_tower_type(c);
    auto ids = q.at("ids").get<std::vector<unsigned>>();
    auto f = estimate_wipe_tower_footprint(c, type, ids, q.at("layer"), q.at("height"));
    bool printed =
        prime_tower_is_printed(c, q.at("by_object").get<bool>() ? PrintSequence::ByObject : PrintSequence::ByLayer,
                               ids.size(), q.at("instances"), q.at("mixed"));
    auto outline = estimate_wipe_tower_first_layer_outline(c, type, f.width, f.depth, f.height);
    json points = json::array();
    for (auto &p : outline.points)
        points.push_back({p.x(), p.y()});
    json anchor = nullptr;
    if (f.depth > 0) {
        Polygons obstacles;
        for (auto &row : q.at("obstacles")) {
            Polygon poly;
            for (auto &v : row)
                poly.points.push_back(point(v));
            obstacles.push_back(poly);
        }
        auto p = nearest_clear_wipe_tower_anchor(BoundingBox(Point(0, 0), Point(120000000, 120000000)), outline,
                                                 obstacles, point(q.at("target")));
        if (p)
            anchor = {p->x(), p->y()};
    }
    json volumes = json::array();
    for (auto &row : WipeTower2::extract_wipe_volumes(c))
        for (float x : row)
            volumes.push_back(bits(x));
    return {int(type),          printed, bits(f.width), bits(f.depth), bits(f.height),
            bits(f.brim_width), points,  anchor,        volumes};
}
int main() {
    std::string s;
    while (std::getline(std::cin, s))
        std::cout << run(json::parse(s)).dump() << '\n';
}
