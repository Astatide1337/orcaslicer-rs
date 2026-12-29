#!/usr/bin/env python3
"""Replay reference hosts and the Rust host example against one script at a time."""
import argparse
import base64
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import random
import re
import socketserver
import ssl
import subprocess
import tempfile
import time
from threading import Thread

HEADERS = {
    "accept", "accept-language", "authorization", "content-type", "content-length", "expect",
    "host", "user-agent", "x-api-key", "print-after-upload", "overwrite",
}


def observe(command, case, source, tls=None):
    requests = []
    replies = iter(case["replies"])

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.0"

        def log_message(self, *_):
            pass

        def handle_request(self):
            headers = {k.lower(): v for k, v in self.headers.items() if k.lower() in HEADERS}
            body = self.rfile.read(int(headers.get("content-length", "0")))
            boundary = re.search(r"boundary=([^ ;]+)", headers.get("content-type", ""))
            if case["host"] == "esp3d" and self.path == "/upload_serial":
                headers["connection"] = self.headers.get("Connection")
            if boundary:
                token = boundary[1].encode("ascii")
                headers["content-type"] = headers["content-type"].replace(boundary[1], "<boundary>")
                # Replace boundary delimiters only and retain the original length header.
                body = re.sub(rb"(?:\A|(?<=\r\n))--" + re.escape(token) + rb"(?=\r\n|--\r\n)", b"--<boundary>", body)
            requests.append([self.command, self.path, headers, base64.b64encode(body).decode("ascii")])
            status, response = next(replies, (500, "unexpected request"))
            if case["operation"] == "timeout":
                time.sleep(1.2)
            response = response.encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Length", str(len(response)))
            self.end_headers()
            try:
                self.wfile.write(response)
            except (BrokenPipeError, ConnectionResetError):
                if case["operation"] != "timeout":
                    raise

        do_GET = do_POST = do_PUT = handle_request

    class Console(socketserver.StreamRequestHandler):
        def handle(self):
            self.connection.settimeout(2)
            line = self.rfile.readline(1024)
            requests.append(["tcp", base64.b64encode(line).decode("ascii")])
            self.wfile.write(b"busy\n Ok \r\n")

    if case["host"] == "mks":
        server_context = socketserver.ThreadingTCPServer(("127.0.0.1", 8080), Console, bind_and_activate=False)
        server_context.allow_reuse_address = True
        server_context.server_bind()
        server_context.server_activate()
    else:
        server_context = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    with server_context as server:
        if tls:
            certificate, key, ca = tls
            ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            ctx.load_cert_chain(certificate, key)
            server.socket = ctx.wrap_socket(server.socket, server_side=True)
        else:
            ca = ""
        thread = Thread(target=server.serve_forever, args=(0.01,), daemon=True)
        thread.start()
        try:
            port = server.server_address[1]
            environment = {k: v for k, v in os.environ.items() if "proxy" not in k.lower()}
            environment.pop("DISPLAY", None)
            environment.pop("WAYLAND_DISPLAY", None)
            environment["HOME"] = str(source.parent)
            scheme = "https" if tls else "http"
            output = subprocess.run([
                command, case["host"], f"{scheme}://127.0.0.1:{port}{case.get('prefix', '')}",
                case.get("api_key", ""), case["operation"], str(source),
                case.get("name", ""), case.get("storage", ""), case.get("plate", ""),
                case.get("cancel", ""), ca,
            ], env=environment, text=True, capture_output=True, timeout=15)
            if output.returncode:
                raise RuntimeError(f"{case['label']}: {command} exited {output.returncode}\n{output.stderr}")
            result = json.loads(output.stdout.splitlines()[-1])
        finally:
            server.shutdown()
            thread.join()
    for request in requests:
        if len(request) > 2 and request[2].get("host") == f"127.0.0.1:{port}":
            request[2]["host"] = "127.0.0.1:<port>"
    return {"result": result, "requests": requests}


