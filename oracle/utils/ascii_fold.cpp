#include "slic3r/Utils/ASCIIFolding.hpp"
#include <iostream>
#include <string>

int main(int argc, char**)
{
    if (argc > 1) {
        for (int cp = 0x80; cp <= 0x10ffff; ++cp) {
            wchar_t output[4];
            const auto end = Slic3r::fold_to_ascii(static_cast<wchar_t>(cp), output);
            if (end == output + 1 && output[0] == cp) continue;
            std::cout << std::hex << cp << '\t';
            for (auto it = output; it != end; ++it) std::cout << std::hex << (int)*it << ' ';
            std::cout << '\n';
        }
        return 0;
    }
    std::string line;
    while (std::getline(std::cin, line))
        std::cout << Slic3r::fold_utf8_to_ascii(line.substr(1), line[0] == '1') << '\n';
}
