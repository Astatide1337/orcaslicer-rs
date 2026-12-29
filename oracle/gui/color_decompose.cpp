// Headless driver for the reference recipe search.
#include "ColorDecomposeRecipe.hpp"
#include "Utils.hpp"
#include <iostream>
#include <string>
#include <vector>

int main(int argc, char** argv)
{
    if (argc != 2) return 1;
    Slic3r::set_resources_dir(argv[1]);
    std::string mode, target, material;
    unsigned n;
    while (std::cin >> mode >> target >> material >> n) {
        std::vector<Slic3r::ColorDecomposePhysicalFilament> filaments(n);
        for (unsigned i = 0; i < n; ++i) {
            auto& f = filaments[i];
            std::cin >> f.color_hex >> f.type >> f.is_mixed;
            f.filament_index = i + 1;
        }
        Slic3r::ColorDecomposeRgb rgb;
        if (!Slic3r::color_decompose_hex_to_rgb(target, rgb)) return 2;
        if (material == "-") material.clear();
        const auto result = mode == "material"
            ? Slic3r::recommend_from_physical_filaments(rgb, filaments, material)
            : Slic3r::lookup_standard_recipe(rgb, mode == "CMYW"
                ? Slic3r::ColorDecomposeRecipeMode::CMYW : Slic3r::ColorDecomposeRecipeMode::RYBW, material);
        if (result.valid) {
            std::cout << result.matched_color_hex;
            for (const auto& c : result.components)
                std::cout << ' ' << c.filament_index << ':' << c.color_hex << ':' << c.ratio << ':' << c.base_color;
        }
        std::cout << '\n';
    }
}
