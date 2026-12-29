#pragma once

#define _L(value) wxString(value)
enum class PrintDialogStatus { PrintStatusTimelapseNoSdcard, PrintStatusRackReading };
struct PrintDevice {
    DevStorage storage{nullptr};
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
    void show_status(PrintDialogStatus, std::vector<wxString> = {}) {}
    bool check_sdcard_for_timelpase(PrintDevice*);
    bool CheckErrorRackStatus(PrintDevice*);
};
