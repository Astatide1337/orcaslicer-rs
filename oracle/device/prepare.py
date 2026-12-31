"""Extract unchanged method bodies where the upstream class requires the GUI."""
import re
import sys
from pathlib import Path

reference = Path(sys.argv[1]) / "src/slic3r/GUI"
destination = Path(sys.argv[2])
device = (reference / "DeviceManager.cpp").read_text()
core = reference / "DeviceCore"


def function(text, signature):
    start = text.index(signature)
    end = text.index("\n}", start) + 2
    return text[start:end]


names = (
    "publish_gcode", "command_request_push_all", "command_clean_print_error",
    "command_task_pause", "command_task_resume", "command_task_abort",
    "command_task_cancel", "command_task_partskip", "command_stop_buzzer",
    "command_ams_user_settings", "command_ams_switch_filament", "command_ams_air_print_detect",
    "command_start_extrusion_cali", "command_stop_extrusion_cali", "command_extrusion_cali_set",
    "command_set_nozzle_new", "command_refresh_nozzle", "command_set_chamber",
    "command_ams_filament_settings", "command_ams_drying_stop", "command_get_pa_calibration_tab",
    "command_start_pa_calibration", "command_set_pa_calibration", "command_delete_pa_calibration",
    "commnad_select_pa_calibration", "command_start_flow_ratio_calibration",
    "command_get_flow_ratio_calibration_result", "command_get_pa_calibration_result",
    "command_get_version", "command_get_access_code", "update_print_progress",
    "get_flag_bits(int", "command_set_printing_speed", "command_ipcam_record",
    "command_ipcam_timelapse", "command_ipcam_resolution_set",
)
chunks = [function(device, re.search(r"^(?:int|void) MachineObject::" + re.escape(name), device, re.M)[0])
          for name in names]
# A deterministic clock stands in for time(nullptr) in camera replays.
for idx, name in enumerate(names):
    if name.startswith("command_ipcam_"):
        chunks[idx] = chunks[idx].replace("time(nullptr)", "camera_now")
start = device.index("                    if (!key_field_only) {", device.index("#pragma region  camera"))
end = device.index('\n\n                        try {\n                            if (jj.contains("xcam"))', start)
chunks += [function(device, "static ENUM enum_index_of").join(["template <class ENUM>\n",""]),
           "void MachineObject::apply_camera_report(const json& jj, bool key_field_only) {\n"
            + device[start:end].replace("time(nullptr)", "camera_now") + "\n}\n}",
           function(device, "int MachineObject::command_ipcam_check_timelapse_storage"),
           function(device, "int MachineObject::command_ipcam_delete_oldest_timelapse")]
start = device.rindex("        if (!key_field_only) {", 0, device.index('if (j.contains("camera"))', device.index("m_fan->command_handle_response")))
end = device.index("        if (!key_field_only)", start + 30)
chunks.append("void MachineObject::apply_camera_reply(const json& j, bool key_field_only) {\n"
              + device[start:end].replace("time(nullptr)", "camera_now") + "\n}")
definition_file = (core / "DevDefs.h").read_text()
chunks.insert(0, "\n".join(re.findall(r"^#define VIRTUAL_TRAY_(?:MAIN|DEPUTY)_ID[^\n]*", definition_file, re.M)))
chunks.insert(1, function(device, "std::string to_string_nozzle_diameter") + "\n"
              + function(device, "static wxString _generate_nozzle_id"))
fan = (core / "DevFan.cpp").read_text()
chunks.append(function(fan, "void Slic3r::DevFan::ParseV1_0"))
chunks.append(function(fan, "int Slic3r::DevFan::command_control_fan("))
chunks.append(function(fan, "int Slic3r::DevFan::command_control_fan_new("))
chunks.append(function(fan, "int Slic3r::DevFan::command_control_air_duct("))
chunks.append("namespace Slic3r::GUI {\n" + function(
    (reference / "Widgets/FanControl.cpp").read_text(), "void FanControlNew::command_control_fan()") + "\n}")
ams_switch = (core / "DevFilaAmsSettingCtrl.cpp").read_text()
start = ams_switch.index("int DevAmsSystemFirmwareSwitch::CrtlSwitchFirmware")
chunks.append(ams_switch[start:ams_switch.index("\n}", start)])
lamp_ctrl = (core / "DevLampCtrl.cpp").read_text()
lamp_ctrl = lamp_ctrl.replace('#include "slic3r/GUI/DeviceManager.hpp"', '#include "headless.hpp"')
(destination / "DevLampCtrl.cpp").write_text(lamp_ctrl)
control = (core / "DevCtrl.cpp").read_text()
start = control.index("int DevCtrl::command_select_extruder")
chunks.append(control[start:control.index("\n    }", start) + 6]
              .replace("DevCtrl::", "MachineObject::").replace("m_obj->", "this->"))
