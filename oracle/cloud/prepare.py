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
