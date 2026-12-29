#pragma once

#include <wx/string.h>

namespace Slic3r::GUI {
class GUI_App {
public:
    wxString current_language_code() const { return "en_US"; }
};
GUI_App &wxGetApp();
}