chunks.append(function(device, "std::string MachineObject::get_error_code_str"))
start = device.index('                    if (jj.contains("mc_print_stage"))')
end = device.index("DevStorage::ParseV1_0", start)
body = device[start:end]
chunks.append('void MachineObject::apply_print_fields(const json& j) { const json& jj = j.at("print");\n' + body + "\n}")

discovery = (core / "DevManager.cpp").read_text()
start = discovery.index('            std::string dev_name        = j["dev_name"]')
end = discovery.index("            MachineObject* obj;", start)
extract = discovery[start:end]
pa = extract.index("            // Passive discovery")
pb = extract.index('            if (connect_type == "farm")')
extract = extract[:pa] + extract[pb:]
chunks.append("json discovery(json j) {\n" + extract + """    return json{{"dev_name",dev_name},{"dev_id",dev_id},{"dev_ip",dev_ip},{"dev_type",printer_type_str},{"dev_signal",printer_signal},{"connect_type",connect_type},{"bind_state",bind_state},{"sec_link",sec_link},{"ssdp_version",ssdp_version},{"connection_name",connection_name}};
}
""")
(destination / "methods.inc").write_text("\n\n".join(chunks))
for name in ("DevBed", "DevHMS", "DevLamp", "DevStorage"):
    (destination / f"{name}.h").write_bytes((core / f"{name}.h").read_bytes())
    source = (core / f"{name}.cpp").read_text().replace('#include "slic3r/GUI/DeviceManager.hpp"', '#include "headless.hpp"')
    (destination / f"{name}.cpp").write_text(source)

mapping = (core / "DevMapping.cpp").read_text()
mapping = mapping[mapping.index("namespace Slic3r"):]
tray = (core / "DevFilaSystem.cpp").read_text()
color = (reference / "GuiColor.cpp").read_text()
convert = (reference.parent / "Utils/ColorSpaceConvert.cpp").read_text()
(destination / "DevMapping.h").write_bytes((core / "DevMapping.h").read_bytes())
color_methods = [
    "double PivotRGB", "double PivotXYZ", "void RGB2XYZ", "void XYZ2Lab",
    "void RGB2Lab", "float DeltaE76",
]
(destination / "Mapping.cpp").write_text(
    '#include "headless.hpp"\n#include "DevMapping.h"\n#include <cassert>\n#include <limits>\n'
    + "namespace Slic3r {\n"
    + "\n".join(function(convert, name) for name in color_methods)
    + "\nnamespace GUI {\n" + function(color, "float calc_color_distance(wxColour")
    + "\n}\n"
    + next(line for line in tray.splitlines() if line.startswith("static int _hex_digit_to_int"))
    + "\n" + function(tray, "wxColour DevAmsTray::decode_color")
    + "\n}\n"
    + mapping
)

calibration = (core / "DevCalib.cpp").read_text()
parser_start = calibration.index("static float string_to_float")
parser_end = calibration.index("void DevCalib::ParseCalibVersion", parser_start)
(destination / "Calibration.cpp").write_text(
    '#include "calibration.hpp"\n#include <algorithm>\n#include <cassert>\n#include "fast_float/fast_float.h"\n'
    + "namespace Slic3r {\nusing json = nlohmann::json;\n"
    + calibration[parser_start:parser_end]
    + function(calibration, "int DevCalib::RequestPAHistory") + "\n"
    + function(calibration, "void DevCalib::ResetPAHistory") + "\n"
    + function(calibration, "void DevCalib::ExtrusionCalibGetTableParse") + "\n"
    + function(calibration, "void DevCalib::ExtrusionCalibGetResultParse")
    + "\n"
    + function(calibration, "void DevCalib::FlowrateGetResultParse")
    + "\n}\n"
)

hms = (reference / "HMS.cpp").read_text()
(destination / "hms_lookup.inc").write_text("""
#include <boost/algorithm/string.hpp>
struct HMSQuery {
    std::map<std::string, json> m_hms_info_jsons;
    void init_hms_info(const std::string&) {}
    wxString _query_hms_msg(const std::string&, const std::string&, const std::string&);
    wxString _query_error_msg(const std::string&, const std::string&, const std::string&);
};
""" + function(hms, "wxString HMSQuery::_query_hms_msg") + "\n"
    + function(hms, "wxString HMSQuery::_query_error_msg"))

