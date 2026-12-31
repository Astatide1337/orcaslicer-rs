// Headless differential runner for pinned upstream method bodies and DeviceCore units.
#include "headless.hpp"
#include "DevBed.h"
#include "DevHMS.h"
#include "DevLamp.h"
#include "DevMapping.h"
#include "calibration.hpp"
#include "slic3r/Utils/json_diff.hpp"
#include "libslic3r/Utils.hpp"
#include "libslic3r/LocalesUtils.hpp"
#include <iostream>

using namespace Slic3r;
#include "methods.inc"
#include "hms_lookup.inc"
#include "DevStorage.h"
#include "preflight.hpp"
#include "preflight.inc"
#include "job_params.inc"
#include "blacklist.inc"
#include "upgrade.inc"
#include "ams.hpp"
#include "ams.inc"
#include "ams_replay.inc"
#include "rack.hpp"
#include "rack.inc"
#include "rack_replay.inc"
#include "axis.inc"
#include "dialogs.hpp"
#include <fstream>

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
        auto color = wxString::Format("#%02X%02X%02X", c[0].get<int>(), c[1].get<int>(), c[2].get<int>());
        filament.color = color.ToStdString();
        const wxColour parsed(filament.color);
        if (!parsed.IsOk() || parsed.Alpha() != c[3].get<int>() || parsed.Red() != c[0].get<int>())
            throw std::runtime_error("wxColour parsing does not match the mapping fixture");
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

json pressure_state(const std::vector<PACalibResult>& rows)
{
    json pa = json::array();
    for (const auto& row : rows) {
        std::string kind = "Standard";
        if (row.nozzle_volume_type == NozzleVolumeType::nvtHighFlow) kind = "HighFlow";
        if (row.nozzle_volume_type == NozzleVolumeType::nvtTPUHighFlow) kind = "TpuHighFlow";
        if (row.nozzle_volume_type == NozzleVolumeType::nvtE3DHighFlow) kind = "E3dHighFlow";
        pa.push_back({{"extruder_id",row.extruder_id},{"nozzle_flow",kind},{"tray_id",row.tray_id},
                      {"ams_id",row.ams_id},{"slot_id",row.slot_id},{"cali_idx",row.cali_idx},
                      {"nozzle_pos",row.nozzle_pos_id},{"nozzle_diameter",row.nozzle_diameter},
                      {"nozzle_sn",row.nozzle_sn},{"filament_id",row.filament_id},{"setting_id",row.setting_id},
                      {"name",row.name},{"k_value",row.k_value},{"n_coef",row.n_coef},{"confidence",row.confidence}});
    }
    return pa;
}

json calibration_state(const DevCalib& cali)
{
    json flow = json::array();
    for (const auto& row : cali.m_flow_ratio_results)
        flow.push_back({{"tray_id",row.tray_id},{"nozzle_diameter",row.nozzle_diameter},
                        {"filament_id",row.filament_id},{"setting_id",row.setting_id},
                        {"flow_ratio",row.flow_ratio},{"confidence",row.confidence}});
    return {{"pa_result",pressure_state(cali.m_pa_calib_results)},{"pa_finished",cali.m_pa_results_status == CalibStatus::FINISHED},
            {"flow_result",flow},{"flow_finished",cali.m_flow_results_status == CalibStatus::FINISHED}};
}

