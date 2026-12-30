#pragma once

namespace PrintDialogReference {
constexpr int HOLD_TIME_3SEC = 3, HOLD_COUNT_MAX = 3;
struct MachineObject : Slic3r::MachineObject {
    enum DoorOpenCheckState { DOOR_OPEN_CHECK_DISABLE, DOOR_OPEN_CHECK_ENABLE_WARNING, DOOR_OPEN_CHECK_ENABLE_PAUSE_PRINT };
    DoorOpenCheckState xcam_door_open_check = DOOR_OPEN_CHECK_DISABLE;
    bool xcam__save_remote_print_file_to_storage = false;
    std::time_t xcam_door_open_check_start_time = 0, xcam__save_remote_print_file_to_storage_start_time = 0;
    bool get_save_remote_print_file_to_storage() { return xcam__save_remote_print_file_to_storage; }
    void command_set_door_open_check(DoorOpenCheckState);
    void command_set_save_remote_print_file_to_storage(bool);
    uint32_t get_flag_bits_no_border(std::string, int, int = 1) const;
};
using DevUtil = AmsReference::DevUtil;
using DevPrintingSpeedLevel = int;
struct Option {
    int current_detect_value = 0;
    bool is_support_detect = false;
    std::string current_detect_sensitivity_value;
    std::time_t detect_hold_start = 0;
};
struct DevPrintOptions {
    MachineObject* m_obj;
    int m_speed_level = 0;
    Option m_buildplate_align_detection, m_purify_air_at_print_end, m_fod_check_detection,
        m_displacement_detection, m_smart_nozzle_blob_detection, m_snapshot_detection,
        m_idel_heating_protect_detection, m_first_layer_detection, m_ai_monitoring_detection,
        m_auto_recovery_detection, m_allow_prompt_sound_detection, m_filament_tangle_detection;
    enum class PurifyAirAtPrintEndState { PurifyAirDisable, PurifyAirByInside, PurifyAirByOutside };
    int command_xcam_control(std::string, bool, MachineObject*, std::string = "");
    int command_set_printing_option(bool, MachineObject*);
    int command_set_prompt_sound(bool, MachineObject*);
    int command_set_filament_tangle_detect(bool, MachineObject*);
    int command_set_purify_air_at_print_end(PurifyAirAtPrintEndState, MachineObject*);
    int command_set_snapshot_control(int, MachineObject*);
    int command_smart_nozzle_blob_detect_mode(int);
    int command_set_against_continued_heating_mode(bool);
};
struct DevPrintOptionsParser {
    static void Parse(DevPrintOptions*, const json&);
    static void ParseDetectionV2_0(DevPrintOptions*, std::string);
    static void ParseDetectionV2_1(DevPrintOptions*, std::string);
};
#include "print_dialog.inc"

json replay(const json& input)
{
    MachineObject printer;
    DevPrintOptions options{&printer};
    printer.m_sequence_id = input["sequence"];
    const auto& report = input["report"];
    DevPrintOptionsParser::ParseDetectionV2_0(&options, report["cfg"]);
    DevPrintOptionsParser::ParseDetectionV2_1(&options, report["cfg"]);
    DevPrintOptionsParser::Parse(&options, report);
    json snapshot = json::array();
    using D = DevPrintOptions;
    for (const auto option : {&D::m_buildplate_align_detection, &D::m_purify_air_at_print_end,
        &D::m_fod_check_detection, &D::m_displacement_detection, &D::m_smart_nozzle_blob_detection,
        &D::m_snapshot_detection, &D::m_first_layer_detection, &D::m_ai_monitoring_detection,
        &D::m_auto_recovery_detection, &D::m_allow_prompt_sound_detection, &D::m_filament_tangle_detection,
        &D::m_idel_heating_protect_detection}) {
        auto& value = options.*option;
        snapshot.push_back({value.current_detect_value, value.is_support_detect, value.current_detect_sensitivity_value});
    }
    const auto enabled = input["on"].get<bool>();
    const auto mode = input["mode"].get<int>();
    const auto level = input["level"].get<std::string>();
    for (const auto& module : {"printing_monitor", "spaghetti_detector", "pileup_detector", "clump_detector", "airprint_detector"})
        options.command_xcam_control(module, enabled, &printer, level);
    options.command_xcam_control("first_layer_inspector", enabled, &printer);
    options.command_xcam_control("buildplate_marker_detector", enabled, &printer);
    options.command_set_printing_option(enabled, &printer);
    options.command_set_prompt_sound(enabled, &printer);
    options.command_set_filament_tangle_detect(enabled, &printer);
    if (!enabled) printer.xcam__save_remote_print_file_to_storage = true;
    printer.command_set_save_remote_print_file_to_storage(enabled);
    printer.command_set_door_open_check(static_cast<MachineObject::DoorOpenCheckState>(mode));
    options.command_xcam_control("plate_offset_switch", enabled, &printer);
    options.command_xcam_control("fod_check", enabled, &printer);
    options.command_xcam_control("model_movement_check", enabled, &printer);
    options.command_set_purify_air_at_print_end(static_cast<DevPrintOptions::PurifyAirAtPrintEndState>(mode), &printer);
    options.command_smart_nozzle_blob_detect_mode(mode);
    options.command_set_snapshot_control(enabled, &printer);
    options.command_set_against_continued_heating_mode(enabled);
    return {snapshot, printer.sent};
}
}

