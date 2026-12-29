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
