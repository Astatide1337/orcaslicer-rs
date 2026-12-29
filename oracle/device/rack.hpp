#pragma once
#include "headless.hpp"
#include <boost/lexical_cast.hpp>
#include <unordered_set>

namespace RackReference {
using Slic3r::NozzleVolumeType;
constexpr int LOGIC_L_EXTRUDER_ID = 0;
struct MultiNozzleUtils {
    struct NozzleStatusRecorder {
        std::map<int,int> nozzle_filament_status, extruder_nozzle_status;
        int get_filament_in_nozzle(int) const;
        void set_nozzle_status(int, int, int = -1);
    };
    struct NozzleInfo {
        int group_id, extruder_id;
        std::string diameter;
        NozzleVolumeType volume_type;
    };
};
using NozzleInfo = MultiNozzleUtils::NozzleInfo;
struct Group {
    std::vector<NozzleInfo> groups;
    std::map<int,std::vector<NozzleInfo>> per_filament;
    const auto& get_used_nozzles_in_extruder() const { return groups; }
    std::vector<NozzleInfo> get_nozzles_for_filament(int id) const {
        const auto it = per_filament.find(id);
        return it == per_filament.end() ? std::vector<NozzleInfo>() : it->second;
    }
};
struct GCodeProcessorResult {
    Group* nozzle_group_result;
    std::vector<int> filament_change_sequence;
};
namespace GUI {
struct Presets {
    std::vector<std::vector<std::vector<float>>> volume;
    const auto& get_full_flush_matrix() const { return volume; }
};
struct Plater {
    GCodeProcessorResult result;
    Plater& background_process() { return *this; }
    GCodeProcessorResult* get_current_gcode_result() { return &result; }
};
struct App {
    Plater* active{};
    Presets* preset_bundle{};
    auto plater() { return active; }
};
inline App& wxGetApp() { static App app; return app; }
}
struct DevUtilBackend {
    static Group* GetNozzleGroupResult(GUI::Plater* plater) { return plater->result.nozzle_group_result; }
};
struct FilamentInfo {
    int id, tray_id;
    std::string ams_id, slot_id, filament_id, color;
};
struct DevNozzle {
    int position;
    float diameter, wear;
    std::string flow, category, color;
    int GetNozzleId() const { return position; }
    float GetNozzleDiameter() const { return diameter; }
    float GetNozzleWear() const { return wear; }
    const std::string& GetNozzleFlowType() const { return flow; }
    const std::string& GetFilamentId() const { return category; }
    const std::string& GetFilamentColor() const { return color; }
    static const std::string& ToNozzleFlowString(const std::string& flow) { return flow; }
    bool IsNormal() const { return true; }
    int pos_id{-1};
    int extruder{};
    bool IsEmpty() const { return pos_id == -1; }
    int GetLogicExtruderId() const { return extruder; }
    int GetNozzlePosId() const { return pos_id; }
};
struct NozzleSystem {
    std::optional<int> replacement;
    std::map<int,DevNozzle> mounted, rack;
    const auto& GetExtNozzles() const { return mounted; }
    const auto& GetRackNozzles() const { return rack; }
    const NozzleSystem* GetNozzleRack() const { return this; }
    auto GetReplaceNozzleTar() const { return replacement; }
    DevNozzle GetNozzleByPosId(int pos) const {
        const auto& inventory = pos < 16 ? mounted : rack;
        auto item = inventory.find(pos < 16 ? pos : pos - 16);
        return item == inventory.end() ? DevNozzle{} : item->second;
    }
};
struct MachineObject {
    static inline int m_sequence_id = 0;
    NozzleSystem nozzles;
    json sent = json::array();
    auto GetNozzleSystem() { return &nozzles; }
    int publish_json(const json& j) { sent.push_back(j.dump()); return 0; }
};
struct DevNozzleMappingCtrl {
    enum class NozzleMappingVersion { Version_V0, Version_V1 };
    MachineObject* m_obj;
    GUI::Plater* m_plater;
    std::string m_sequence_id, m_result, m_mqtt_reason, m_type, m_detail_msg;
    int m_errno;
    json m_detail_json, m_nozzle_mapping_json;
    std::unordered_map<int,int> m_nozzle_mapping;
    NozzleMappingVersion m_ack_version, m_req_version;
    float m_flush_weight_base, m_flush_weight_current;
    int CtrlGetAutoNozzleMappingV0(GUI::Plater*,const std::vector<FilamentInfo>&,int,int);
    int CtrlGetAutoNozzleMappingV1(GUI::Plater*);
    void ParseAutoNozzleMapping(const json&);
    void SetManualNozzleMappingByFila(int, int);
    void Clear();
    std::vector<int> GetMappedNozzlePosVecByFilaId(int) const;
    float GetFlushWeight(MachineObject*) const;
};
}