namespace AmsReference {
struct AMSDryCtrWin {
    bool is_dry_ctr_idle(DevAms*);
};
#define _L(x) wxString::FromUTF8(x)
#include "dry_dialog.inc"
#undef _L

json replay_dry_dialog(const json& input)
{
    MachineObject printer;
    printer.is_support_remote_dry = input["remote"];
    DevAms ams("0", 0, input["kind"]);
    ams.m_dry_status = input["status"].get<DevAms::DryStatus>();
    ams.m_dry_sub_status = input["substatus"].get<DevAms::DrySubStatus>();
    auto reasons = input["reasons"].get<std::vector<DevAms::CannotDryReason>>();
    wxString text;
    if (!reasons.empty() && reasons != std::vector{DevAms::CannotDryReason::DryingInProgress})
        text = organize_cannot_reasons_text(reasons);
    return {ams.IsSupportRemoteDry(&printer), AMSDryCtrWin{}.is_dry_ctr_idle(&ams), text.ToStdString()};
}
}

namespace SkipDialogReference {
enum class PartState { psUnCheck, psChecked, psSkipped };
struct Button {
    std::string tooltip;
    void SetToolTip(std::string text) { tooltip = text; }
};
struct PartSkipDialog {
    std::map<int, PartState> m_parts_state;
    std::vector<int> m_partskip_ids;
    Button* m_apply_btn;
    bool is_model_support_partskip, m_enable_apply_btn = false;
    Slic3r::MachineObject* m_obj;
    bool IsAllCanceled();
    void UpdateApplyButtonStatus();
    void apply();
};
#define _L(x) std::string(x)
#define wxEmptyString std::string()
#include "skip_dialog.inc"
#undef _L
#undef wxEmptyString
json replay(const json& input)
{
    Slic3r::MachineObject printer;
    printer.m_sequence_id = input["sequence"];
    Button button;
    PartSkipDialog dialog{{}, {}, &button, input["labeled"], false, &printer};
    for (int i = 0; i < input["count"].get<int>(); ++i)
        dialog.m_parts_state[i] = PartState::psUnCheck;
    for (int id : input["selected"]) dialog.m_parts_state[id] = PartState::psChecked;
    for (int id : input["skipped"]) dialog.m_parts_state[id] = PartState::psSkipped;
    dialog.UpdateApplyButtonStatus();
    dialog.apply();
    return {button.tooltip, printer.sent};
}
}
