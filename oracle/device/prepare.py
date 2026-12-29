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
    "command_get_version", "command_get_access_code", "update_print_progress",
    "get_flag_bits(int", "command_set_printing_speed", "command_ipcam_record",
    "command_ipcam_timelapse", "command_ipcam_resolution_set",
)
chunks = [function(device, re.search(r"^(?:int|void) MachineObject::" + re.escape(name), device, re.M)[0])
          for name in names]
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
for name in ("DevBed", "DevHMS", "DevLamp"):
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
    + function(calibration, "void DevCalib::ExtrusionCalibGetResultParse")
    + "\n"
    + function(calibration, "void DevCalib::FlowrateGetResultParse")
    + "\n}\n"
)
