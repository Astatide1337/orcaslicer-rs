"""Select loopback as the only Flashforge discovery destination under test."""
import sys
from pathlib import Path

source = Path(sys.argv[1]) / "src/slic3r/Utils/Flashforge.cpp"
original = source.read_text()
start = original.index("std::vector<std::string> get_discovery_broadcast_addresses()")
end = original.index("\n}", start) + 2
modified = original[:start] + """std::vector<std::string> get_discovery_broadcast_addresses()
{
    return {"127.0.0.1"};
}""" + original[end:]
modified = modified.replace('#include "Flashforge.hpp"', '#include "slic3r/Utils/Flashforge.hpp"')
for header in ("PrintHost.hpp", "Http.hpp", "TCPConsole.hpp", "SerialMessage.hpp", "SerialMessageType.hpp"):
    modified = modified.replace(f'#include "{header}"', f'#include "slic3r/Utils/{header}"')
(Path(sys.argv[2]) / source.name).write_text(modified)
