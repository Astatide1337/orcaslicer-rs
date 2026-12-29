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
    "command_set_nozzle_new", "command_refresh_nozzle", "command_set_chamber",
    "command_ams_filament_settings", "command_ams_drying_stop", "command_get_pa_calibration_tab",
    "command_get_version", "command_get_access_code", "update_print_progress",
    "get_flag_bits(int", "command_set_printing_speed", "command_ipcam_record",
    "command_ipcam_timelapse", "command_ipcam_resolution_set",
)
chunks = [function(device, re.search(r"^(?:int|void) MachineObject::" + re.escape(name), device, re.M)[0])
          for name in names]
definition_file = (core / "DevDefs.h").read_text()
chunks.insert(0, "\n".join(re.findall(r"^#define VIRTUAL_TRAY_(?:MAIN|DEPUTY)_ID[^\n]*", definition_file, re.M)))
chunks.insert(1, function(device, "std::string to_string_nozzle_diameter") + "\n"
              + function(device, "static wxString _generate_nozzle_id"))
fan = (core / "DevFan.cpp").read_text()
chunks.append(function(fan, "void Slic3r::DevFan::ParseV1_0"))
chunks.append(function(fan, "int Slic3r::DevFan::command_control_fan("))
chunks.append(function(fan, "int Slic3r::DevFan::command_control_fan_new("))
lamp_ctrl = (core / "DevLampCtrl.cpp").read_text()
lamp_ctrl = lamp_ctrl.replace('#include "slic3r/GUI/DeviceManager.hpp"', '#include "headless.hpp"')
(destination / "DevLampCtrl.cpp").write_text(lamp_ctrl)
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
    + function(select, "bool SelectMachineDialog::CheckErrorRackStatus").replace("MachineObject*", "PrintDevice*")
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
    + upgrade[upgrade.index("namespace Slic3r {"):])

upgrade_ctrl = (core / "DevUpgradeCtrl.cpp").read_text()
with (destination / "upgrade.inc").open("a") as output:
    output.write("\nnamespace Slic3r {\n" + "\n".join(
        function(upgrade_ctrl, f"int DevUpgrade::{method}(")
        for method in ("CtrlUpgradeConfirm", "CtrlUpgradeConsistencyConfirm", "CtrlUpgradeModule")
    ) + "\n}\n")