def generated(seed, count):
    rng = random.Random(seed)
    for number in range(count):
        host = rng.choice(["octoprint", "moonraker"])
        operation, scenario = rng.choice([
            ("test", "valid"), ("test", "invalid"), ("test", "mismatch"), ("test", "auth"),
            ("storages", "valid"), ("upload", "valid"), ("upload", "error"),
            ("print", "fallback"), ("print", "queue"), ("upload", "cancel"),
        ])
        if operation == "storages":
            host = "moonraker"
        if host == "octoprint":
            version = [200, '{"api":"0.1","text":"OctoPrint 1.11.0"}']
        else:
            version = [200, '{"result":{"klippy_state":"shutdown"}}']
        replies = [version]
        if scenario == "auth":
            replies = [[401, "invalid key"]]
        elif scenario == "invalid":
            # Moonraker exposes the Boost parser diagnostic. Exercise the common case here.
            replies = [[200, "<error>"]] if host == "octoprint" else [[200, "[]"]]
        elif scenario == "mismatch":
            replies = [[200, '{"api":123,"text":"Other printer"}']]
        if operation == "storages":
            replies = [[200, '{"result":[{"name":"gcodes","permissions":"rw"},{"name":"logs","permissions":"r"},{},{"name":"other","permissions":"rwd"}]}']]
        if operation in ("upload", "print"):
            if scenario == "error":
                replies.append([409, '{"error":{"code":409,"message":"Conflict","traceback":"HTTP 409: Conflict (File already exists)\\n"}}'])
            elif scenario == "fallback":
                replies += [[201, '{"item":{"path":"renamed/fíle \\"with quote\\".gcode"},"print_started":false}'], [204, ""]]
            elif scenario == "queue":
                replies.append([201, '{"print_queued":true}'])
            else:
                replies.append([201, "{}"])
        name = "".join(rng.choices("abcdàè東京 🐙\"ß-ü'", k=rng.randint(1, 18))) + ".gcode"
        yield dict(host=host, operation=operation, replies=replies,
                   name=rng.choice(["", "jobs/", "démo/sub directory/"]) + name,
                   storage=rng.choice(["", "other"]), plate=rng.choice(["", "1", "12"]),
                   api_key=rng.choice(["", "mock-token", "mock-xyz"]),
                   prefix=rng.choice(["", "/printer", "/printer/"]),
                   cancel="cancel" if scenario == "cancel" else "",
                   label=f"{seed}:{number} {host} {operation} {scenario}")


def additional(seed):
    rng = random.Random(seed ^ 3851)
    for host, text in [
        ("astrobox", "AstroBox v1"), ("repetier", "Repetier-Server"),
        ("prusalink", "PrusaLink"), ("prusaconnect", "PrusaLink"), ("sl1", "Prusa SLA"),
    ]:
        for operation in ["test", "upload", "print", "queue", "put", "put_print", "http_error"]:
            if operation == "queue" and host != "prusaconnect":
                continue
            if operation.startswith("put") and host not in ("prusalink", "prusaconnect", "sl1"):
                continue
            version = {"software": text} if host == "repetier" else {"api": "1", "text": text}
            if operation.startswith("put"):
                version["capabilities"] = {"upload-by-put": True}
            replies = [(200, json.dumps(version))]
            if operation != "test":
                replies.append((202, "retained from server") if operation != "http_error" else (403, "refused"))
            wire_operation = {"put": "upload", "put_print": "print", "http_error": "upload"}.get(operation, operation)
            yield dict(host=host, operation=wire_operation, replies=replies, api_key=rng.choice(["", "mock-local"]),
                       name='folder é/子 "first".gcode', storage=rng.choice(["", "/local"]) if host.startswith("prusa") else "",
                       plate="13", prefix="/prefix/", label=f"{host} {operation}")
    yield dict(host="repetier", operation="groups", replies=[(200, '{"groupNames":["#","A","é"]}')],
               label="repetier groups")
    yield dict(host="repetier", operation="printers", replies=[(200, '{"data":[{"slug":"A"},{"slug":"B"}]}')],
               label="repetier printers")
    yield dict(host="prusalink", operation="storages", replies=[(200, '{"storage_list":[{"path":"/local","name":"Internal"},{"path":"/usb","name":"USB","ro":true},{"path":"/sd","free_space":"0"},{"path":"/remote","available":false}]}')],
               label="prusalink writable storage")
    yield dict(host="prusalink", operation="storages", replies=[(501, "unsupported")],
               label="prusalink absent storage endpoint")


def extra_protocols():
    for operation in ("test", "upload", "print", "printers"):
        replies = [(200, "version")] if operation == "test" else [(200, "version"), (201, "{}")]
        if operation == "printers":
            replies = [(200, '[{"name":"A","id":5},{"name":"B","id":"9"}]')]
        yield dict(host="obico", operation=operation, replies=replies, api_key="mock-bearer",
                   name='jobs/my é"file.gcode', label=f"obico {operation}")
    for operation in ("test", "upload", "print"):
        replies = [(200, "ok")] if operation != "print" else [(201, "uploaded"), (200, "ok"), (200, "ok")]
        yield dict(host="esp3d", operation=operation, replies=replies, name="jobs/世界éabcdef.gcode",
                   label=f"esp3d {operation}")
    yield dict(host="octoprint", operation="timeout", replies=[(200, '{"api":"1"}')], label="HTTP total timeout")


def device_cases():
    yield dict(host="mks", operation="test", replies=[], label="MKS console M105")
    yield dict(host="flashair", operation="test", replies=[(200, "1")], label="FlashAir enabled")
    yield dict(host="flashair", operation="test", replies=[(200, "0")], label="FlashAir disabled")
    yield dict(host="flashair", operation="upload", name="jobs/子 quote \".gcode", label="FlashAir upload",
               replies=[(200, "1"), (200, "SUCCESS"), (200, "Success"), (200, "Success")])
    yield dict(host="flashair", operation="upload", name="jobs/gcode.gcode", label="FlashAir refusal",
               replies=[(200, "1"), (200, "SUCCESS"), (200, "error")])


