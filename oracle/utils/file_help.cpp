#include <boost/log/core.hpp>
#include "slic3r/Utils/FileHelp.hpp"
#include <iostream>

int main()
{
    boost::log::core::get()->set_logging_enabled(false);
    std::string path;
    while (std::getline(std::cin, path)) {
        bool valid = false;
        const bool large = Slic3r::Utils::is_file_too_large(path, valid);
        Slic3r::Utils::slash_to_back_slash(path);
        std::cout << (valid ? (large ? "large" : "ok") : "error") << '\t' << path << '\n';
    }
}