select = (reference / "SelectMachine.cpp").read_text()
(destination / "preflight.inc").write_text(
    function(select, "bool SelectMachineDialog::check_sdcard_for_timelpase").replace("MachineObject*", "PrintDevice*") + "\n"
    + function(select, "bool SelectMachineDialog::CheckErrorRackStatus").replace("MachineObject*", "PrintDevice*") + "\n"
    + function(select, "bool SelectMachineDialog::CheckErrorDynamicSwitchNozzle").replace("MachineObject*", "PrintDevice*")
    + "\nnamespace WarningReference {\n"
    + device[device.index("const std::unordered_set<std::string> g_stringing_prone_for_0_4"):
             device.index("} // namespace\n\nbool Slic3r::is_stringing_prone_filament")]
    + function(device, "bool Slic3r::is_stringing_prone_filament").replace("Slic3r::", "") + "\n"
    + function(select, "bool SelectMachineDialog::CheckWarningFilamentCrossExtruder").replace("MachineObject*", "PrintDevice*") + "\n"
    + function(select, "bool SelectMachineDialog::CheckWarningSmartNozzleBlobAuto")
        .replace("MachineObject*", "PrintDevice*").replace("Slic3r::", "")
    + "\n}\n"
)

networking = (reference.parent / "Utils/bambu_networking.hpp").read_text()
start = networking.index("struct PrintParams {")
record = networking[start:networking.index("\n};", start) + 3]
declarations = re.findall(r"^\s*(std::string|bool|int)\s+(\w+)\s*(?:\{[^}]*\}|=\s*[^;]+)?;", record, re.M)
members = "\n".join(f'    if (input.contains("{name}")) input.at("{name}").get_to(params.{name});' for _, name in declarations)
result = ",".join(f'{{"{name}",params.{name}}}' for _, name in declarations)
(destination / "job_params.inc").write_text(record + "\njson replay_job_params(const json& input) {\n"
    + "    PrintParams params{};\n" + members + "\n    return json{" + result + "};\n}\n")

blacklist = (core / "DevFilaBlackList.cpp").read_text()
(destination / "blacklist.inc").write_text("""
#include "DevFilaBlackList.h"
#define L(value) value
static std::string _get_filament_name_from_ams(int, int) { return {}; }
namespace Slic3r {
json DevFilaBlacklist::filaments_blacklist;
bool DevFilaBlacklist::load_filaments_blacklist_config() { return true; }
namespace GUI {
struct NoCloud {
    std::string from_orca_filament_id(std::string id) { return id; }
};
struct NoWindow {
    template<class Callback> void CallAfter(Callback callback) { callback(); }
    NoCloud* getAgent() { return nullptr; }
};
inline NoWindow wxGetApp() { return {}; }
}
""" + function(blacklist, "void check_filaments(") + "\n}\n")

upgrade = (core / "DevUpgrade.cpp").read_text()
upgrade_header = (core / "DevUpgrade.h").read_text()
definitions = (core / "DevDefs.h").read_text()
begin = definitions.index("enum class DevFirmwareUpgradeState")
enum = definitions[begin:definitions.index("\n};", begin) + 3]
util = (core / "DevUtil.h").read_text()
begin = util.index("class DevJsonValParser")
parser = util[begin:util.index("\n};", begin) + 3]
util_impl = (core / "DevUtil.cpp").read_text()
begin = util_impl.index("int DevUtil::get_flag_bits(std::string")
bits = util_impl[begin:util_impl.index("\n}", begin) + 2]
rack_header = (core / "DevNozzleRack.h").read_text()
begin = rack_header.index("    enum RackStatus")
rack_enums = rack_header[begin:rack_header.index("\npublic:", begin)]
rack = (core / "DevNozzleRack.cpp").read_text()
(destination / "upgrade.inc").write_text("""
#include "slic3r/GUI/DeviceCore/DevFirmware.h"
namespace Slic3r {
""" + enum + "\n" + parser + """
struct DevUtil {
    static int get_flag_bits(std::string, int, int = 1);
};
""" + bits + """
struct DevNozzleRack {
""" + rack_enums + """
    RackPos m_position = RACK_POS_UNKNOWN;
    RackStatus m_status = RACK_STATUS_UNKNOWN;
    RackCaliStatus m_cali_status = Rack_CALI_UNKNOWN;
    void ParseRackInfoV1_0(const json&);
};
""" + function(rack, "void DevNozzleRack::ParseRackInfoV1_0") + "\n}\n"
    + "\n".join(line for line in upgrade_header.splitlines() if not line.startswith("#include")) + "\n"
    + upgrade[upgrade.index("namespace Slic3r {"):].replace("_L(", "wxString("))

