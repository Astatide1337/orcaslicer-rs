// Exercise GUI/I18N.hpp without starting wxApp or opening a display.
#include "slic3r/GUI/I18N.hpp"
#include <iostream>
#include <wx/app.h>
wxIMPLEMENT_APP_NO_MAIN(wxAppConsole);
int main(int argc, char **argv) {
    if (argc != 3) return 1;
    wxInitializer init; if (!init) return 3;
    wxFileTranslationsLoader::AddCatalogLookupPathPrefix(wxString::FromUTF8(argv[1]));
    auto translations = new wxTranslations;
    wxTranslations::Set(translations);
    translations->SetLanguage(wxString::FromUTF8(argv[2]));
    if (!translations->AddCatalog("OrcaSlicer")) return 2;
    using Slic3r::GUI::I18N::translate_utf8;
    std::string ctx, id, plural, count;
    while (std::getline(std::cin, ctx, '\0') && std::getline(std::cin, id, '\0') &&
           std::getline(std::cin, plural, '\0') && std::getline(std::cin, count, '\0')) {
        std::cout << (!ctx.empty() ? translate_utf8(id, ctx.c_str()) :
                      plural.empty() ? translate_utf8(id) : translate_utf8(id, plural, std::stoul(count))) << '\0';
    }
}
