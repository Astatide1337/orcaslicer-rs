// Exercise the G-code writer on supplied bottom-up RGBA without OpenGL.
#include "GCode/Thumbnails.hpp"
#include <iostream>
#include <iterator>
using namespace Slic3r;
int main(int argc, char** argv) {
    if (argc != 4) return 1;
    ThumbnailData data;
    data.set(std::stoi(argv[1]), std::stoi(argv[2]));
    std::cin.read(reinterpret_cast<char*>(data.pixels.data()),data.pixels.size());
    if (!std::cin) return 2;
    ThumbnailsGeneratorCallback generator = [&](const ThumbnailsParams&){return ThumbnailsList{data};};
    auto defs = GCodeThumbnails::make_and_check_thumbnail_list(std::string(argv[3]));
    GCodeThumbnails::export_thumbnails_to_file(generator,0,defs.first,[](const char* s){std::cout<<s;},[]{});
}
