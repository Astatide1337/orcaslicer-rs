// Headless harness for upstream Utils hosts. Protocol and messages come from the reference.
#include "slic3r/Utils/OctoPrint.hpp"
#include "slic3r/Utils/CrealityPrint.hpp"
#include "slic3r/Utils/Flashforge.hpp"
#include "slic3r/Utils/ElegooLink.hpp"
// Expose the pinned start method to bypass libcurl's crashing DSF upload.
#define private public
#include "slic3r/Utils/UltiMaker.hpp"
#undef private
#include "slic3r/Utils/Duet.hpp"
#include "stubs/slic3r/GUI/GUI_App.hpp"
#include "libslic3r/PrintConfig.hpp"
#include <wx/arrstr.h>
#include <nlohmann/json.hpp>
#include <iostream>
#include <cstdlib>

namespace Slic3r { class AppConfig; }
namespace Slic3r::GUI {
AppConfig *get_app_config() { return nullptr; }
GUI_App &wxGetApp() {
    static GUI_App english_locale;
    return english_locale;
}
wxString from_u8(const std::string &str) { return wxString::FromUTF8(str); }
std::string into_u8(const wxString &str) {
    const auto buffer = str.ToUTF8();
    return buffer.data() ? std::string(buffer.data(), buffer.length()) : std::string();
}
}

static bool loopback(std::string address)
{
    for (const std::string prefix : {"http://127.0.0.1:", "https://127.0.0.1:"}) {
        if (address.rfind(prefix, 0) == 0) {
            address.erase(0, prefix.size());
            const auto port = address.substr(0, address.find('/'));
            return !port.empty() && port.find_first_not_of("0123456789") == std::string::npos;
        }
    }
    return false;
}

