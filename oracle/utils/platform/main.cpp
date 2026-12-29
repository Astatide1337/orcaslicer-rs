#include "Platform.hpp"
#include <iostream>

int main() {
    Slic3r::detect_platform();
    std::cout << Slic3r::platform_os_type() << " " << Slic3r::platform_architecture()
              << " " << Slic3r::platform_flavor_to_string(Slic3r::platform_flavor()) << "\n";
}
