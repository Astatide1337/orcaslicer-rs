#pragma once
#include <array>
#include <map>
#include <set>
#include <wx/colour.h>
#include "libslic3r/ProjectTask.hpp"

#define VIRTUAL_TRAY_MAIN_ID 255
#define VIRTUAL_TRAY_DEPUTY_ID 254
#define AMS_LITE_MIXED_TRAY_INDEX_OFFSET 24
#define MAIN_EXTRUDER_ID 0
#define DEPUTY_EXTRUDER_ID 1

namespace Slic3r {
struct DevAmsTray {
    std::string id, color, setting_id, material;
    int ctype = 0;
    std::vector<std::string> cols;
    bool is_exists = false, ready = false;
    bool is_tray_info_ready() const { return ready; }
    std::string get_filament_type() const { return material; }
    static wxColour decode_color(const std::string&);
};

struct DevAms {
    enum AmsType { AMS, AMS_LITE, AMS_LITE_MIXED, N3F, N3S, EXT_SPOOL };
    AmsType type = AMS;
    std::string id;
    std::set<int> extruders;
    std::map<std::string, const DevAmsTray*> trays;
    std::string GetAmsId() const { return id; }
    AmsType GetAmsType() const { return type == AMS_LITE_MIXED ? AMS_LITE : type; }
    bool IsAmsLiteMixed() const { return type == AMS_LITE_MIXED; }
    const auto& GetTrays() const { return trays; }
    const auto& GetBindedExtruderSet() const { return extruders; }
};

struct DevFilaSystem {
    std::map<std::string, std::shared_ptr<DevAms>> ams;
    const auto& GetAmsList() const { return ams; }
    const DevAms* GetAmsById(const std::string& id) const {
        const auto it = ams.find(id);
        return it == ams.end() ? nullptr : it->second.get();
    }
};

struct devPrinterUtil {
    static bool IsVirtualSlot(int ams_id) {
        return ams_id == VIRTUAL_TRAY_MAIN_ID || ams_id == VIRTUAL_TRAY_DEPUTY_ID;
    }
};

namespace GUI {
float calc_color_distance(wxColour, wxColour);
}
}
