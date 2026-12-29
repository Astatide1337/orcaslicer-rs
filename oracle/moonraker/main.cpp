// The comparison script appends the original function definitions verbatim.
#include <algorithm>
#include <atomic>
#include <mutex>
#include <chrono>
#include <cstdint>
#include <iostream>
#include <set>
#include <string>
#include <boost/algorithm/string/case_conv.hpp>
#include <nlohmann/json.hpp>

struct DevStorage { enum { NO_SDCARD, HAS_SDCARD_NORMAL }; };
struct MoonrakerPrinterAgent {
    nlohmann::json status_cache;
    std::set<std::string> available_objects;
    std::atomic<bool> has_storage{false};
    bool queries_free_space() const { return true; }
    std::recursive_mutex payload_mutex;
    void update_status_cache(const nlohmann::json&);
    nlohmann::json build_print_payload_locked() const;
};

int main() {
    for (std::string line; std::getline(std::cin, line);) {
        auto input = nlohmann::json::parse(line);
        MoonrakerPrinterAgent agent;
        agent.available_objects = input["objects"].get<std::set<std::string>>();
        agent.has_storage = input["storage"].get<bool>();
        for (const auto& update : input["updates"])
            agent.update_status_cache(update);
        auto report = agent.build_print_payload_locked();
        report.erase("t_utc");
        std::cout << report.dump() << '\n';
    }
}
