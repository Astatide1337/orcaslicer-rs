json replay_rack(const json& input) {
    using namespace RackReference;
    RackReference::MachineObject printer;
    RackReference::MachineObject::m_sequence_id = input["sequence"];
    if (input.contains("replacement")) printer.nozzles.replacement = input["replacement"].get<int>();
    for (const auto& item : input["inventory"]) {
        int position = item["position"];
        auto& inventory = position >= 16 ? printer.nozzles.rack : printer.nozzles.mounted;
        int id = position >= 16 ? position - 16 : position;
        inventory.emplace(id, DevNozzle{id,std::stof(item["diameter"].get<std::string>()),item["wear"],
            item["flow"],item["category"],item["color"],position,position == 1 ? 0 : 1});
    }
    auto load = [](const json& input) {
        std::vector<NozzleInfo> groups;
        const Slic3r::NozzleVolumeType types[] = {Slic3r::NozzleVolumeType::nvtStandard,
            Slic3r::NozzleVolumeType::nvtHighFlow,Slic3r::NozzleVolumeType::nvtTPUHighFlow};
        for (const auto& group : input)
            groups.push_back({group[0],group[1],group[2],types[group[3].get<int>()]});
        return groups;
    };
    Group group;
    group.groups = load(input["groups"]);
    std::vector<RackReference::FilamentInfo> filaments;
    for (const auto& fila : input["filaments"]) {
        int id = fila["id"];
        group.per_filament[id] = load(fila["groups"]);
        filaments.push_back({id,0,std::to_string(fila["ams"].get<int>()),
            std::to_string(fila["slot"].get<int>()),fila["category"],fila["color"]});
    }
    RackReference::GUI::Plater plater{{&group,input["order"]}};
    RackReference::GUI::Presets presets{input.value("volume", std::vector<std::vector<std::vector<float>>>{})};
    RackReference::GUI::wxGetApp() = {&plater, input.contains("volume") ? &presets : nullptr};
    DevNozzleMappingCtrl mapping{&printer};
    if (input["dynamic"].get<bool>()) mapping.CtrlGetAutoNozzleMappingV1(&plater);
    else mapping.CtrlGetAutoNozzleMappingV0(&plater,filaments,input["calibration"],input["pa"]);
    json results = json::array();
    for (const auto& reply : input["replies"]) {
        if (reply.contains("edit")) mapping.SetManualNozzleMappingByFila(reply["edit"][0], reply["edit"][1]);
        else mapping.ParseAutoNozzleMapping(reply);
        json positions = json::object(), effective = json::object();
        for (const auto& [key,value] : mapping.m_nozzle_mapping) positions[std::to_string(key)] = value;
        for (const auto& fila : filaments)
            effective[std::to_string(fila.id)] = mapping.GetMappedNozzlePosVecByFilaId(fila.id);
        results.push_back({{"pending",mapping.m_sequence_id.empty() ? json() : json(mapping.m_sequence_id)},
            {"result",mapping.m_result},{"reason",mapping.m_mqtt_reason},{"errno",mapping.m_errno},
            {"detail",mapping.m_detail_json},{"kind",mapping.m_type},{"version",mapping.m_ack_version},
            {"positions",positions},{"effective",effective}});
        if (input.contains("volume")) {
            results.back()["raw_positions"] = mapping.m_nozzle_mapping_json;
            results.back()["weights_mg"] = {int(std::round(mapping.m_flush_weight_base*1000)),
                                            int(std::round(mapping.m_flush_weight_current*1000))};
        }
    }
    return {{"commands",printer.sent},{"results",results}};
}