json replay(const json& input)
{
    if (input.contains("print_dialog")) return PrintDialogReference::replay(input["print_dialog"]);
    if (input.contains("skip_dialog")) return SkipDialogReference::replay(input["skip_dialog"]);
    if (input.contains("dry_dialog")) return AmsReference::replay_dry_dialog(input["dry_dialog"]);
    if (input.contains("calibration_commands")) {
        MachineObject printer;
        MachineObject::m_sequence_id = input["sequence"];
        const NozzleVolumeType flows[] = {NozzleVolumeType::nvtStandard, NozzleVolumeType::nvtHighFlow,
            NozzleVolumeType::nvtTPUHighFlow, NozzleVolumeType::nvtE3DHighFlow};
        X1CCalibInfos data;
        std::vector<PACalibResult> values;
        std::vector<PACalibIndexInfo> callbacks;
        for (const auto& fila : input["calibration_commands"]) {
            X1CCalibInfos::X1CCalibInfo item;
            item.extruder_id = fila["extruder"];
            item.tray_id = fila["tray"];
            item.ams_id = fila["ams"];
            item.slot_id = fila["slot"];
            item.bed_temp = fila["bed"];
            item.nozzle_temp = fila["temp"];
            item.nozzle_diameter = fila["diameter"];
            item.nozzle_volume_type = flows[fila["flow"].get<int>()];
            item.filament_id = fila["filament"];
            item.setting_id = fila["setting"];
            item.max_volumetric_speed = fila["speed"];
            item.flow_rate = fila["ratio"];
            data.calib_datas.push_back(item);
            PACalibResult value;
            value.extruder_id = item.extruder_id;
            value.tray_id = item.tray_id;
            value.ams_id = item.ams_id;
            value.slot_id = item.slot_id;
            value.nozzle_volume_type = item.nozzle_volume_type;
            value.nozzle_diameter = item.nozzle_diameter;
            value.filament_id = item.filament_id;
            value.setting_id = item.setting_id;
            value.name = fila["name"];
            value.cali_idx = fila["index"];
            value.k_value = fila["k"];
            value.n_coef = fila["n"];
            value.nozzle_pos_id = fila["pos"];
            value.nozzle_sn = fila["sn"];
            values.push_back(value);
            PACalibIndexInfo callback;
            callback.extruder_id = value.extruder_id;
            callback.tray_id = value.tray_id;
            callback.ams_id = value.ams_id;
            callback.slot_id = value.slot_id;
            callback.nozzle_volume_type = value.nozzle_volume_type;
            callback.nozzle_diameter = value.nozzle_diameter;
            callback.filament_id = value.filament_id;
            callback.cali_idx = value.cali_idx;
            callback.nozzle_pos_id = value.nozzle_pos_id;
            callback.nozzle_sn = value.nozzle_sn;
            callbacks.push_back(callback);
        }
        printer.command_start_pa_calibration(data,input["mode"]);
        printer.command_start_flow_ratio_calibration(data);
        printer.command_set_pa_calibration(values,input["auto"]);
        for (const auto& fila : callbacks) {
            printer.command_delete_pa_calibration(fila);
            printer.commnad_select_pa_calibration(fila);
            printer.command_get_pa_calibration_result(fila.nozzle_diameter);
            printer.command_get_flow_ratio_calibration_result(fila.nozzle_diameter);
        }
        return printer.sent;
    }
    if (input.contains("axis_move")) return AxisReference::replay_axis(input["axis_move"]);
    if (input.contains("filament_advisories")) {
        const auto& args = input["filament_advisories"];
        WarningReference::PrintDevice printer;
        WarningReference::PresetBundle presets;
        WarningReference::SelectMachineDialog dialog;
        printer.ext.count = args["extruders"];
        if (args["detect"].is_array())
            printer.opts.detection = WarningReference::PrintDevice::Detection{args["detect"][0],args["detect"][1]};
        presets.diameters.values = args["diameters"].get<std::vector<double>>();
        WarningReference::GUI::wxGetApp().preset_bundle = &presets;
        dialog.m_print_type = args["normal"] == true ? WarningReference::PrintFromType::FROM_NORMAL : WarningReference::PrintFromType::FROM_SD_CARD;
        for (const auto& mapped : args["mapped"]) {
            int id = dialog.mapped.size();
            dialog.m_ams_mapping_result.push_back({id,""});
            dialog.mapped.emplace_back();
            for (const auto& nozzle : mapped)
                dialog.mapped.back().push_back({0,{nozzle.is_null() ? std::nullopt : std::optional<int>(nozzle.get<int>())}});
        }
        for (const auto& id : args["filaments"])
            dialog.m_filaments.push_back({0,id});
        return {!dialog.CheckWarningFilamentCrossExtruder(&printer),!dialog.CheckWarningSmartNozzleBlobAuto(&printer)};
    }
    if (input.contains("track_gate")) {
        auto flags = input["track_gate"].get<std::vector<bool>>();
        PrintDevice printer;
        SelectMachineDialog check;
        printer.is_support_check_track_switch_match_slice_printer = flags[0];
        check.sliced_with_switch = flags[1];
        printer.track.installed = flags[2];
        printer.track.ready = flags[3];
        check.dynamic_map = flags[4];
        bool allow = check.CheckErrorDynamicSwitchNozzle(&printer);
        return {allow,check.messages};
    }
    if (input.contains("camera_steps")) {
        MachineObject printer;
        MachineObject::m_sequence_id = input.value("sequence", 0);
        json states = json::array();
        for (const auto& step : input["camera_steps"]) {
            printer.camera_now = step["time"];
            if (step.contains("record")) printer.command_ipcam_record(step["record"]);
            if (step.contains("timelapse")) printer.command_ipcam_timelapse(step["timelapse"]);
            if (step.contains("resolution")) printer.command_ipcam_resolution_set(step["resolution"]);
            if (step.contains("check")) printer.command_ipcam_check_timelapse_storage(step["check"][0],step["check"][1]);
            if (step.contains("delete")) printer.command_ipcam_delete_oldest_timelapse(step["delete"][0],step["delete"][1]);
            if (step.contains("print")) printer.apply_camera_report(step["print"], false);
            printer.apply_camera_reply(step, false);
            json space;
            if (printer.timelapse_storage_check_done) space = {
                printer.timelapse_storage_check_result,printer.timelapse_storage_is_enough,printer.timelapse_storage_file_count};
            states.push_back({{"present",printer.has_ipcam},{"recording",printer.camera_recording_when_printing},
                {"timelapse",printer.camera_timelapse},{"resolution",printer.camera_resolution},
                {"resolutions",printer.camera_resolution_supported},{"local_liveview",printer.liveview_local},
                {"remote_liveview",printer.liveview_remote},{"local_file",printer.file_local},{"remote_file",printer.file_remote},
                {"model_download",printer.file_model_download},{"virtual_camera",printer.virtual_camera},
                {"rtsp_url",printer.local_rtsp_url},{"stream_url",printer.webcam_stream_url},{"tutk_state",printer.tutk_state},
                {"timelapse_storage",space},{"recording_hold_start",printer.camera_recording_ctl_start == 0 ? json() : json(printer.camera_recording_ctl_start)},
                {"resolution_hold",printer.camera_resolution_hold_count},{"timelapse_hold",printer.camera_timelapse_hold_count}});
        }
        return {{"states",states},{"commands",printer.sent}};
    }
    if (input.contains("ams_reports")) return replay_ams(input);
    if (input.contains("rack_mapping")) return replay_rack(input["rack_mapping"]);
    if (input.contains("pa_history")) {
        MachineObject printer;
        MachineObject::m_sequence_id = input.value("sequence", 0);
        DevCalib calibration;
        calibration.printer = &printer;
        json results = json::array();
        for (const auto& step : input["pa_history"]) {
            if (step.contains("query")) {
                const auto& q = step["query"];
                PACalibExtruderInfo query;
                query.nozzle_diameter = q["diameter"];
                query.filament_id = q["filament"];
                query.use_extruder_id = q.contains("extruder");
                query.extruder_id = q.value("extruder", 0);
                query.use_nozzle_volume_type = q.contains("flow");
                const NozzleVolumeType types[] = {NozzleVolumeType::nvtStandard, NozzleVolumeType::nvtHighFlow,
                    NozzleVolumeType::nvtTPUHighFlow, NozzleVolumeType::nvtE3DHighFlow};
                query.nozzle_volume_type = types[q.value("flow", 0)];
                query.nozzle_pos_id = q.value("position", -1);
                query.nozzle_sn = q.value("serial", "");
                calibration.RequestPAHistory(query);
            } else if (step.contains("reset")) {
                calibration.ResetPAHistory();
            } else {
                calibration.ExtrusionCalibGetTableParse(step);
            }
            const char* statuses[] = {"Idle", "Requested", "Waiting", "Finished"};
            results.push_back({statuses[static_cast<int>(calibration.GetPAHistoryStatus())],
                               pressure_state(calibration.m_pa_calib_tab)});
        }
        return {{"results",results},{"commands",printer.sent}};
    }
    if (input.contains("upgrade")) {
        MachineObject printer;
        printer.lan_mode = input.value("lan", false);
        auto state = DevUpgrade::Create(&printer);
        DevNozzleRack rack;
        json output = json::array();
        for (const auto& step : input["upgrade"]) {
            const auto count = printer.sent.size();
            state->ParseUpgrade_V1_0(step);
            if (step.contains("holder")) rack.ParseRackInfoV1_0(step["holder"]);
            json versions = json::object();
            for (const auto& [name, version] : state->GetNewVersionList())
                versions[name] = {version.sw_ver, version.sw_new_ver};
            output.push_back({
                {"display",static_cast<int>(state->GetUpgradeState())},{"status",state->GetUpgradeStatusStr()},
                {"progress",state->GetUpgradeProgressStr()},{"message",state->GetUpgradeMessageStr()},
                {"module",state->GetUpgradeModuleStr()},{"ota",state->GetOtaNewVersion()},
                {"consistency",state->IsUpgradeConsistencyRequest()},{"force",state->IsUpgradeForceUpgrade()},
                {"versions",versions},{"refresh",printer.sent.size() > count},
                {"rack",{rack.m_status,rack.m_position,rack.m_cali_status}},
            });
            if (input.value("upgrade_metrics",false)) {
                output.back()["metrics"] = {state->GetUpgradeProgressInt(), std::string(state->GetUpgradeErrCodeStr().ToUTF8()),
                    state->IsUpgrading(),state->IsUpgradeAvaliable()};
            }
        }
        return output;
    }
    if (input.contains("filament_check")) {
        if (DevFilaBlacklist::filaments_blacklist.is_null()) {
            std::ifstream file("resources/printers/filaments_blacklist.json");
            file >> DevFilaBlacklist::filaments_blacklist;
        }
        const auto& data = input["filament_check"];
        DevFilaBlacklist::CheckFilamentInfo info;
        info.model_id = data.value("model_id", "");
        info.fila_id = data.value("fila_id", "");
        info.fila_type = data.value("fila_type", "");
        info.fila_name = data.value("fila_name", "");
        info.fila_vendor = data.value("fila_vendor", "");
        info.calib_mode = data.value("calib_mode", "");
        info.has_filament_switch = data.value("has_filament_switch", false);
        info.ams_id = data.value("ams_id", 0);
        info.slot_id = data.value("slot_id", 0);
        if (data.contains("extruder_id")) info.extruder_id = data["extruder_id"].get<int>();
        if (data.contains("nozzle_flow")) info.nozzle_flow = data["nozzle_flow"].get<std::string>();
        if (data.contains("nozzle_diameter")) info.nozzle_diameter = data["nozzle_diameter"].get<float>();
        if (data.contains("used_for_print_support")) info.used_for_print_support = data["used_for_print_support"].get<bool>();
        if (data.contains("used_for_print_object")) info.used_for_print_object = data["used_for_print_object"].get<bool>();
        DevFilaBlacklist::CheckResult matched;
        if (info.ams_id >= 0 && info.slot_id >= 0) check_filaments(info, matched);
        if (input.value("demote", false)) {
            const auto items = matched.get_items_by_action("prohibition");
            if (!items.empty()) {
                for (const auto& item : items) matched.action_items["warning"].push_back(item);
                matched.action_items.erase("prohibition");
            }
        }
        json output = json::object();
        for (const auto& [action, items] : matched.action_items) {
            for (const auto& item : items) {
                const auto message = item.info_msg.ToUTF8();
                const auto wiki = item.wiki_url.ToUTF8();
                output[action].push_back({{"action",item.action},{"message",message ? message.data() : ""},
                                          {"wiki_url",wiki ? wiki.data() : ""}});
            }
        }
        return output;
    }
    if (input.contains("job_params")) return replay_job_params(input["job_params"]);
    if (input.contains("preflight")) {
        PrintDevice printer;
        SelectMachineDialog ui;
        json output = json::array();
        for (const auto& step : input["preflight"]) {
            DevStorage::ParseV1_0(step["status"], &printer.storage);
            printer.rack.count = step["count"];
            printer.rack.supported = step["supported"];
            printer.m_has_timelapse_kit = step["kit"];
            printer.is_support_internal_timelapse = step["internal"];
            ui.checkbox.shown = step["visible"];
            ui.checkbox.enabled = step["enabled"];
            output.push_back({
                {"card", printer.storage.get_sdcard_state() == DevStorage::HAS_SDCARD_NORMAL},
                {"internal_low", printer.storage.is_timelapse_storage_low("internal")},
                {"external_low", printer.storage.is_timelapse_storage_low("external")},
                {"sdcard_block", ui.check_sdcard_for_timelpase(&printer)},
                {"rack_allows", ui.CheckErrorRackStatus(&printer)},
            });
        }
        return output;
    }
    if (input.contains("catalog")) {
        HMSQuery query;
        query.m_hms_info_jsons["mock"] = input["catalog"];
        json results = json::array();
        for (const auto& entry : input["queries"]) {
            const std::string locale = entry[1];
            const std::string code = entry[2];
            const auto result = entry[0] == "hms" ? query._query_hms_msg("mock", code, locale)
                                                    : query._query_error_msg("mock", code, locale);
            const auto utf8 = result.ToUTF8();
            results.push_back(utf8.data() ? std::string(utf8.data(), utf8.length()) : std::string());
        }
        return results;
    }
    MachineObject device;
    MachineObject::m_sequence_id = input.value("sequence", 0);
    DevBed bed(&device);
    DevCalib calibration;
    DevFan fan{&device};
    DevLamp lamp(&device);
    DevHMS hms(&device);
    json states = json::array();
    json_diff decoder;
    if (input.contains("model"))
        decoder.load_compatible_settings(input["model"], input["firmware"]);
    for (auto report : input["messages"]) {
        bool apply = true;
        if (report.at("print").value("command", "") == "push_status") {
            if (report["print"].value("msg", 0) == 0)
                decoder.diff2all_base_reset(report);
            else if (report["print"]["msg"] == 1) {
                json restored;
                apply = decoder.diff2all(report, restored) == 0;
                if (apply)
                    report = std::move(restored);
            }
        }
        const auto& print = report.at("print");
        if (apply && print.value("command", "") == "push_status") {
            device.apply_print_fields(report);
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
        if (print.value("command", "") == "extrusion_cali_get_result")
            calibration.ExtrusionCalibGetResultParse(print);
        else if (print.value("command", "") == "flowrate_get_result")
            calibration.FlowrateGetResultParse(print);
        json errors = json::array();
        for (const auto& item : hms.GetHMSItems())
            errors.push_back({{"level", item.get_level()}, {"long_code", item.get_long_error_code()}});
        states.push_back({
            {"progress", device.mc_print_percent}, {"bed", {bed.GetBedTemp(), bed.GetBedTempTarget()}},
            {"fans", {fan.cooling_fan_speed, fan.big_fan1_speed, fan.big_fan2_speed, fan.heatbreak_fan_speed}},
            {"chamber_light_on", lamp.IsChamberLightOn()}, {"hms", errors}, {"job_state", device.jobState_},
            {"stage", device.mc_print_stage}, {"remaining_seconds", device.mc_left_time},
            {"print_error", device.print_error}, {"mc_print_error_code", device.mc_print_error_code},
            {"error_snapshot", device.m_print_error_img_id}, {"error_text_code", device.get_error_code_str(device.print_error)},
            {"calibration",calibration_state(calibration)},
        });
    }
    device.fan_for_controls = &fan;
    const auto upgrade = DevUpgrade::Create(&device);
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
        else if (name == "select_extruder") device.command_select_extruder(command.at(1));
        else if (name == "chamber") device.command_set_chamber(command.at(1));
        else if (name == "speed") device.command_set_printing_speed(command.at(1));
        else if (name == "record") device.command_ipcam_record(command.at(1));
        else if (name == "timelapse") device.command_ipcam_timelapse(command.at(1));
        else if (name == "resolution") device.command_ipcam_resolution_set(command.at(1));
        else if (name == "fan_step") {
            device.is_enable_np = !command.at(3).get<bool>();
            GUI::FanControlNew{&device, command.at(1), command.at(2)}.command_control_fan();
        }
        else if (name == "air_duct") fan.command_control_air_duct(command.at(1), command.at(2), {});
        else if (name == "ams_read") device.command_ams_user_settings(command.at(1), command.at(2), command.at(3));
        else if (name == "ams_type") {
            DevAmsSystemFirmwareSwitch::Owner owner{&device};
            DevAmsSystemFirmwareSwitch{&owner, {}, {}}.CrtlSwitchFirmware(command.at(1));
        }
        else if (name == "ams_refill") device.command_ams_switch_filament(command.at(1));
        else if (name == "ams_air_print") device.command_ams_air_print_detect(command.at(1));
        else if (name == "extrusion_start")
            device.command_start_extrusion_cali(command.at(1), command.at(2), command.at(3), command.at(4), "");
        else if (name == "extrusion_stop") {
            device.in_extrusion_cali = command.at(1);
            device.command_stop_extrusion_cali();
        }
        else if (name == "extrusion_save")
            device.command_extrusion_cali_set(command.at(1), "", "", command.at(5), 1.4f,
                                             command.at(3), command.at(2), command.at(4));
        else if (name == "fan") {
            if (command.at(3).get<bool>()) fan.command_control_fan(command.at(1), command.at(2));
            else fan.command_control_fan_new(command.at(1), command.at(2));
        }
        else if (name == "light")
            lamp.CtrlSetChamberLight(command.at(1).get<bool>() ? DevLamp::LIGHT_EFFECT_FLASHING : DevLamp::LIGHT_EFFECT_OFF);
        else if (name == "snapshot") device.command_request_push_all(true);
        else if (name == "clear_error") device.command_clean_print_error(command.at(1), command.at(2));
        else if (name == "dry_stop") device.command_ams_drying_stop();
        else if (name == "filament") device.command_ams_filament_settings(
            command.at(1), command.at(2), command.at(3), command.at(4), command.at(5),
            command.at(6), command.at(7), command.at(8), command.at(9).get<std::vector<std::string>>(), command.at(10));
        else if (name == "upgrade_confirm") upgrade->CtrlUpgradeConfirm();
        else if (name == "consistency_confirm") upgrade->CtrlUpgradeConsistencyConfirm();
        else if (name == "upgrade_start") upgrade->CtrlUpgradeModule(command.at(1), command.at(2), command.at(3));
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
    Slic3r::set_data_dir("resources");
    std::string line;
    while (std::getline(std::cin, line))
        std::cout << replay(json::parse(line)).dump() << '\n';
}
