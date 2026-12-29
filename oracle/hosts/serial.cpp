// Compare the original serial port settings using a pseudoterminal.
#include "slic3r/Utils/Serial.hpp"
#include <sys/ioctl.h>
#include <termios.h>
#include <unistd.h>
#include <cstdlib>
#include <iostream>
#include <nlohmann/json.hpp>

// Linux x86-64 termios2 layout, as in Utils/Serial.cpp.
struct termios2 {
    tcflag_t c_iflag, c_oflag, c_cflag, c_lflag;
    cc_t c_line;
    cc_t c_cc[19];
    speed_t c_ispeed, c_ospeed;
};

int main(int argc, char **argv)
{
    if (argc != 3 || std::string(argv[1]).rfind("/dev/pts/", 0) != 0)
        return 2;
    const auto suffix = std::string(argv[1]).substr(9);
    if (suffix.empty() || suffix.find_first_not_of("0123456789") != std::string::npos)
        return 2;
    boost::asio::io_context service;
    Slic3r::Utils::Serial serial(service, argv[1], std::stoul(argv[2]));
    struct termios2 term {};
    if (ioctl(serial.native_handle(), TCGETS2, &term) != 0)
        return 1;
    std::cout << nlohmann::json({{"in", term.c_ispeed}, {"out", term.c_ospeed},
                               {"vmin", term.c_cc[VMIN]}, {"vtime", term.c_cc[VTIME]}}).dump() << '\n';
}
