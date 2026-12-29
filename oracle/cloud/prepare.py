"""Use the pinned cloud methods with a loopback transport and no desktop session."""
import re
import sys
from pathlib import Path

reference = Path(sys.argv[1]) / "src/slic3r/Utils"
out = Path(sys.argv[2])
source = (reference / "OrcaCloudServiceAgent.cpp").read_text()
header = (reference / "OrcaCloudServiceAgent.hpp").read_text()
def method(signature):
    start = source.index(signature)
    return source[start:source.index("\n}", start) + 2]

out.joinpath("types.inc").write_text(header[header.index("struct ProfileUpsert {"):header.index("#endif // ORCA_SYNC_STRUCTS_DEFINED")])
methods = [
    "std::string base64url_encode", "bool base64url_decode", "std::vector<unsigned char> random_bytes",
    "std::vector<unsigned char> sha256_bytes", "std::string hmac_sha256_hex", "bool aes256gcm_encrypt",
    "bool aes256gcm_decrypt", "std::string OrcaCloudServiceAgent::generate_uuid_for_setting_id",
    "int OrcaCloudServiceAgent::sync_pull", "SyncPushResult OrcaCloudServiceAgent::sync_push",
    "int OrcaCloudServiceAgent::delete_setting_as",
    "std::string resolve_display_name", "bool OrcaCloudServiceAgent::http_post_token",
    "bool OrcaCloudServiceAgent::set_user_session(const json&",

]
out.joinpath("methods.inc").write_text("\n".join(re.findall(r"^constexpr .* ORCA_SYNC_.*?;", source, re.M)) +
    "\n" + "\n".join(method(signature) for signature in methods))
updater = (reference / "PresetUpdater.cpp").read_text()
a = updater.index("        bool version_match =")
b = updater.index("        if (version_match && (current_version < online_version))", a)
out.joinpath("version.inc").write_text(updater[a:b] + "        return version_match && (current_version < online_version);")

app = (reference.parent / "GUI" / "GUI_App.cpp").read_text()
begin = app.index("Semver get_version(const std::string&")
end = app.index("namespace", begin)
release = app[begin:end]
begin = app.index("struct UpdaterQuery")
end = app.index("std::string detect_updater_os_info()", begin)
release += app[begin:end]
begin = app.index("std::string encode_uri_component")
end = app.index("std::optional<std::vector<unsigned char>> load_signature_key()", begin)
release += app[begin:end]
begin = app.index("std::string extract_path_from_url")
end = app.index("} // namespace", begin)
release += app[begin:end].replace("const auto& key = get_signature_key();", "const auto& key = test_signing_key;")
release = release.replace("std::to_string(now.time_since_epoch().count())", '"1700000000000"')
begin = app.index("    const std::string query_string = build_updater_query(query);")
end = app.index("\n    http.perform();", begin) + len("\n    http.perform();")
body = app[begin:end].replace("http.perform();", "http.perform_sync();")
body = body.replace("[this, by_user, check_stable_only]", "[&]")
body = body.replace("if (by_user != 0)\n                    this->no_new_version();", "")
body = body.replace("SoftFever_VERSION", "query.version")
start = body.index("            wxCommandEvent* evt")
stop = body.index("          } catch", start)
body = body[:start] + body[stop:]
release += """
json reference_release(const json& input) {
    const auto endpoint = input.at("endpoint").get<std::string>();
    if (endpoint.rfind("http://127.0.0.1:", 0) != 0 || endpoint.find_first_not_of("0123456789", 17) != std::string::npos)
        throw std::runtime_error("Expected numeric loopback endpoint");
    auto version_check_url = endpoint + "/latest?channel=demo";
    bool check_stable_only = input.at("stable");
    test_signing_key = std::nullopt;
    if (input.value("signed", false)) test_signing_key = std::vector<unsigned char>{'m','o','c','k'};
    UpdaterQuery query{input.value("iid", ""), input.at("current"), "linux", "x86_64", input.value("os_info", "")};
    struct { std::string url, version_str, description; bool force_upgrade{}; } version_info;
""" + body + """
    if (version_info.version_str.empty()) return nullptr;
    return {{"url", version_info.url}, {"version", version_info.version_str}, {"description", version_info.description}};
}
"""
release = release.replace('<< format("Error getting: `%1%`: HTTP %2%, %3%", "check_new_version_sf", http_status,\n                                             error)', '<< error')
release = '#include <boost/property_tree/json_parser.hpp>\n#include <regex>\nstatic std::optional<std::vector<unsigned char>> test_signing_key;\n' + release
out.joinpath("release.inc").write_text(release)
