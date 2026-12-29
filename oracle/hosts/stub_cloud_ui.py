"""Prepare the pinned cloud translation units with their GUI actions stubbed."""
from pathlib import Path
import sys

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
(destination / "3DPrinterOS.cpp").write_text(browser_stub(printeros))

# Keep the reference's token-response parser. The GUI job lifecycle itself is
# outside the headless protocol replay and its unused sections are discarded.
(destination / "OAuthJob.cpp").write_text(
    (reference / "GUI/Jobs/OAuthJob.cpp").read_text()
    .replace('#include "OAuthJob.hpp"', '#include "slic3r/GUI/Jobs/OAuthJob.hpp"')
    .replace('#include "ThreadSafeQueue.hpp"', '#include "slic3r/GUI/Jobs/ThreadSafeQueue.hpp"')
)
