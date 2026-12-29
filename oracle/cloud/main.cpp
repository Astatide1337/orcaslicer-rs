#include "slic3r/Utils/Http.hpp"
#include "libslic3r/Semver.hpp"
#include "libslic3r/PresetBundle.hpp"
#include "libslic3r/Utils.hpp"
#include <filesystem>
#include <nlohmann/json.hpp>
#include <boost/log/trivial.hpp>
#include <boost/log/core.hpp>
#include <boost/format.hpp>
#include <boost/beast/core/detail/base64.hpp>
#include <boost/uuid/name_generator_sha1.hpp>
#include <boost/uuid/string_generator.hpp>
#include <boost/uuid/uuid_io.hpp>
#include <openssl/evp.h>
#include <openssl/hmac.h>
#include <openssl/rand.h>
#include <openssl/sha.h>
#include <iostream>
#include <random>
#include <mutex>

using json = nlohmann::json;
using Slic3r::Http;
using Slic3r::Semver;
#include "types.inc"

constexpr int BAMBU_NETWORK_SUCCESS = 0;
constexpr int BAMBU_NETWORK_ERR_GET_SETTING_LIST_FAILED = -1;
constexpr int BAMBU_NETWORK_ERR_INVALID_RESULT = -2;
constexpr int BAMBU_NETWORK_ERR_DEL_SETTING_FAILED = -3;

bool is_uuid(const std::string& value)
{
    if (value.size() != 36) return false;
    try { boost::uuids::string_generator()(value); return true; }
    catch (...) { return false; }
}

std::string get_json_string_field(const json& body, const std::string& key)
{
    return body.is_object() && body.contains(key) && body[key].is_string() ? body[key].get<std::string>() : "";
}

namespace auth_constants { constexpr auto TOKEN_PATH = "/auth/v1/token"; }
struct OrcaCloudServiceAgent {
    std::string auth_base_url;
    std::mutex headers_mutex;
    std::recursive_mutex state_mutex;
    std::map<std::string, std::string> extra_headers{{"apikey","mock-key"}};
    std::map<std::string, std::string> auth_headers;
    std::function<void(bool, const std::string&)> on_login_complete_handler;
    json session;
    bool http_post_token(const std::string&, std::string*, unsigned*, const std::string&);
    bool set_user_session(const json&, bool);
    bool set_user_session(const std::string&, const std::string& id, const std::string& username,
                          const std::string& nickname, const std::string& avatar, const std::string&) {
        session = {{"user",id},{"username",username},{"nickname",nickname},{"avatar",avatar}};
        return true;
    }
    std::string base;
    SyncState sync_state;
    static std::string generate_uuid_for_setting_id(const std::string&, const std::string&);
    int sync_pull(std::function<void(const SyncPullResponse&)>, std::function<void(int, const std::string&)>);
    SyncPushResult sync_push(const std::string&, const std::string&, const json&, const std::string&, bool);
    int delete_setting_as(const std::string&, const std::string&);
    void clear_sync_state() { sync_state = {}; }
    void invoke_http_error_callback(int, const std::string&) {}
    int request(Http http, std::string* body, unsigned* status) {
        int result = -1;
        http.header("Authorization", "Bearer mock-token").timeout_max(30)
            .on_complete([&](std::string value, unsigned code) { *body = value; *status = code; result = 0; })
            .on_error([&](std::string value, std::string, unsigned code) { *body = value; *status = code; })
            .perform_sync();
        return result;
    }
    int http_get(const std::string& path, std::string* body, unsigned* status) {
        return request(Http::get(base + path), body, status);
    }
    int http_post(const std::string& path, const std::string& send, std::string* body, unsigned* status) {
        auto http = Http::post(base + path);
        http.header("Content-Type", "application/json").set_post_body(send);
        return request(std::move(http), body, status);
    }
    int http_delete(const std::string& path, std::string* body, unsigned* status, const std::string&) {
        return request(Http::del(base + path), body, status);
    }
};

#include "methods.inc"

bool candidate(Semver current_version, Semver online_version, bool check_patch)
{
#include "version.inc"
}

json profile(const ProfileUpsert& item)
{
    return {{"id",item.id},{"name",item.name},{"updated_time",item.updated_time},
            {"created_time",item.created_time},{"content",item.content}};
}

#include "release.inc"

