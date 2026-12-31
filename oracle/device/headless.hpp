#pragma once
#include <charconv>
#include <chrono>
#include <boost/format.hpp>
#include <cmath>
#include <ctime>
#include <string>
#include <vector>
#include <boost/log/trivial.hpp>
#include <boost/log/core.hpp>
#include <nlohmann/json.hpp>
#include "mapping.hpp"
#include "libslic3r/calib.hpp"
#include "slic3r/Utils/PrinterNetworkTypes.hpp"

using json = nlohmann::json;

namespace Slic3r {
using DevPrintingSpeedLevel = int;
struct PACalibExtruderInfo;
struct PACalibIndexInfo;
class PACalibResult;
class X1CCalibInfos;
struct DevFan;
struct MachineObject {
    struct Settings {
        void SetDetectOnInsertEnabled(bool) {}
        void SetDetectOnPowerupEnabled(bool) {}
        void SetDetectRemainEnabled(bool) {}
        void SetAutoRefillEnabled(bool) {}
    };
    struct FilamentSystem {
        Settings settings;
        Settings& GetAmsSystemSetting() { return settings; }
    };
    FilamentSystem fsettings;
    FilamentSystem* m_fila_system = &fsettings;
    std::time_t ams_user_setting_start = 0, ams_switch_filament_start = 0;
    bool ams_air_print_status = false, in_extrusion_cali = false, is_enable_np = false;
    std::chrono::system_clock::time_point last_extrusion_cali_start_time;
    DevFan* fan_for_controls = nullptr;
    DevFan* GetFan() { return fan_for_controls; }
    bool is_in_extrusion_cali() const { return in_extrusion_cali; }
    int command_ams_user_settings(bool, bool, bool);
    int command_ams_switch_filament(bool);
    int command_ams_air_print_detect(bool);
    int command_start_extrusion_cali(int, int, int, float, std::string);
    int command_stop_extrusion_cali();
    int command_extrusion_cali_set(int, std::string, std::string, float, float, int, int, float);
    static inline int m_sequence_id;
    static constexpr int GET_VERSION_RETRYS = 5;
    static constexpr int HOLD_COUNT_CAMERA = 3;
    std::time_t camera_recording_ctl_start = 0, camera_now = 0;
    static constexpr int HOLD_TIME_3SEC = 3;
    bool has_ipcam = false, file_model_download = false, virtual_camera = false;
    LiveviewLocal liveview_local = LVL_None;
    LiveviewRemote liveview_remote = LVR_None;
    FileLocal file_local = FL_None;
    FileRemote file_remote = FR_None;
    bool timelapse_storage_check_done = false, timelapse_storage_is_enough = true;
    int timelapse_storage_check_result = -1, timelapse_storage_file_count = 0;
    std::string webcam_stream_url, local_rtsp_url, tutk_state;
    std::vector<std::string> camera_resolution_supported;
    void apply_camera_report(const json& jj, bool key_field_only);
    void apply_camera_reply(const json& j, bool key_field_only);
    int command_ipcam_check_timelapse_storage(const std::string&, int);
    int command_ipcam_delete_oldest_timelapse(const std::string&, int);
    bool camera_recording_when_printing = false, camera_timelapse = false;
    int camera_timelapse_hold_count = 0, camera_resolution_hold_count = 0;
    std::string camera_resolution;
    std::string dev_id = "mock";
    std::chrono::system_clock::time_point last_request_push;
    static constexpr long REQUEST_PUSH_MIN_TIME = 1000;
    int publish_gcode(std::string);
    int command_request_push_all(bool);
    int command_clean_print_error(std::string, int);
    int command_set_printing_speed(DevPrintingSpeedLevel);
    int command_ipcam_record(bool);
    int command_ipcam_timelapse(bool);
    int command_ipcam_resolution_set(std::string);
    int get_version_retry = 0, mc_print_percent = 0, jobState_ = 0;
    BBLSubTask* get_subtask() { return nullptr; }
    DevFilaSystem filament_system;
    std::vector<DevAmsTray> vt_slot;
    const DevFilaSystem* GetFilaSystem() const { return &filament_system; }
    int check_resume_condition() const { return jobState_ > 1; }
    json sent = json::array();
    int publish_json(const json& value, int qos = 0, int flags = 0) {
        sent.push_back({value.dump(), qos, flags});
        return 0;
    }
    int command_ams_filament_settings(int, int, std::string, std::string, std::string, std::string, int,
                                      int, const std::vector<std::string>&, int);
    int command_ams_drying_stop();
    int command_get_pa_calibration_tab(const PACalibExtruderInfo&);
    int command_start_pa_calibration(const X1CCalibInfos&, int);
    int command_set_pa_calibration(const std::vector<PACalibResult>&, bool);
    int command_delete_pa_calibration(const PACalibIndexInfo&);
    int commnad_select_pa_calibration(const PACalibIndexInfo&);
    int command_start_flow_ratio_calibration(const X1CCalibInfos&);
    int command_get_flow_ratio_calibration_result(float);
    int command_get_pa_calibration_result(float);
    std::vector<PACalibResult> pa_calib_results;
    // The DevCalib replay checks the table rather than the old MachineObject UI cache.
    void reset_pa_cali_history_result() {}
    bool request_tab_from_bbs = false;
    int command_task_pause();
    int command_task_resume();
    int command_task_abort();
    int command_task_cancel(std::string);
    int command_task_partskip(std::vector<int>);
    int command_stop_buzzer();
    int command_set_nozzle_new(int, int);
    int command_refresh_nozzle();
    int targ_nozzle_id_from_pc = 0;
    int command_select_extruder(int);
    int command_set_chamber(int);
    bool lan_mode = false;
    bool is_lan_mode_printer() const { return lan_mode; }
    int command_get_version(bool = true);
    int command_get_access_code();
    int mc_print_stage = 0, mc_print_error_code = 0, mc_left_time = 0, print_error = 0;
    std::string m_print_error_img_id;
    static std::string get_error_code_str(int);
    void apply_print_fields(const json&);
    void update_print_progress(const json&);
    int get_flag_bits(int, int, int, int = 10) const;
};
struct DevCtrlInfo {
    DevCtrlInfo() = default;
    DevCtrlInfo(MachineObject*, int, const json&, int, int) {}
};
struct DevAmsSystemFirmwareSwitch {
    struct Owner {
        MachineObject* machine;
        MachineObject* GetOwner() const { return machine; }
    };
    Owner* m_owner;
    std::string m_status;
    DevCtrlInfo m_ctrl_switching;
    int CrtlSwitchFirmware(int);
};
struct DevFan {
    MachineObject* m_owner = nullptr;
    int command_control_fan(int, int);
    int command_control_fan_new(int, int);
    unsigned fan_gear = 0;
    int cooling_fan_speed = 0, big_fan1_speed = 0, big_fan2_speed = 0, heatbreak_fan_speed = 0;
    void ParseV1_0(const json&);
    using CommandCallBack = std::function<void(const json&)>;
    std::map<std::string, CommandCallBack> m_callback_list;
    int command_control_air_duct(int, int, const CommandCallBack&);
};
namespace GUI {
struct FanControlNew {
    MachineObject* m_obj;
    int m_part_id;
    int m_current_speed;
    void post_event() {}
    void command_control_fan();
};
}
}
