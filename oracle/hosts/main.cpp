// Headless harness for upstream Utils hosts. Protocol and messages come from the reference.
#include "slic3r/Utils/OctoPrint.hpp"
#include "slic3r/Utils/Moonraker.hpp"
#include "slic3r/Utils/Repetier.hpp"
#include "slic3r/Utils/Duet.hpp"
#include "slic3r/Utils/Bonjour.hpp"
#include "slic3r/Utils/FlashAir.hpp"
#include "slic3r/Utils/Flashforge.hpp"
#include "slic3r/Utils/MKS.hpp"
#include "slic3r/Utils/ESP3D.hpp"
#include "slic3r/Utils/Obico.hpp"
#include "slic3r/Utils/AstroBox.hpp"
#include "stubs/slic3r/GUI/GUI_App.hpp"
#include "libslic3r/PrintConfig.hpp"
#include <wx/arrstr.h>
#include <nlohmann/json.hpp>
#include <iostream>
#include <cstdlib>

namespace Slic3r::GUI {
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

class TimeoutHost : public Slic3r::OctoPrint {
public:
    using OctoPrint::OctoPrint;

    bool test(wxString &message) const override {
        bool ok = false;
        auto h = Slic3r::Http::get(make_url("api/version"));
        set_auth(h);
        h.timeout_max(1)
            .on_complete([&](std::string, unsigned) { ok = true; })
            .on_error([&](std::string body, std::string err, unsigned status) {
                message = format_error(body, err, status);
            })
            .perform_sync();
        return ok;
    }
};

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
    if (argc == 2 && std::string(argv[1]) == "dns-queries") {
        nlohmann::json queries = nlohmann::json::array();
        for (const auto &query : {Slic3r::BonjourRequest::make_PTR("octoprint", "tcp"),
                                  Slic3r::BonjourRequest::make_A("test-printer"),
                                  Slic3r::BonjourRequest::make_AAAA("test-printer")}) {
            std::vector<unsigned char> bytes(query->m_data.begin(), query->m_data.end());
            queries.push_back(bytes);
        }
        std::cout << queries.dump() << '\n';
        return 0;
    }
    if (argc != 11 || !loopback(argv[2]))
        return 2;
    setlocale(LC_ALL, "C.UTF-8");
    Slic3r::DynamicPrintConfig config;
    std::string hostname = argv[2];
    if (std::string(argv[1]) == "esp3d")
        hostname = hostname.substr(7);
    else if (std::string(argv[1]) == "mks") {
        hostname = "127.0.0.1";
    }
    config.set_key_value("print_host", new Slic3r::ConfigOptionString(hostname));
    config.set_key_value("print_host_webui", new Slic3r::ConfigOptionString(""));
    config.set_key_value("flashforge_serial_number", new Slic3r::ConfigOptionString("dummy-serial"));
    config.set_key_value("printhost_apikey", new Slic3r::ConfigOptionString(argv[3]));
    config.set_key_value("printhost_cafile", new Slic3r::ConfigOptionString(argv[10]));
    config.set_key_value("printhost_ssl_ignore_revoke", new Slic3r::ConfigOptionBool(false));
    config.set_key_value("printhost_port", new Slic3r::ConfigOptionString("test-printer"));
    config.set_key_value("printhost_authorization_type", new Slic3r::ConfigOptionEnum<Slic3r::AuthorizationType>(Slic3r::atKeyPassword));
    config.set_key_value("printhost_user", new Slic3r::ConfigOptionString(""));
    config.set_key_value("printhost_password", new Slic3r::ConfigOptionString(""));
    std::unique_ptr<Slic3r::PrintHost> host;
    if (std::string(argv[1]) == "octoprint") {
        if (std::string(argv[4]) == "timeout")
            host = std::make_unique<TimeoutHost>(&config);
        else
            host = std::make_unique<Slic3r::OctoPrint>(&config);
    }
    else if (std::string(argv[1]) == "moonraker")
        host = std::make_unique<Slic3r::Moonraker>(&config);
    else if (std::string(argv[1]) == "astrobox")
        host = std::make_unique<Slic3r::AstroBox>(&config);
    else if (std::string(argv[1]) == "repetier")
        host = std::make_unique<Slic3r::Repetier>(&config);
    else if (std::string(argv[1]) == "prusalink")
        host = std::make_unique<Slic3r::PrusaLink>(&config);
    else if (std::string(argv[1]) == "prusaconnect")
        host = std::make_unique<Slic3r::PrusaConnect>(&config);
    else if (std::string(argv[1]) == "duet")
        host = std::make_unique<Slic3r::Duet>(&config);
    else if (std::string(argv[1]) == "esp3d")
        host = std::make_unique<Slic3r::ESP3D>(&config);
    else if (std::string(argv[1]) == "obico")
        host = std::make_unique<Slic3r::Obico>(&config);
    else if (std::string(argv[1]) == "flashair")
        host = std::make_unique<Slic3r::FlashAir>(&config);
    else if (std::string(argv[1]) == "flashforge")
        host = std::make_unique<Slic3r::Flashforge>(&config);
    else if (std::string(argv[1]) == "mks")
        host = std::make_unique<Slic3r::MKS>(&config);
    else if (std::string(argv[1]) == "sl1")
        host = std::make_unique<Slic3r::SL1Host>(&config);
    else
        return 2;

    nlohmann::json result;
    result["events"] = nlohmann::json::array();
    result["storages"] = nlohmann::json::array();
    std::string operation = argv[4];
    if (operation == "test" || operation == "timeout") {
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
