#pragma once

#define _L(value) wxString(value)
enum class PrintDialogStatus { PrintStatusTimelapseNoSdcard, PrintStatusRackReading, PrintStatusFilaSwitcherSlicingNotMatch, PrintStatusFilaSwitcherError };
struct PrintDevice {
    DevStorage storage{nullptr};
    bool is_support_check_track_switch_match_slice_printer = false;
    struct Switch {
        bool installed = false, ready = false;
        bool IsInstalled() const { return installed; }
        bool IsReady() const { return ready; }
    } track;
    Switch* GetFilaSwitch() { return &track; }
    bool m_has_timelapse_kit = false, is_support_internal_timelapse = false;
    struct Rack {
        int count = 0;
        bool supported = false;
        bool IsSupported() const { return supported; }
        int GetReadingCount() const { return count; }
        int GetReadingIdx() const { return 0; }
    } rack;
    DevStorage* GetStorage() { return &storage; }
    PrintDevice* GetNozzleSystem() { return this; }
    Rack* GetNozzleRack() { return &rack; }
};
struct SelectMachineDialog {
    struct Checkbox {
        bool shown = false, enabled = false;
        bool IsShown() const { return shown; }
        std::string getValue() const { return enabled ? "on" : "off"; }
    } checkbox;
    std::map<std::string, Checkbox*> m_checkbox_list{{"timelapse", &checkbox}};
    bool sliced_with_switch = false, dynamic_map = false;
    bool slicing_with_fila_switch() const { return sliced_with_switch; }
    bool use_dynamic_nozzle_map() const { return dynamic_map; }
    json messages = json::array();
    void show_status(PrintDialogStatus status, std::vector<wxString> details = {}) {
        if (status == PrintDialogStatus::PrintStatusFilaSwitcherSlicingNotMatch ||
            status == PrintDialogStatus::PrintStatusFilaSwitcherError)
            for (const auto& text : details) messages.push_back(std::string(text.ToUTF8()));
    }
    bool CheckErrorDynamicSwitchNozzle(PrintDevice*);
    bool check_sdcard_for_timelpase(PrintDevice*);
    bool CheckErrorRackStatus(PrintDevice*);
};

namespace WarningReference {
enum class PrintFromType { FROM_NORMAL, FROM_SD_CARD };
enum class PrintOptionEnum { Smart_Nozzle_Blob_Detection };
struct PrintDevice {
    struct ExtderSystem {
        int count{};
        int GetTotalExtderCount() const { return count; }
    } ext;
    struct Detection {
        bool is_support_detect;
        int current_detect_value;
    };
    struct Options {
        std::optional<Detection> detection;
        const Detection* GetDetectionOption(PrintOptionEnum) const { return detection ? &*detection : nullptr; }
    } opts;
    auto GetExtderSystem() { return &ext; }
    auto GetPrintOptions() { return &opts; }
};
struct ConfigOptionFloats { std::vector<double> values; };
struct PresetBundle {
    ConfigOptionFloats diameters;
    const PresetBundle& full_config() const { return *this; }
    template<class T> const T* option(const std::string&) const { return &diameters; }
};
namespace GUI {
struct App {
    struct Agent { std::string from_orca_filament_id(const std::string& id) const { return id; } };
    Agent* getAgent() const { return nullptr; }
    PresetBundle* preset_bundle{};
};
inline App& wxGetApp() { static App app; return app; }
}
using GUI::wxGetApp;
struct SelectMachineDialog {
    struct Fila { int id; std::string filament_id; };
    struct Nozzle {
        std::optional<int> id;
        bool IsEmpty() const { return !id; }
        int GetExtruderId() const { return id.value(); }
    };
    PrintFromType m_print_type;
    std::vector<Fila> m_ams_mapping_result, m_filaments;
    std::vector<std::vector<std::pair<int,Nozzle>>> mapped;
    const auto& get_mapped_nozzles(int id) const { return mapped.at(id); }
    bool CheckWarningFilamentCrossExtruder(PrintDevice*);
    bool CheckWarningSmartNozzleBlobAuto(PrintDevice*);
};
}
