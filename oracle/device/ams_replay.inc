json replay_ams(const json& input)
{
    using namespace AmsReference;
    AmsReference::MachineObject printer;
    AmsReference::MachineObject::m_sequence_id = input.value("sequence", 0);
    printer.lite = input.value("lite", false);
    printer.track.m_is_installed = input.value("track", false);
    printer.is_support_remote_dry = input.value("remote", false);
    AmsReference::DevFilaSystem system;
    system.m_owner = &printer;
    printer.track.m_owner = &printer;
    printer.fila_system = &system;
    auto tray = [](const AmsReference::DevAmsTray& item) {
        return json{{"exists",item.is_exists},{"placeholder",item.is_slot_placeholder},
            {"color",item.color},{"material",item.m_fila_type},{"filament_id",item.setting_id},
            {"setting_id",item.filament_setting_id},{"uuid",item.uuid},{"tag_uid",item.tag_uid},
            {"colors",item.cols},{"remaining",item.remain},{"k",item.k},{"n",item.n},
            {"calibration_index",item.cali_idx == -1 ? json() : json(item.cali_idx)},
            {"color_type",item.ctype},{"sub_brand",item.sub_brands},{"weight",item.weight},
            {"diameter",item.diameter},{"temperature",item.temp},{"time",item.time},
            {"bed_temp_type",item.bed_temp_type},{"bed_temp",item.bed_temp},
            {"nozzle_temp_min",item.nozzle_temp_min},{"nozzle_temp_max",item.nozzle_temp_max},{"xcam_info",item.xcam_info}};
    };
    auto optional = [](auto value) -> json { return value ? json(*value) : json(); };
    json reports = json::array();
    for (const auto& report : input["ams_reports"]) {
        printer.track.ParseFilaSwitchInfo(report);
        if (report.contains("agent"))
            DevFilaSystemParser::ParseAgentFilament(report["agent"], &printer, &system);
        else
            DevFilaSystemParser::ParseV1_0(report, &printer, &system, report.value("key_only", false));
        json stations = json::object(), external = json::array();
        for (const auto& [id, unit] : system.amsList) {
            json trays = json::object();
            for (const auto& [slot, item] : unit->m_trays) trays[slot] = tray(*item);
            json settings;
            if (const auto& cfg = unit->m_dry_settings; cfg)
                settings = {cfg->dry_filament, cfg->dry_temp, cfg->dry_hour};
            stations[id] = {
                {"kind",unit->m_ams_type},{"extruders",{unit->m_binded_extruder_set.count(0) != 0,unit->m_binded_extruder_set.count(1) != 0}},
                {"extruder_id",unit->GetExtruderId()},{"exists",unit->m_exist},{"name",unit->m_display_name},
                {"switch_input",optional(unit->m_binded_switcher_pos)},
                {"temperature",unit->m_current_temperature == INVALID_AMS_TEMPERATURE ? json() : json(unit->m_current_temperature)},
                {"humidity_level",unit->m_humidity_level == -1 ? json() : json(unit->m_humidity_level)},
                {"humidity_percent",unit->m_humidity_percent == -1 ? json() : json(unit->m_humidity_percent)},
                {"dry_minutes",unit->m_left_dry_time},{"trays",trays},
                {"drying",{{"status",optional(unit->m_dry_status)},
                           {"fan",{optional(unit->m_dry_fan1_status),optional(unit->m_dry_fan2_status)}},
                           {"substatus",optional(unit->m_dry_sub_status)},{"settings",settings},
                           {"cannot_dry",optional(unit->m_dry_cannot_reasons)}}},
                {"is_drying",unit->AmsIsDrying()}};
        }
        for (const auto& item : printer.vt_slot) external.push_back({std::stoi(item.id),tray(item)});
        reports.push_back({
            {"station_bits",printer.ams_exist_bits},{"tray_bits",printer.tray_exist_bits},
            {"read_done_bits",printer.tray_read_done_bits},{"reading_bits",printer.tray_reading_bits},
            {"branded_bits",printer.tray_is_bbl_bits},{"calibration_state",system.m_ams_cali_stat},{"version",printer.ams_version},
            {"change_steps",system.m_filament_change_steps},{"detect_on_insert",optional(system.m_ams_system_setting.insert)},
            {"detect_on_power_up",optional(system.m_ams_system_setting.power)},
            {"detect_remaining",optional(system.m_ams_system_setting.remain)},{"stations",stations},{"external",external}});
        if (input.value("observe_switch",false)) {
            const auto& t = printer.track;
            reports.back()["track"] = {{"installed",t.IsInstalled()},{"ready",t.IsReady()},
                {"filament",{optional(t.m_in_b_has_filament),optional(t.m_in_a_has_filament)}},
                {"slots",{optional(t.m_in_b_slot),optional(t.m_in_a_slot)}},
                {"extruders",{optional(t.m_out_b_extruder_id),optional(t.m_out_a_extruder_id)}},
                {"calibration",t.m_cali_status}};
        }
    }
    for (const auto& command : input["dry_controls"]) {
        if (command.size() == 1) system.CtrlAmsStopDrying(command[0]);
        else if (command.empty()) system.CtrlAmsReset();
        else system.CtrlAmsStartDryingHour(command[0], command[1], command[2], command[3], command[4], command[5], command[6]);
    }
    json backup = json::array();
    for (const auto& mask : input["backup"]) {
        std::vector<int> ids;
        for (const auto& [id, enabled] : DevExtder::GetBackupStatus(mask))
            if (enabled) ids.push_back(id);
        std::sort(ids.begin(), ids.end());
        backup.push_back(ids);
    }
    return {{"reports",reports},{"commands",printer.sent},{"backup",backup}};
}