def duet_cases():
    for operation in ("test", "upload", "print", "simulate"):
        for firmware in ("rrf", "dsf"):
            replies = [(200, '{"err":0}')] if firmware == "rrf" else [(404, ""), (200, "{}")]
            if operation != "test":
                replies.append((201, '{"err":0}'))
            if operation in ("print", "simulate"):
                replies.append((200, "ok"))
            if firmware == "rrf":
                replies.append((200, '{"err":0}'))
            yield dict(host="duet", operation=operation, replies=replies, name="jobs/pláté 5.gcode",
                       api_key="mock &pass", label=f"duet {firmware} {operation}")


def make_certificates(directory):
    ca = directory / "ca.pem"
    ca_key = directory / "ca.key"
    certificate = directory / "printer.pem"
    printer_key = directory / "printer.key"
    csr = directory / "printer.csr"
    extensions = directory / "extensions.ini"

    def openssl(*options):
        subprocess.run(["openssl", *options], check=True, capture_output=True)

    openssl("req", "-new", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2",
            "-subj", "/CN=Loopback Test CA", "-keyout", ca_key, "-out", ca)
    openssl("req", "-new", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=Dummy printer",
            "-keyout", printer_key, "-out", csr)
    for name, ip in (("matching", "127.0.0.1"), ("wrong-name", "127.0.0.2")):
        extensions.write_text(f"basicConstraints=CA:FALSE\nsubjectAltName=IP:{ip}\n")
        openssl("x509", "-req", "-in", csr, "-CA", ca, "-CAkey", ca_key, "-CAcreateserial",
                "-days", "2", "-extfile", extensions, "-out", certificate)
        yield name, (certificate, printer_key, ca)
        if name == "matching":
            yield "untrusted", (certificate, printer_key, "")


def tls_checks(args, source):
    case = dict(host="octoprint", operation="test", replies=[(200, '{"api":"1"}')], label="TLS connection")
    for scenario, tls in make_certificates(source.parent):
        actual = observe(args.rust, case, source, tls)
        prior = observe(args.reference, case, source, tls) if args.reference else None
        if scenario == "matching":
            assert actual["result"]["ok"] and len(actual["requests"]) == 1, actual
            if prior:
                assert actual == prior, (actual, prior)
        else:
            assert not actual["result"]["ok"] and not actual["requests"], actual
            if prior:
                assert prior["result"]["ok"] and len(prior["requests"]) == 1, prior
        print(f"TLS {scenario}: {'accepted' if actual['result']['ok'] else 'rejected'}")


def compare(args, source):
    fixtures = Path(__file__).with_name("fixtures.json")
    if args.reference:
        cases = list(generated(args.seed, args.count))
        if args.additional:
            cases += list(additional(args.seed))
        if args.extra_protocols:
            cases += list(extra_protocols())
        if args.duet:
            cases += list(duet_cases())
        if args.devices:
            cases += list(device_cases())
        results = [(case, None) for case in cases]
    else:
        results = json.loads(fixtures.read_text())
    verified = []
    differences = 0
    for case, expected in results:
        if args.reference:
            if case["host"] in ("duet", "flashair"):
                now = time.time()
                if now % 1 > 0.2:
                    time.sleep(1 - now % 1)
            expected = observe(args.reference, case, source)
        actual = observe(args.rust, case, source)
        if case["host"] not in ("duet", "flashair", "mks"):
            verified.append((case, expected))
        if actual != expected:
            differences += 1
            if differences <= 5:
                print(json.dumps({"case": case, "expected": expected, "actual": actual}, ensure_ascii=False))
    print(f"{len(results) - differences}/{len(results)} host cases matched")
    if differences:
        raise SystemExit(1)
    if args.record:
        fixtures.write_text(json.dumps(verified, ensure_ascii=False, indent=2) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference")
    parser.add_argument("--rust", required=True)
    parser.add_argument("--seed", type=int, default=1555)
    parser.add_argument("--count", type=int, default=100)
    parser.add_argument("--record", action="store_true")
    parser.add_argument("--additional", action="store_true")
    parser.add_argument("--extra-protocols", action="store_true")
    parser.add_argument("--tls", action="store_true")
    parser.add_argument("--duet", action="store_true")
    parser.add_argument("--devices", action="store_true", help="Includes the MKS console bound to loopback port 8080")
    args = parser.parse_args()
    if args.record and not args.reference:
        parser.error("--record requires --reference")
    with tempfile.TemporaryDirectory(prefix="agent-hosts-", dir=os.environ.get("ORCA_HOSTS_TMP")) as directory:
        source = Path(directory) / "print.gcode"
        source.write_bytes(b"; loopback fixture\nG28\nG1 X1 Y2\n")
        compare(args, source)
        if args.tls:
            tls_checks(args, source)


if __name__ == "__main__":
    main()
