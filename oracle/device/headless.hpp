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

using json = nlohmann::json;

namespace Slic3r {
using DevPrintingSpeedLevel = int;
struct PACalibExtruderInfo;
struct MachineObject {
    static inline int m_sequence_id;
    static constexpr int GET_VERSION_RETRYS = 5;
    static constexpr int HOLD_COUNT_CAMERA = 3;
    std::time_t camera_recording_ctl_start = 0;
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
struct DevFan {
    MachineObject* m_owner = nullptr;
    int command_control_fan(int, int);
    int command_control_fan_new(int, int);
    unsigned fan_gear = 0;
    int cooling_fan_speed = 0, big_fan1_speed = 0, big_fan2_speed = 0, heatbreak_fan_speed = 0;
    void ParseV1_0(const json&);
};
}
