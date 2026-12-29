#include "slic3r/Utils/CrealityCfs.hpp"
#include "slic3r/Utils/MoonrakerPrinterAgent.hpp"
#include <iostream>
#include "json_access.inc"

int main()
{
    std::string line;
    while (std::getline(std::cin, line)) {
        std::vector<Slic3r::CrealityCfsSlot> slots;
        nlohmann::json output;
        if (Slic3r::parse_creality_cfs_response(nlohmann::json::parse(line).get<std::string>(), slots)) {
            output = nlohmann::json::array();
            for (const auto& [slot, material, color] : slots)
                output.push_back({{"slot",slot},{"material",material},{"color",color}});
        }
        std::cout << output.dump() << '\n';
    }
}
