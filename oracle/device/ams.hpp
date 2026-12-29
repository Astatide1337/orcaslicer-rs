#pragma once
#include "headless.hpp"
#include <unordered_map>
#include <fast_float/fast_float.h>

// Headless members used by the pinned AMS parsing methods. The desktop app
// and its vendor agent are absent, as they are in a LAN replay without Bambu.
namespace AmsReference {
constexpr int Main = 0;
constexpr float INVALID_AMS_TEMPERATURE = std::numeric_limits<float>::min();
constexpr int HOLD_TIME_3SEC = 3, HOLD_TIMEOUT = 10000;
using DevFilamentStep = int;
using DevAmsSlotId = std::pair<int,int>;
struct MachineObject;
struct DevFilaSystem;
struct DevFilaSwitch {
    enum class SwitchPos { POS_IN_B, POS_IN_A };
    MachineObject* m_owner = nullptr;
    bool m_is_installed = false;
    enum class CaliStatus : int { CALI_IDLE, CALI_STEPING };
    CaliStatus m_cali_status = CaliStatus::CALI_IDLE;
    std::optional<bool> m_in_a_has_filament, m_in_b_has_filament;
    std::optional<DevAmsSlotId> m_in_a_slot, m_in_b_slot;
    std::optional<int> m_out_a_extruder_id, m_out_b_extruder_id;
    bool IsInstalled() const { return m_is_installed; }
    bool IsReady() const;
    void Reset();
    void ParseFilaSwitchInfo(const json&);
};
struct DevAmsTray {
    explicit DevAmsTray(std::string value) : id(std::move(value)) {}
    std::string id, color, setting_id, filament_setting_id, m_fila_type, tag_uid, sub_brands, weight, diameter,
        temp, time, bed_temp_type, bed_temp, nozzle_temp_min, nozzle_temp_max, xcam_info, uuid;
    wxString wx_color;
    int hold_count = 0, remain = 0, ctype = 0, cali_idx = -1;
    bool is_exists = false, is_slot_placeholder = false;
    float k = 0, n = 0;
    std::vector<std::string> cols;
    void UpdateColorFromStr(const std::string&);
};
struct DevAms {
    enum AmsType { EXT_SPOOL, AMS, AMS_LITE, N3F, N3S, AMS_LITE_MIXED };
    enum class DryStatus : char { Off, Checking, Drying, Cooling, Stopping, Error, CannotStopHeatOutofControl };
    enum class DrySubStatus { Off, Heating, Dehumidify };
    enum class DryFanStatus : char { Off, On };
    enum class CannotDryReason : int {};
    enum class DryCtrlMode : int { Off, OnTime, OnHumidity };
    struct DrySettings {
        std::string dry_filament;
        int dry_temp = -1, dry_hour = -1;
    };
    explicit DevAms(const std::string&, int extruder, int kind) : m_ext_id(extruder), m_ams_type(kind) {}
    ~DevAms() { for (auto& [id, tray] : m_trays) delete tray; }
    int m_ext_id, m_ams_type, m_left_dry_time = 0, m_humidity_percent = -1, m_humidity_level = -1;
    bool m_exist = false;
    float m_current_temperature = INVALID_AMS_TEMPERATURE;
    std::string m_display_name;
    std::set<int> m_binded_extruder_set;
    std::optional<DevFilaSwitch::SwitchPos> m_binded_switcher_pos;
    std::optional<DryStatus> m_dry_status;
    std::optional<DrySubStatus> m_dry_sub_status;
    std::optional<DryFanStatus> m_dry_fan1_status, m_dry_fan2_status;
    std::optional<DrySettings> m_dry_settings;
    std::optional<std::vector<CannotDryReason>> m_dry_cannot_reasons;
    std::map<std::string, DevAmsTray*> m_trays;
    void SetAmsType(int type) { m_ams_type = type; }
    int GetExtruderId() const { return m_ext_id; }
    const auto& GetTrays() const { return m_trays; }
    const auto& GetBindedExtruderSet() const { return m_binded_extruder_set; }
    auto GetSwitcherPos() const { return m_binded_switcher_pos; }
    auto GetDryStatus() const { return m_dry_status; }
    auto GetDrySubStatus() const { return m_dry_sub_status; }
    bool SupportDrying() const { return m_ams_type == N3F || m_ams_type == N3S; }
    bool IsSupportRemoteDry(const MachineObject*) const;
    bool AmsIsDrying();
};
struct MachineObject {
    static inline int m_sequence_id = 0;
    bool is_enable_ams_np = false, is_support_remote_dry = false, lite = false;
    int ams_version = 0, extrusion_cali_set_tray_id = -1;
    long ams_exist_bits = 0, tray_exist_bits = 0, tray_read_done_bits = 0, tray_reading_bits = 0, tray_is_bbl_bits = 0;
    std::time_t ams_user_setting_start = 0;
    std::chrono::system_clock::time_point extrusion_cali_set_hold_start;
    DevFilaSwitch track;
    DevFilaSystem* fila_system;
    auto GetFilaSystem() const { return fila_system; }
    std::vector<DevAmsTray> vt_slot;
    json sent = json::array();
    auto GetFilaSwitch() { return &track; }
    std::string get_printer_ams_type() const { return lite ? "f1" : ""; }
    static std::string setting_id_to_type(std::string, std::string material) { return material; }
    int publish_json(const json& value) { sent.push_back(value.dump()); return 0; }
};
namespace GUI {
struct Agent { std::string from_orca_filament_id(const std::string& id) { return id; } };
struct App { Agent* getAgent() { return nullptr; } };
inline App wxGetApp() { return {}; }
}

struct DevFilaSystem {
    struct Settings {
        std::optional<bool> insert, power, remain;
        void SetDetectOnInsertEnabled(bool value) { insert = value; }
        void SetDetectOnPowerupEnabled(bool value) { power = value; }
        void SetDetectRemainEnabled(bool value) { remain = value; }
    } m_ams_system_setting;
    int m_ams_cali_stat = 0;
    std::map<std::string, DevAms*> amsList;
    std::vector<DevFilamentStep> m_filament_change_steps;
    MachineObject* m_owner;
    const auto& GetAmsList() const { return amsList; }
    ~DevFilaSystem() { for (auto& [id, unit] : amsList) delete unit; }
    int CtrlAmsReset() const;
    int CtrlAmsStartDryingHour(int, std::string, int, int, bool, int, bool) const;
    int CtrlAmsStopDrying(int) const;
};
struct DevFilaSystemParser {
    static void ParseV1_0(const json&, MachineObject*, DevFilaSystem*, bool);
    static void ParseAgentFilament(const json&, MachineObject*, DevFilaSystem*);
};
struct DevExtder {
    static std::unordered_map<int, bool> GetBackupStatus(unsigned int);
};
struct DevUtil {
    static int get_flag_bits(std::string, int, int = 1);
    static int get_flag_bits(int, int, int=1, int=10);
    static int get_flag_bits(long value, int start) { return (value >> start) & 1; }
    static float string_to_float(const std::string&);
};
}