json replay(const json& input)
{
    const auto op = input.at("op").get<std::string>();
    if (op == "profile_conflict") {
        const std::string root = input["scratch"];
        if (root.find("/tmp/") != 0) throw std::runtime_error("Expected an isolated profile folder");
        Slic3r::set_data_dir(root);
        Slic3r::PresetBundle bundle;
        Slic3r::PresetsConfigSubstitutions substitutions;
        std::map<std::string,std::string> removed;
        json states = json::array();
        for (const auto& row : input["profiles"]) {
            const std::string name = row.at("name");
            std::map<std::string,std::string> fields{{"version","02.05.00.01"},{"type","print"},
                {"name",name},{"user_id","mock"},{"setting_id",row.at("id")},{"inherits",row.value("parent","")},
                {"updated_time",std::to_string(row.at("time").get<int>())},
                {"wall_loops",std::to_string(row.at("walls").get<int>())}};
            bundle.prints.load_user_preset(name, fields, substitutions,
                Slic3r::ForwardCompatibilitySubstitutionRule::Enable,
                Slic3r::PresetOrigin(Slic3r::PresetOrigin::Kind::User));
            bundle.prints.save_user_presets(root,"process",removed);
            const auto* preset = bundle.prints.find_preset(name, false, true);
            if (!preset) {
                states.push_back(nullptr);
                continue;
            }
            states.push_back({{"id",preset->setting_id},{"time",preset->updated_time},{"sync",preset->sync_info},
                {"walls",preset->config.opt_int("wall_loops")},
                {"path",std::filesystem::path(preset->file).lexically_relative(root).generic_string()}});
        }
        return states;
    }
    if (op == "id")
        return OrcaCloudServiceAgent::generate_uuid_for_setting_id(input["name"], input["user"]);
    if (op == "release") return reference_release(input);
    if (op == "version")
        return candidate(*Semver::parse(input["current"].get<std::string>()),
                         *Semver::parse(input["offered"].get<std::string>()), input["patch"]);
    if (op == "seal" || op == "open") {
        const auto key = sha256_bytes("mock-host:mock-user");
        std::string out;
        if (op == "seal") {
            if (!aes256gcm_encrypt(input["secret"], key, out)) return nullptr;
            return "v2:" + hmac_sha256_hex(out, key) + ":" + out;
        }
        const std::string envelope = input["sealed"];
        if (envelope.size() < 68 || envelope.substr(0,3) != "v2:" || envelope[67] != ':') return nullptr;
        const auto payload = envelope.substr(68);
        if (hmac_sha256_hex(payload, key) != envelope.substr(3, 64)) return nullptr;
        return aes256gcm_decrypt(payload, key, out) ? json(out) : json();
    }
    OrcaCloudServiceAgent agent;
    agent.base = input.at("endpoint");
    if (agent.base.rfind("http://127.0.0.1:", 0) != 0 || agent.base.find_first_not_of("0123456789", sizeof("http://127.0.0.1:") - 1) != std::string::npos)
        throw std::runtime_error("Expected numeric loopback endpoint");
    if (op == "pkce" || op == "refresh_token") {
        agent.auth_base_url = agent.base;
        json body = op == "pkce" ? json{{"auth_code",input.at("code")},{"code_verifier",input.at("verifier")}}
                                 : json{{"refresh_token",input.at("token")}};
        unsigned status = 0;
        std::string response;
        agent.http_post_token(body.dump(), &response, &status, agent.base + auth_constants::TOKEN_PATH + "?grant_type=" + op);
        if (status < 200 || status >= 300) return {{"status",status}};
        const auto reply = json::parse(response, nullptr, false);
        return agent.set_user_session(reply, false) ? agent.session : json();
    }
    if (op == "pull") {
        agent.sync_state.last_sync_timestamp = input.value("cursor", 0);
        json result;
        agent.sync_pull([&](const SyncPullResponse& resp) {
            json upserts = json::array();
            for (const auto& entry : resp.upserts) upserts.push_back(profile(entry));
            result = {{"next_cursor",resp.next_cursor},{"upserts",upserts},{"deletes",resp.deletes}};
        }, [&](int code, const std::string&) { result = {{"status",code}}; });
        return result;
    }
    if (op == "push") {
        auto push = agent.sync_push(input["id"], input["name"], input["content"], input["cursor"], input["force"]);
        if (push.success) return {{"Updated",push.new_updated_time}};
        if (push.http_code == 409) return {{"Conflict",{{"code",push.conflict_code},
            {"server",push.server_version.id.empty() ? json() : profile(push.server_version)},
            {"server_deleted",push.server_deleted}}}};
        if (push.http_code == 200) return nullptr;
        return {{"status",push.http_code}};
    }
    return agent.delete_setting_as("", input["id"]) == 0;
}

int main()
{
    boost::log::core::get()->set_logging_enabled(false);
    std::string line;
    while (std::getline(std::cin, line))
        std::cout << replay(json::parse(line)).dump() << '\n';
}
