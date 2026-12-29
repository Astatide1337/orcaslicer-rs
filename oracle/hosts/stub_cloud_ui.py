"""Prepare the pinned cloud translation units with their GUI actions stubbed."""
from pathlib import Path
import sys
import re

reference = Path(sys.argv[1]) / "src/slic3r"
destination = Path(sys.argv[2])

simply = (reference / "Utils/SimplyPrint.cpp").read_text()
start = simply.index("static bool should_open_in_external_browser()")
end = simply.index("SimplyPrint::SimplyPrint", start)
simply = simply[:start] + simply[end:]
start = simply.index("            if (should_open_in_external_browser())")
end = simply.index("\n            return true;", start)
simply = simply[:start] + "            wxLaunchDefaultBrowser(url);\n" + simply[end:]
# Keep browser-launch data across the headless harness boundary without
# overriding a global symbol in wxWidgets.
def browser_stub(source):
    return source.replace("wxLaunchDefaultBrowser(", "oracle_open_browser(").replace(
        "namespace Slic3r {", "bool oracle_open_browser(const wxString &url);\n\nnamespace Slic3r {", 1
    )

(destination / "SimplyPrint.cpp").write_text(browser_stub(simply))

printeros = (reference / "Utils/3DPrinterOS.cpp").read_text()
start = printeros.index("    UploadOptionsDialog dlg(GUI::wxGetApp()")
end = printeros.index("    std::string project_id;", start)
printeros = printeros[:start] + '''
    const std::string selected_project = upload_data.extended("project");
    const std::string selected_printer_type = upload_data.extended("printer_type", m_preset_name);
''' + printeros[end:]
# Replace wx dispatch with a synchronous headless event loop. SendRequest,
# its retry checks, HTTP body, and response handlers remain upstream.
start = printeros.index("class TokenAuthDialog")
end = printeros.index("    void SendRequest()", start)
printeros = printeros[:start] + """
class TokenAuthDialog {
public:
    TokenAuthDialog(wxWindow*, const std::string& url, const std::string& token, const std::string& cafile, pt::ptree& response)
        : m_url(url), m_token(token), m_cafile(cafile), m_resp(response) {}
    void ShowModal() {
        do {
            m_timer.delay = 0;
            SendRequest();
            if (m_timer.delay)
                std::this_thread::sleep_for(std::chrono::milliseconds(m_timer.delay));
        } while (m_timer.delay);
    }
private:
    struct Timer {
        void StartOnce(int value) { delay = value; }
        int delay = 0;
    };
""" + printeros[end:]
start = printeros.index("    void SendRequest()")
end = printeros.index("const int                      m_retry_delay_ms", start)
logic = printeros[start:end]
logic = re.sub(r"wxQueueEvent\(this, new wxThreadEvent\(wxEVT_THREAD, wxID_(?:OK|ABORT)\)\);", "{}", logic)
logic = logic.replace("m_http_ptr = http.perform();", "http.perform_sync();").replace("wxTimer                        m_timer;", "Timer                          m_timer;")
printeros = printeros[:start] + logic + printeros[end:]
printeros = printeros.replace("TokenAuthDialog dlg(GUI::wxGetApp().GetTopWindow(),", "TokenAuthDialog dlg(nullptr,")
(destination / "3DPrinterOS.cpp").write_text(browser_stub(printeros))

# Keep the reference's token-response parser. The GUI job lifecycle itself is
# outside the headless protocol replay and its unused sections are discarded.
(destination / "OAuthJob.cpp").write_text(
    (reference / "GUI/Jobs/OAuthJob.cpp").read_text()
    .replace('#include "OAuthJob.hpp"', '#include "slic3r/GUI/Jobs/OAuthJob.hpp"')
    .replace('#include "ThreadSafeQueue.hpp"', '#include "slic3r/GUI/Jobs/ThreadSafeQueue.hpp"')
)

# Keep the socket/session/response implementation. The unrelated Bambu login
# and developer-token paths depend on GUI globals and the proprietary plugin.
http_server = (reference / "GUI/HttpServer.cpp").read_text()
start = http_server.index("std::shared_ptr<HttpServer::Response> HttpServer::bbl_auth_handle_request")
end = http_server.index("void HttpServer::ResponseNotFound::write_response", start)
http_server = http_server[:start] + """
std::shared_ptr<HttpServer::Response> HttpServer::bbl_auth_handle_request(const std::string&)
{
    return std::make_shared<ResponseNotFound>();
}
""" + http_server[end:]
http_server = http_server.replace('#include "HttpServer.hpp"', '#include "slic3r/GUI/HttpServer.hpp"')
http_server = http_server.replace('#include "I18N.hpp"', '#include "slic3r/GUI/I18N.hpp"')
for header in ("CloudProvider.hpp", "GUI_App.hpp", "slic3r/Utils/NetworkAgent.hpp", "slic3r/Utils/BBLNetworkPlugin.hpp"):
    http_server = http_server.replace(f'#include "{header}"', "")
(destination / "HttpServer.cpp").write_text(http_server)

