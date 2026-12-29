// Headless differential runner for pinned upstream method bodies and DeviceCore units.
#include "headless.hpp"
#include "DevBed.h"
#include "DevHMS.h"
#include "DevLamp.h"
#include "DevMapping.h"
#include <iostream>

using namespace Slic3r;
#include "methods.inc"

json map_filaments(MachineObject& device, const json& input)
{
    const std::map<std::string, DevAms::AmsType> stations{
        {"Ams", DevAms::AMS}, {"AmsLite", DevAms::AMS_LITE}, {"AmsLiteMixed", DevAms::AMS_LITE_MIXED},
        {"N3f", DevAms::N3F}, {"N3s", DevAms::N3S}, {"External", DevAms::EXT_SPOOL}
    };
    std::vector<DevAmsTray> trays;
    trays.reserve(input["trays"].size());
    for (const auto& source : input["trays"]) {
        auto& tray = trays.emplace_back();
        tray.color = source["color"];
        tray.material = source["filament"]["material"];
        tray.setting_id = source["filament"]["filament_id"];
        tray.ctype = source["ctype"];
        tray.cols = source["colors"].get<std::vector<std::string>>();
        tray.is_exists = source["loaded"];
        tray.ready = source["ready"];
        const auto type = stations.at(source["station"]);
        const auto ams_id = std::to_string(source["ams"].get<int>());
        if (type == DevAms::EXT_SPOOL) {
            tray.id = ams_id;
            device.vt_slot.push_back(tray);
        } else {
            tray.id = std::to_string(source["slot"].get<int>());
            auto& ams = device.filament_system.ams[ams_id];
            if (!ams) ams = std::make_shared<DevAms>();
            ams->id = ams_id;
            ams->type = type;
            for (int i = 0; i < 2; ++i)
                if (source["extruders"][i].get<bool>())
                    ams->extruders.insert(i);
            ams->trays.emplace(tray.id, &tray);
        }
    }
    std::vector<FilamentInfo> filaments, result;
    for (const auto& item : input["sliced"]) {
        auto& filament = filaments.emplace_back();
        filament.id = item["id"];
        filament.type = item["material"];
        filament.filament_id = item["filament_id"];
        const auto& c = item["rgba"];
        auto color = wxColour(c[0].get<unsigned char>(), c[1].get<unsigned char>(), c[2].get<unsigned char>(), c[3].get<unsigned char>()).GetAsString(wxC2S_HTML_SYNTAX).ToUTF8();
        filament.color = color.data();
    }
    const auto& options = input["options"];
    std::vector<bool> flags{options["ams"][1], options["ams"][0], options["external"][1], options["external"][0]};
    const int mapped = DevMappingUtil::ams_filament_mapping(&device, filaments, result, flags, {}, options["prefer_ams"]);
    json assignments = json::array();
    for (const auto& row : result)
        assignments.push_back({{"id",row.id},{"tray_id",row.tray_id},{"ams_id",row.ams_id},
                               {"slot_id",row.slot_id},{"material",row.type},{"filament_id",row.filament_id},
                               {"color",row.color},{"ctype",row.ctype},{"colors",row.colors},{"distance",row.distance}});
    return {mapped, assignments};
}

json replay(const json& input)
{
    MachineObject device;
    MachineObject::m_sequence_id = input.value("sequence", 0);
    DevBed bed(&device);
    DevFan fan;
    DevLamp lamp(&device);
    DevHMS hms(&device);
    json states = json::array();
    for (const auto& report : input["messages"]) {
        const auto& print = report.at("print");
        if (print.value("command", "") == "push_status") {
            if (print.contains("mc_percent"))
                device.update_print_progress(print["mc_percent"]);
            DevBed::ParseV1_0(print, &bed);
            if (print.contains("device"))
                DevBed::ParseV2_0(print["device"], &bed);
            fan.ParseV1_0(print);
            if (print.contains("hms"))
                hms.ParseHMSItems(print["hms"]);
            if (print.contains("lights_report")) {
                for (const auto& item : print["lights_report"])
                    if (item.at("node") == "chamber_light")
                        lamp.SetChamberLight(item.at("mode").get<std::string>());
            }
            if (print.contains("job_attr"))
                device.jobState_ = device.get_flag_bits(print["job_attr"], 4, 4);
        }
        json errors = json::array();
        for (const auto& item : hms.GetHMSItems())
            errors.push_back({{"level", item.get_level()}, {"long_code", item.get_long_error_code()}});
        states.push_back({
            {"progress", device.mc_print_percent}, {"bed", {bed.GetBedTemp(), bed.GetBedTempTarget()}},
            {"fans", {fan.cooling_fan_speed, fan.big_fan1_speed, fan.big_fan2_speed, fan.heatbreak_fan_speed}},
            {"chamber_light_on", lamp.IsChamberLightOn()}, {"hms", errors}, {"job_state", device.jobState_},
        });
    }
    for (const auto& command : input["commands"]) {
        const auto name = command.at(0).get<std::string>();
        if (name == "pause") device.command_task_pause();
        else if (name == "resume") device.command_task_resume();
        else if (name == "stop") device.command_task_abort();
        else if (name == "cancel") device.command_task_cancel(command.at(1));
        else if (name == "skip") device.command_task_partskip(command.at(1).get<std::vector<int>>());
        else if (name == "buzzer") device.command_stop_buzzer();
        else if (name == "nozzle") device.command_set_nozzle_new(command.at(1), command.at(2));
        else if (name == "refresh") device.command_refresh_nozzle();
        else if (name == "chamber") device.command_set_chamber(command.at(1));
        else if (name == "speed") device.command_set_printing_speed(command.at(1));
        else if (name == "record") device.command_ipcam_record(command.at(1));
        else if (name == "timelapse") device.command_ipcam_timelapse(command.at(1));
        else if (name == "resolution") device.command_ipcam_resolution_set(command.at(1));
        else if (name == "version") device.command_get_version(true);
        else if (name == "access") device.command_get_access_code();
        else throw std::runtime_error("Unknown command");
    }
    return {{"states", states}, {"commands", device.sent}, {"discovery", discovery(input["discovery"])},
            {"mapping", input.contains("mapping") ? map_filaments(device, input["mapping"]) : json() }};
}

int main()
{
    boost::log::core::get()->set_logging_enabled(false);
    std::string line;
    while (std::getline(std::cin, line))
        std::cout << replay(json::parse(line)).dump() << '\n';
}