upgrade_ctrl = (core / "DevUpgradeCtrl.cpp").read_text()
with (destination / "upgrade.inc").open("a") as output:
    output.write("\nnamespace Slic3r {\n" + "\n".join(
        function(upgrade_ctrl, f"int DevUpgrade::{method}(")
        for method in ("CtrlUpgradeConfirm", "CtrlUpgradeConsistencyConfirm", "CtrlUpgradeModule")
    ) + "\n}\n")

ams_parser = (core / "DevFilaSystem.cpp").read_text()
ams_control = (core / "DevFilaSystemCtrl.cpp").read_text()
extruder = (core / "DevExtruderSystem.cpp").read_text()
(destination / "ams.inc").write_text(
    "namespace AmsReference {\n" + parser + "\n" + bits + "\n"
    + function(util_impl, "float DevUtil::string_to_float") + "\n"
    + "\n".join(function(ams_parser, signature) for signature in (
        "void DevAmsTray::UpdateColorFromStr", "bool DevAms::AmsIsDrying",
        "void DevFilaSystemParser::ParseV1_0", "static DevAms::AmsType ams_type_from_string",
        "void DevFilaSystemParser::ParseAgentFilament",
    )) + "\n"
    + ams_control.split("namespace Slic3r", 1)[1].lstrip().removeprefix("{")
    .rstrip().removesuffix("}") + "\n"
    + extruder[extruder.index("    std::unordered_map<int, bool> DevExtder::GetBackupStatus"):
               extruder.index("    DevExtderSystem::DevExtderSystem")] + "\n}\n"
)

rack_mapping = (core / "DevMappingNozzle.cpp").read_text()
rack_methods_begin = rack_mapping.index("int DevNozzleMappingCtrl::CtrlGetAutoNozzleMappingV0")
rack_methods_end = rack_mapping.index("wxString DevNozzleMappingCtrl::GetMappedNozzlePosStrByFilaId")
begin = util.index("static std::string s_get_diameter_str(float")
end = util.index("\n}", util.index("static std::string s_get_diameter_str(const")) + 2
recorder = (core.parents[2] / "libslic3r" / "MultiNozzleUtils.cpp").read_text()
flush = function(rack_mapping, "float DevNozzleMappingCtrl::GetFlushWeight").replace("Slic3r::", "")
(destination / "rack.inc").write_text("namespace RackReference {\n" + parser + "\n" + util[begin:end] + "\n" +
    rack_mapping[rack_methods_begin:rack_methods_end].replace("Slic3r::GUI::Plater", "GUI::Plater") + "\n" + flush + "\n" +
    "\n".join(function(recorder, signature).replace("NozzleStatusRecorder::", "MultiNozzleUtils::NozzleStatusRecorder::")
        for signature in ("int NozzleStatusRecorder::get_filament_in_nozzle", "void NozzleStatusRecorder::set_nozzle_status"))
    + "\n}\n")

track_switch = (core / "DevFilaSwitch.cpp").read_text()
with (destination / "ams.inc").open("a") as out:
    out.write("\nnamespace AmsReference {\n" + function(util_impl, "int DevUtil::get_flag_bits(int num") + "\n" +
              "\n".join(function(track_switch, name) for name in (
                  "void DevFilaSwitch::Reset", "bool DevFilaSwitch::IsReady", "void DevFilaSwitch::ParseFilaSwitchInfo"
              )) + "\n}\n")