int main(int argc, char **argv)
{
    if (argc != 11 || !loopback(argv[2]))
        return 2;
    setlocale(LC_ALL, "C.UTF-8");
    Slic3r::DynamicPrintConfig config;
    std::string hostname = argv[2];
    const std::string kind = argv[1];
    if (kind == "ultimaker")
        hostname = hostname.substr(7);
    if (kind == "flashforge-legacy")
        hostname = "127.0.0.1";
    config.set_key_value("print_host", new Slic3r::ConfigOptionString(hostname));
    config.set_key_value("print_host_webui", new Slic3r::ConfigOptionString(""));
    config.set_key_value("flashforge_serial_number", new Slic3r::ConfigOptionString("dummy-serial"));
    config.set_key_value("printhost_apikey", new Slic3r::ConfigOptionString(argv[3]));
    config.set_key_value("printhost_cafile", new Slic3r::ConfigOptionString(argv[10]));
    config.set_key_value("printhost_ssl_ignore_revoke", new Slic3r::ConfigOptionBool(false));
    config.set_key_value("printhost_port", new Slic3r::ConfigOptionString("test-printer"));
    config.set_key_value("printer_model", new Slic3r::ConfigOptionString(
        kind == "elegoo-cc2" ? "Elegoo Centauri 2" : kind == "elegoo-cc" ? "Elegoo Centauri Carbon" : ""));
    config.set_key_value("printhost_authorization_type", new Slic3r::ConfigOptionEnum<Slic3r::AuthorizationType>(Slic3r::atUserPassword));
    config.set_key_value("printhost_user", new Slic3r::ConfigOptionString("mock-user"));
    config.set_key_value("printhost_password", new Slic3r::ConfigOptionString("mock-password"));
    std::unique_ptr<Slic3r::PrintHost> host;
    if (kind == "creality")
        host = std::make_unique<Slic3r::CrealityPrint>(&config);
    else if (kind == "flashforge-legacy" || kind == "flashforge")
        host = std::make_unique<Slic3r::Flashforge>(&config);
    else if (kind.rfind("elegoo", 0) == 0)
        host = std::make_unique<Slic3r::ElegooLink>(&config);
    else if (kind == "duet")
        host = std::make_unique<Slic3r::Duet>(&config);
    else if (kind == "ultimaker")
        host = std::make_unique<Slic3r::UltiMaker>(&config);
    else if (kind == "prusalink-digest")
        host = std::make_unique<Slic3r::PrusaLink>(&config);
    else
        return 2;

    nlohmann::json result;
    result["events"] = nlohmann::json::array();
    result["storages"] = nlohmann::json::array();
    std::string operation = argv[4];
    if (operation == "dsf-start") {
        wxString message;
        result["ok"] = static_cast<Slic3r::UltiMaker&>(*host).start_print(
            message, argv[6], Slic3r::UltiMaker::ConnectionType::dsf);
        if (!result["ok"].get<bool>())
            result["events"].push_back({"error", Slic3r::GUI::into_u8(message)});
    } else if (operation == "discover") {
        wxString error;
        std::vector<Slic3r::FlashforgeDiscoveredPrinter> printers;
        result["ok"] = Slic3r::Flashforge::discover_printers(printers, error, 250, 100, 3);
        result["list"] = nlohmann::json::array();
        for (const auto &printer : printers)
            result["list"].push_back({printer.name, printer.serial_number, printer.ip_address});
        if (!result["ok"].get<bool>())
            result["events"].push_back({"error", Slic3r::GUI::into_u8(error)});
    } else if (operation == "pair") {
        wxString message = "generate_auth_creds";
        result["ok"] = host->test(message);
        result["events"].push_back({result["ok"].get<bool>() ? "pairing" : "error", Slic3r::GUI::into_u8(message)});
    } else if (operation == "boxes") {
        bool no_cfs = false;
        const auto reply = static_cast<Slic3r::CrealityPrint&>(*host).query_boxes_info(&no_cfs);
        result["ok"] = true;
        result["list"] = {reply, no_cfs ? "true" : "false"};
    } else if (operation == "materials") {
        std::vector<Slic3r::FlashforgeMaterialSlot> slots;
        bool station = false;
        wxString message;
        result["ok"] = static_cast<Slic3r::Flashforge&>(*host).fetch_material_slots(slots, &station, message);
        result["list"] = nlohmann::json::array({station});
        for (const auto &slot : slots)
            result["list"].push_back({slot.slot_id, slot.has_filament, slot.material_name, slot.material_color});
        if (!result["ok"].get<bool>())
            result["events"].push_back({"error", Slic3r::GUI::into_u8(message)});
    } else if (operation == "test" || operation == "timeout") {
        wxString message;
        result["ok"] = host->test(message);
        if (!result["ok"].get<bool>())
            result["events"].push_back({"error", Slic3r::GUI::into_u8(message)});
    } else if (operation == "storages") {
        wxArrayString paths, names;
        result["ok"] = host->get_storage(paths, names);
        for (size_t i = 0; i < paths.size(); ++i)
            result["storages"].push_back({Slic3r::GUI::into_u8(paths[i]), Slic3r::GUI::into_u8(names[i])});
    } else if (operation == "groups" || operation == "printers") {
        wxArrayString list;
        result["ok"] = operation == "groups" ? host->get_groups(list) : host->get_printers(list);
        result["list"] = nlohmann::json::array();
        for (const auto &item : list)
            result["list"].push_back(Slic3r::GUI::into_u8(item));
    } else {
        Slic3r::PrintHostUpload file;
        file.source_path = argv[5];
        file.upload_path = argv[6];
        file.storage = argv[7];
        file.group = argv[7];
        file.extended_info["plateindex"] = argv[8];
        file.extended_info["timeLapse"] = "1";
        file.extended_info["heatedBedLeveling"] = "1";
        file.extended_info["bedType"] = "6";
        if (operation == "print")
            file.post_action = Slic3r::PrintHostPostUploadAction::StartPrint;
        if (operation == "queue")
            file.post_action = Slic3r::PrintHostPostUploadAction::QueuePrint;
        if (operation == "simulate")
            file.post_action = Slic3r::PrintHostPostUploadAction::StartSimulation;
        bool want_cancel = std::string(argv[9]) == "cancel";
        result["ok"] = host->upload(std::move(file), [&](auto progress, bool &cancel) {
                if (want_cancel)
                    cancel = true;
            }, [&](wxString message) {
                result["events"].push_back({"error", Slic3r::GUI::into_u8(message)});
            }, [&](wxString tag, wxString message) {
                result["events"].push_back({Slic3r::GUI::into_u8(tag), Slic3r::GUI::into_u8(message)});
            });
    }
    std::cout << result.dump() << '\n';
}
