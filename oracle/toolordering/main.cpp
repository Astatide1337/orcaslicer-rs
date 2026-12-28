#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include <nlohmann/json.hpp>
#include <iostream>
#include "PrintConfig.hpp"
#include "FilamentMixer.hpp"
#include "MultiNozzleUtils.hpp"
#include "ObjectID.hpp"
// Expose the intermediate stages without changing the linked implementation.
#define private public
#include "GCode/ToolOrdering.hpp"
#undef private
#include "Print.hpp"
#include "Layer.hpp"
#include "BeltBrim.hpp"
#include <boost/log/core.hpp>
#include <tbb/tbb.h>
using namespace Slic3r;
using json = nlohmann::json;
uint64_t bits(double x) {
    uint64_t b;
    memcpy(&b, &x, 8);
    return b;
}
json run(const json& q) {
    if(q.contains("cube")){
        DynamicPrintConfig c=DynamicPrintConfig::full_print_config();
        for(auto &[key,v]:q.at("config").items())c.set_deserialize_strict(key,v.get<std::string>());
        Print print;
        print.set_status_silent();
        Model model;
        auto &dims=q.at("cube");
        auto obj=model.add_object();
        obj->add_volume(make_cube(dims[0],dims[1],dims[2]));
        for(int i=0;i<q.value("copies",1);++i)obj->add_instance();
        print.apply(model,c);
        for(auto object:print.objects()){
            object->slice();
            for(auto l:object->layers())l->restore_untyped_slices();
            for(auto l:object->layers())l->anchor_bridges_in_neighbours();
            for(auto l:object->layers())l->make_perimeters();
        }
        if(q.contains("support")){
            auto o=const_cast<PrintObject*>(print.objects().front());
            for(auto &s:q.at("support")){
                auto l=o->add_support_layer(o->support_layers().size(),0,0.1,s[0]);
                if(s[1].get<bool>())l->support_fills.entities.push_back(new ExtrusionPath(erSupportMaterial));
                if(s[2].get<bool>())l->support_fills.entities.push_back(new ExtrusionPath(erSupportMaterialInterface));
            }
            if(q.contains("belt")){
                // Supply bands after slicing. The mesh-to-belt transform belongs to Print::apply.
                auto &cfg=const_cast<PrintConfig&>(print.config());
                cfg.belt_printer.value=true;
                cfg.belt_slice_rotation.value=BeltRotationAxis::Y;
                cfg.belt_slice_rotation_angle.value=45.;
                std::vector<BeltBrimBand> bands;
                for(auto &b:q.at("belt")){
                    bands.emplace_back();
                    bands.back().print_z=b[0];
                    if(b[1].get<bool>())bands.back().fills.entities.push_back(new ExtrusionPath(erBrim));
                }
                std::vector<ExtrusionEntityCollection> coincident(o->layers().size());
                coincident.front().entities.push_back(new ExtrusionPath(erBrim));
                o->set_belt_brim(std::move(coincident),{},std::move(bands));
            }
        }
        if(q.contains("wipe")){
            json rows=json::array();
            auto object=print.objects().front();
            for(auto l:object->layers()){
                LayerTools lt(l->print_z);
                lt.extruders=q.at("tools").get<std::vector<unsigned>>();
                auto &w=lt.wiping_extrusions();
                std::vector<const ExtrusionEntity*> entities;
                for(auto lr:l->regions()){
                    for(auto collection:{&lr->fills,&lr->perimeters})
                        for(auto e:collection->entities){
                            entities.push_back(e);
                            w.is_overriddable_and_mark(*dynamic_cast<const ExtrusionEntityCollection*>(e),print.config(),*object,lr->region());
                        }
                }
                json volumes=json::array(),assignments=json::array();
                for(auto &change:q.at("wipe"))
                    volumes.push_back(bits(w.mark_wiping_extrusions(print,change[0],change[1],change[2])));
                if(q.at("ensure").get<bool>())w.ensure_perimeters_infills_order(print);
                for(auto e:entities){
                    auto v=w.get_extruder_overrides(e,object,0,object->instances().size());
                    if(v)assignments.push_back(std::vector<int>(v->begin(),v->end()));
                    else assignments.push_back(nullptr);
                }
                rows.push_back({volumes,assignments,w.is_anything_overridden()});
            }
            return rows;
        }
        unsigned first=q.at("first");
        auto make_order=[&](const auto& target)->json{
        ToolOrdering order(target,first,q.at("prime"));
        order.sort_and_build_data(target,first,q.at("prime"));
        json layers=json::array();
        for(auto &lt:order){
            json row={bits(lt.print_z),lt.extruders,lt.has_object,lt.has_skirt,lt.has_wipe_tower,lt.wipe_tower_partitions};
            if(q.contains("support"))row.push_back(lt.has_support);
            layers.push_back(row);
        }
        return {layers,order.first_extruder(),order.last_extruder(),order.all_extruders()};
        };
        if(q.value("sequential",false))return make_order(*print.objects().front());
        return make_order(print);
    }
    DynamicPrintConfig c;
    for (auto &[key,v]:q.at("config").items()) c.set_deserialize_strict(key,v.get<std::string>());
    Print print;
    auto &config=const_cast<PrintConfig&>(print.config());
    config.apply(c,true);
    print.is_BBL_printer()=q.value("bambu",false);
    Model &model=const_cast<Model&>(print.model());
    auto &info=model.plates_custom_gcodes[model.curr_plate_index];
    info.mode=CustomGCode::Mode(q.at("mode").get<int>());
    for(auto &t:q.at("ticks")){
        CustomGCode::Item item{};
        item.print_z=t[0]; item.type=CustomGCode::Type(t[1].get<int>()); item.extruder=t[2];
        item.extra=std::to_string(info.gcodes.size());
        info.gcodes.push_back(item);
    }
    ToolOrdering o;
    o.m_print=&print;
    o.m_print_config_ptr=&config;
    o.m_print_full_config=&c;
    std::vector<double> zs;
    for(auto &l:q.at("layers"))zs.push_back(l[0]);
    o.initialize_layers(zs);
    for(auto &l:q.at("layers")){
        auto &lt=o.tools_for_layer(l[0]);
        lt.has_object|=l[1].get<bool>(); lt.has_support|=l[2].get<bool>();
        for(auto &x:l[3])lt.extruders.push_back(x);
        sort_remove_duplicates(lt.extruders);
    }
    if(q.contains("order"))o.handle_dontcare_extruder(q.at("order").get<std::vector<unsigned>>());
    else o.handle_dontcare_extruder(q.at("first").get<unsigned>());
    o.resolve_mixed_filaments(config);
    if(q.contains("reorder"))o.reorder_extruders_for_minimum_flush_volume(q.at("reorder"));
    o.enforce_mixed_component_order();
    o.fill_wipe_tower_partitions(config,q.at("bottom"),q.at("max"));
    bool inserted=o.insert_wipe_tower_extruder();
    if(inserted && q.contains("reorder"))o.reorder_extruders_for_minimum_flush_volume(q.at("reorder"));
    if(inserted)o.enforce_mixed_component_order();
    if(inserted)o.fill_wipe_tower_partitions(config,q.at("bottom"),q.at("max"));
    o.mark_skirt_layers(config,q.at("max"));
    o.collect_extruder_statistics(q.at("prime"));
    o.cal_most_used_extruder(config);
    o.assign_custom_gcodes(print);
    json rows=json::array();
    for(auto &lt:o){
        json last=json::array();
        for(auto id:lt.extruders)last.push_back(o.is_last_extrusion_layer(lt.print_z,id));
        json groups=json::array(), resolved=json::array();
        for(auto &[id,x]:lt.mixed_filament_resolution)resolved.push_back({id,x});
        for(auto &g:lt.mixed_sub_layer_groups){
            json heights=json::array();
            for(double h:g.sub_heights)heights.push_back(bits(h));
            groups.push_back({g.mixed_slot_0based,g.components_0based,heights,bits(g.layer_height),g.is_gradient,g.gradient_first_sorted_idx});
        }
        rows.push_back({bits(lt.print_z),lt.extruders,lt.has_object,lt.has_support,lt.has_skirt,lt.has_wipe_tower,
            lt.wipe_tower_partitions,bits(lt.wipe_tower_layer_height),bits(lt.wipe_tower_print_z),lt.wipe_tower_layer_ends,
            lt.custom_gcode?std::stoi(lt.custom_gcode->extra):-1,last,resolved,groups});
    }
    unsigned non_support=unsigned(-1);
    std::vector<int> initial(config.nozzle_diameter.size(),-1), initial_non_support=initial;
    bool found=o.cal_non_support_filaments(config,non_support,initial_non_support,initial);
    const auto &stats=o.m_stats_by_single_extruder;
    json result={rows,inserted,o.first_extruder(),o.last_extruder(),o.all_extruders(),o.get_most_used_extruder(),
        bits(o.cal_max_additional_fan(config)),parse_cyclic_order(q.at("cycle"),config.filament_diameter.size()),o.used_mixed_filaments(),
        {found,non_support,initial_non_support,initial},
        {stats.filament_change_count,stats.flush_filament_change_count,stats.filament_flush_weight}};
    if(print.is_BBL_printer()){
        const auto &curr=o.m_stats_by_multi_extruder_curr;
        result.push_back({config.filament_map.values,curr.filament_change_count,curr.flush_filament_change_count,curr.filament_flush_weight});
    }
    return result;
}
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    tbb::global_control control(tbb::global_control::max_allowed_parallelism,1);
    std::string line;
    while(std::getline(std::cin,line))std::cout<<run(json::parse(line)).dump()<<'\n';
}