axis = (core / "DevAxis.cpp").read_text()
axis_ctrl = (core / "DevAxisCtrl.cpp").read_text()
axis_header = (core / "DevAxis.h").read_text()
begin = axis_header.index("class DevAxis\n")
end = axis_header.index("};", begin) + 2
axis_methods = (axis_header[begin:end], *(function(axis, sig) for sig in (
    "void DevAxis::ParseAxis", "bool DevAxis::IsArchCoreXY",
)), *(function(axis_ctrl, sig) for sig in (
    "int DevAxis::Ctrl_GoHome", "int DevAxis::Ctrl_Axis",
)))
(destination / "axis.inc").write_text("""
namespace AxisReference {
enum class PrinterArch { ARCH_CORE_XY, OTHER };
struct MachineObject {
    static inline int m_sequence_id;
    bool printing{}, core_xy{};
    json sent = json::array();
    bool is_in_printing() const { return printing; }
    PrinterArch get_printer_arch() const { return core_xy ? PrinterArch::ARCH_CORE_XY : PrinterArch::OTHER; }
    int publish_json(const json& value) { sent.push_back(value.dump()); return 0; }
    int publish_gcode(std::string gcode_str);
};
struct DevUtil {
    static int get_flag_bits(const std::string& bits, int bit) {
        return int((std::stoull(bits,nullptr,16) >> bit) & 1);
    }
};
struct DevJsonValParser {
    template <class T> static void ParseVal(const json& root, const std::string& key,T& output) {
        if (root.contains(key)) root.at(key).get_to(output);
    }
};
""" + "\n".join(axis_methods) + "\n" + function(device, "int MachineObject::publish_gcode") + """
json replay_axis(const json& input) {
    MachineObject printer;
    MachineObject::m_sequence_id = input["sequence"];
    printer.core_xy = input["core_xy"];
    printer.printing = input["printing"];
    auto axis = DevAxis::Create(&printer);
    json steps = json::array();
    for (const auto& step : input["reports"]) {
        axis->ParseAxis(step);
        axis->Ctrl_GoHome();
        const auto& move = input["move"];
        int result = axis->Ctrl_Axis(move[0],move[1],move[2],move[3]);
        steps.push_back({{"home",{axis->IsAxisAtHomeX(),axis->IsAxisAtHomeY(),axis->IsAxisAtHomeZ()}},
                         {"sent_move",result == 0}});
    }
    return {{"steps",steps},{"sent",printer.sent}};
}
}
""")

# Print-option controls and bitfields use the pinned methods with a minimal owner.
options = (core / "DevPrintOptions.cpp").read_text()
options_commands = (
    "command_xcam_control(std", "command_set_printing_option", "command_set_prompt_sound",
    "command_set_filament_tangle_detect", "command_set_purify_air_at_print_end",
    "command_set_snapshot_control", "command_smart_nozzle_blob_detect_mode",
    "command_set_against_continued_heating_mode",
)
option_methods = [function(options, "int DevPrintOptions::" + name) for name in options_commands]
option_methods.extend(function(device, "void MachineObject::" + name) for name in
                      ("command_set_door_open_check", "command_set_save_remote_print_file_to_storage"))
option_methods += [function(device, "uint32_t MachineObject::get_flag_bits_no_border")]
for idx in range(len(options_commands), len(option_methods)):
    option_methods[idx] = option_methods[idx].replace("Slic3r::MachineObject::", "MachineObject::")
option_methods.extend(function(options, "void DevPrintOptionsParser::" + name) for name in
                      ("Parse(", "ParseDetectionV2_0", "ParseDetectionV2_1"))
(destination / "print_dialog.inc").write_text("\n".join(option_methods))
dry = (reference / "AMSDryControl.cpp").read_text()
ams_header = (core / "DevFilaSystem.h").read_text()
(destination / "dry_dialog.inc").write_text("\n".join([
    function(dry, "wxString get_cannot_reason_text"),
    function(dry, "wxString organize_cannot_reasons_text"),
    function(dry, "bool AMSDryCtrWin::is_dry_ctr_idle(DevAms*"),
    function((core / "DevFilaSystem.cpp").read_text(), "bool DevAms::IsSupportRemoteDry"),
]))
reason_enum = re.search(r"enum class CannotDryReason : int\s*\{.*?\};", ams_header, re.S)[0]
ams = destination / "ams.hpp"
ams.write_text(ams.read_text().replace("enum class CannotDryReason : int {};", reason_enum))
skip = (reference / "PartSkipDialog.cpp").read_text()
controls = function(skip, "void PartSkipDialog::UpdateApplyButtonStatus")
controls = re.sub(r"^\s*m_apply_btn->SetStyle\([^\n]+\n", "\n", controls, flags=re.M)
apply = function(skip, "void PartSkipDialog::OnApplyDialog")
apply_body = apply[apply.index("    m_partskip_ids.clear();"):apply.index("    PartSkipConfirmDialog confirm_dialog")]
send_body = apply[apply.index("            if (all_skipped) {", apply.index("if (confirm_dialog.ShowModal")):apply.index("            EndModal")]
(destination / "skip_dialog.inc").write_text(controls + "\nvoid PartSkipDialog::apply() {\n"
    + "if (!m_enable_apply_btn) return;\n" + apply_body + send_body + "}\n"
    + function(skip, "bool PartSkipDialog::IsAllCanceled"))
