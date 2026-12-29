#include "slic3r/Utils/SimplyPrint.hpp"
#include "slic3r/Utils/3DPrinterOS.hpp"
#include "libslic3r/PrintConfig.hpp"
#include "libslic3r/Utils.hpp"
#include <nlohmann/json.hpp>
#include <wx/utils.h>
#include "slic3r/GUI/Jobs/OAuthJob.hpp"
#include <boost/log/core.hpp>
#include <fstream>
#include <iostream>

static std::string opened;
bool oracle_open_browser(const wxString &url)
{
    opened = url.ToUTF8().data();
    return true;
}

struct HeadlessControl : Slic3r::GUI::Job::Ctl {
    void update_status(int, const std::string&) override {}
    bool was_canceled() const override { return false; }
    void clear_percent() override {}
    void show_error_info(const std::string&, int, const std::string&, const std::string&) override {}
    std::future<void> call_on_main_thread(std::function<void()> fn) override {
        fn();
        std::promise<void> done;
        done.set_value();
        return done.get_future();
    }
};

int main(int argc, char **argv)
{
    if (argc != 11 || std::string(argv[2]).rfind("http://127.0.0.1:", 0) != 0)
        return 2;
    std::string host = argv[2];
    std::string port = host.substr(sizeof("http://127.0.0.1:") - 1);
    if (port.empty() || port.find_first_not_of("0123456789") != std::string::npos)
        return 2;
    setlocale(LC_ALL, "C.UTF-8");
    Slic3r::set_data_dir(boost::filesystem::path(argv[5]).parent_path().string());
    Slic3r::DynamicPrintConfig config;
    config.set_key_value("print_host", new Slic3r::ConfigOptionString(host));
    config.set_key_value("printhost_apikey", new Slic3r::ConfigOptionString("mock-access"));
    config.set_key_value("printer_model", new Slic3r::ConfigOptionString("Mock Model"));
    std::unique_ptr<Slic3r::PrintHost> backend;
    std::string kind = argv[1];

    if (kind == "simplyprint")
        backend = std::make_unique<Slic3r::SimplyPrint>(&config);
    else if (kind == "printeros")
        backend = std::make_unique<Slic3r::C3DPrinterOS>(&config);
    else
        return 2;

    nlohmann::json result;
    result["events"] = nlohmann::json::array();
    result["storages"] = nlohmann::json::array();
    wxString error;
    std::string operation = argv[4];
    if (operation == "oauth") {
        boost::log::core::get()->set_logging_enabled(false);
        Slic3r::GUI::OAuthData data{
            static_cast<Slic3r::SimplyPrint&>(*backend).get_oauth_params(),
            std::make_shared<Slic3r::GUI::OAuthResult>(),
        };
        data.params.token_url = host + "/oauth2/Token";
        std::cout << data.params.login_url << std::endl;
        HeadlessControl control;
        Slic3r::GUI::OAuthJob job(data);
        job.process(control);
        result["ok"] = data.result->success;
        if (data.result->success) {
            result["list"] = {data.result->access_token, data.result->refresh_token};
        } else if (!data.result->error_message.empty())
            result["events"].push_back({"error", data.result->error_message});
    } else if (operation == "login") {
        result["ok"] = static_cast<Slic3r::C3DPrinterOS&>(*backend).login(error);
        if (!opened.empty())
            result["events"].push_back({"open_url", opened});
        if (!result["ok"].get<bool>())
            result["events"].push_back({"error", error.ToUTF8().data()});
        else {
            std::ifstream file(boost::filesystem::path(argv[5]).parent_path().string() + "/3dprinteros_api_cred.json");
            nlohmann::json saved;
            file >> saved;
            result["list"] = {saved.at("session"), saved.at("email")};
        }
    } else if (operation == "test") {
        result["ok"] = backend->test(error);
        if (!result["ok"].get<bool>() && !error.empty())
            result["events"].push_back({"error", error.ToUTF8().data()});
    } else {
        Slic3r::PrintHostUpload upload;
        upload.source_path = argv[5];
        upload.upload_path = argv[6];
        if (operation == "print")
            upload.post_action = Slic3r::PrintHostPostUploadAction::StartPrint;
        upload.extended_info["project"] = argv[7];
        result["ok"] = backend->upload(std::move(upload), [](auto progress, bool &) {},
            [&](wxString msg) { result["events"].push_back({"error", msg.ToUTF8().data()}); },
            [](wxString, wxString) {});
        if (!opened.empty())
            result["events"].push_back({"open_url", opened});
    }
    std::cout << result.dump() << '\n';
}
