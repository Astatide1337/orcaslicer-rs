#!/usr/bin/env python3
"""Replay reference hosts and the Rust host example against one script at a time."""
import argparse
from contextlib import ExitStack
import base64
import hashlib
import struct
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import random
import re
import socket
import socketserver
import ssl
import subprocess
import tempfile
import time
import uuid
from threading import Thread

HEADERS = {
    "accept", "accept-language", "authorization", "content-type", "content-length", "expect",
    "host", "user-agent", "x-api-key", "print-after-upload", "overwrite",
}


DIGEST_CHALLENGE = 'Digest realm="mock-printer", nonce="orcaslicer-mock-nonce", qop="auth", algorithm=MD5'


def validate_digest(header, method, path):
    assert header.startswith("Digest ")
    fields = {}
    for key, quoted, plain in re.findall(r'(\w+)= *(?:"([^"]*)"|([^, ]+))', header[7:]):
        fields[key] = quoted or plain
    def md5(value):
        return hashlib.md5(value.encode()).hexdigest()
    assert fields["username"] == "mock-user"
    assert fields["realm"] == "mock-printer"
    assert fields["nonce"] == "orcaslicer-mock-nonce"
    assert fields["uri"] == path
    assert fields["qop"] == "auth" and fields["nc"] == "00000001"
    a1 = md5("mock-user:mock-printer:mock-password")
    a2 = md5(f"{method}:{path}")
    assert fields["response"] == md5(f"{a1}:{fields['nonce']}:00000001:{fields['cnonce']}:auth:{a2}")
    return {key: fields[key] for key in ("username", "realm", "nonce", "uri", "qop", "nc", "algorithm")}


def observe(command, case, source, tls=None):
    requests = []
    replies = iter(case["replies"])

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.0"

        def log_message(self, *_):
            pass

        def handle_request(self):
            selected = HEADERS
            if case["host"] == "flashforge":
                selected = HEADERS | {"serialnumber", "checkcode", "filesize", "printnow", "levelingbeforeprint",
                                      "flowcalibration", "firstlayerinspection", "timelapsevideo",
                                      "usematlstation", "gcodetoolcnt", "materialmappings"}
            headers = {k.lower(): v for k, v in self.headers.items() if k.lower() in selected}
            body = self.rfile.read(int(headers.get("content-length", "0")))
            if case["host"] in ("elegoo-cc2", "elegoo-cc"):
                for k in ("content-range", "x-file-name", "x-file-md5", "x-token"):
                    if k in self.headers:
                        headers[k] = self.headers[k]
            if case.get("digest") and headers.get("authorization"):
                headers["authorization"] = validate_digest(headers["authorization"], self.command, self.path)
            boundary = re.search(r"boundary=([^ ;]+)", headers.get("content-type", ""))
            if case["host"] == "esp3d" and self.path == "/upload_serial":
                headers["connection"] = self.headers.get("Connection")
            if boundary:
                token = boundary[1].encode("ascii")
                headers["content-type"] = headers["content-type"].replace(boundary[1], "<boundary>")
                # Replace boundary delimiters only and retain the original length header.
                body = re.sub(rb"(?:\A|(?<=\r\n))--" + re.escape(token) + rb"(?=\r\n|--\r\n)", b"--<boundary>", body)
            if case["host"] == "elegoo-cc" and boundary:
                def checked_uuid(match):
                    identifier = uuid.UUID(match[2].decode("ascii"))
                    assert identifier.version == 4
                    return match[1] + b"00000000-0000-4000-8000-000000000000"
                body = re.sub(rb'(name="Uuid"\r\n\r\n)([0-9a-f-]{36})', checked_uuid, body)
            requests.append([self.command, self.path, headers, base64.b64encode(body).decode("ascii")])
            status, response = next(replies, (500, "unexpected request"))
            if case["operation"] == "timeout":
                time.sleep(1.2)
            response = response.encode("utf-8")
            self.send_response(status)
            if case.get("digest") and status == 401:
                self.send_header("WWW-Authenticate", DIGEST_CHALLENGE)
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
            self.connection.settimeout(8)
            while line := self.rfile.readline(1024):
                if case["host"] == "flashforge-legacy" and line.endswith(b"\r\n"):
                    line += self.rfile.read(1)
                    assert line.endswith(b"\r\n\n")
                requests.append(["tcp", base64.b64encode(line).decode("ascii")])
                self.wfile.write(b"busy\n Ok \r\n")
                if line.startswith(b"~M28 "):
                    size = int(line.split()[1])
                    payload = self.rfile.read(size)
                    assert len(payload) == size
                    requests.append(["tcp-data", base64.b64encode(payload).decode("ascii")])

    class WebSocket(socketserver.StreamRequestHandler):
        def handle(self):
            self.connection.settimeout(12)
            first = self.rfile.readline(8192).decode("ascii").strip()
            headers = {}
            while line := self.rfile.readline(8192).decode("ascii").strip():
                key, value = line.split(":", 1)
                headers[key.lower()] = value.strip()
            accept = hashlib.sha1((headers["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()
            self.wfile.write(b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: " +
                             base64.b64encode(accept) + b"\r\n\r\n")
            requests.append(["websocket", first, headers["user-agent"], headers["host"]])
            while prefix := self.rfile.read(2):
                if len(prefix) != 2:
                    return
                length = prefix[1] & 127
                if length == 126:
                    length, = struct.unpack("!H", self.rfile.read(2))
                elif length == 127:
                    length, = struct.unpack("!Q", self.rfile.read(8))
                assert length <= 65536 and prefix[1] & 128
                key = self.rfile.read(4)
                message = bytes(byte ^ key[i % 4] for i, byte in enumerate(self.rfile.read(length)))
                opcode = prefix[0] & 15
                if opcode == 8:
                    self.wfile.write(bytes([0x88, len(message)]) + message)
                    return
                assert opcode == 1
                message = message.decode()
                if case["host"] == "elegoo-cc":
                    data = json.loads(message)["Data"]
                    assert uuid.UUID(data["RequestID"]).version == 4
                    assert abs(time.time() * 1000 - data["TimeStamp"]) < 30_000
                    message = re.sub(r'("RequestID":")[0-9a-f-]{36}', r'\g<1>00000000-0000-4000-8000-000000000000', message)
                    message = re.sub(r'("TimeStamp":)\d+', r'\g<1><timestamp>', message)
                requests.append(["ws-text", message])
                response = next(websocket_replies, None)
                if response is not None:
                    payload = response.encode()
                    assert len(payload) < 126
                    self.wfile.write(bytes([0x81, len(payload)]) + payload)

    websocket_replies = iter(case.get("websocket", ()))
    with ExitStack() as stack:
        console = None
        if case["host"] in ("mks", "flashforge-legacy"):
            port = 8080 if case["host"] == "mks" else 8899
            console = stack.enter_context(socketserver.ThreadingTCPServer(
                ("127.0.0.1", port), Console, bind_and_activate=False))
            console.allow_reuse_address = True
            console.server_bind()
            console.server_activate()
            console_thread = Thread(target=console.serve_forever, args=(0.01,), daemon=True)
            console_thread.start()
        ws_server = None
        if case.get("websocket"):
            ws_server = stack.enter_context(socketserver.ThreadingTCPServer(
                ("127.0.0.1", 3030 if case["host"] == "elegoo-cc" else 9999), WebSocket, bind_and_activate=False))
            ws_server.allow_reuse_address = True
            ws_server.server_bind()
            ws_server.server_activate()
            ws_thread = Thread(target=ws_server.serve_forever, args=(0.01,), daemon=True)
            ws_thread.start()
        bind_port = {"mks": 80, "flashforge": 8898, "simplyprint": 443}.get(case["host"], 0)
        if console and not case["replies"]:
            server = console
            thread = console_thread
        else:
            server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", bind_port), Handler))
        if tls:
            certificate, key, ca = tls
            ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            ctx.load_cert_chain(certificate, key)
            server.socket = ctx.wrap_socket(server.socket, server_side=True)
        else:
            ca = ""
        if server is not console:
            thread = Thread(target=server.serve_forever, args=(0.01,), daemon=True)
            thread.start()
        try:
            port = server.server_address[1]
            environment = {k: v for k, v in os.environ.items() if "proxy" not in k.lower()}
            environment.pop("DISPLAY", None)
            environment.pop("WAYLAND_DISPLAY", None)
            environment["HOME"] = str(source.parent)
            scheme = "https" if tls and case["host"] != "simplyprint" else "http"
            if case["host"] in ("simplyprint", "printeros"):
                (source.parent / "simplyprint_oauth.json").write_text(json.dumps({
                    "access_token": "mock-access", "refresh_token": "mock-refresh",
                }))
                (source.parent / "3dprinteros_api_cred.json").write_text(json.dumps({
                    "session": "mock-access", "email": "mock@example.invalid",
                }))
            output = subprocess.run([
                command, case["host"], f"{scheme}://127.0.0.1:{port}{case.get('prefix', '')}",
                case.get("api_key", ""), case["operation"], str(source),
                case.get("name", ""), case.get("storage", ""), case.get("plate", ""),
                case.get("cancel", ""), ca,
            ], env=environment, text=True, capture_output=True, timeout=15)
            if output.returncode:
                raise RuntimeError(f"{case['label']}: {command} exited {output.returncode}\n{output.stderr}")
            result = json.loads(output.stdout.splitlines()[-1])
            # Each independent mock uses an ephemeral port; the UI receives the
            # URL of its own mock. Preserve every byte of the path and query.
            for event in result["events"]:
                prefix = f"http://127.0.0.1:{port}/"
                if event[0] == "open_url" and event[1].startswith(prefix):
                    event[1] = "http://127.0.0.1:<port>/" + event[1][len(prefix):]
        finally:
            server.shutdown()
            thread.join()
            if console is not None and console is not server:
                console.shutdown()
                console_thread.join()
            if ws_server is not None:
                ws_server.shutdown()
                ws_thread.join()
    for request in requests:
        if len(request) > 2 and isinstance(request[2], dict) and request[2].get("host") == f"127.0.0.1:{port}":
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


def fixed_port_cases(seed):
    rng = random.Random(seed)
    for op in ("upload", "print"):
        name = "".join(rng.choices('É漢 job "abc', k=16)) + ".gcode"
        yield dict(host="mks", operation=op, name=name, replies=[(200, '{"err":0}')], label=f"MKS {op}")
    for op, body in [("test", '{"code":0}'), ("upload", '{"code":0}'), ("print", '{"code":0}'),
                     ("upload", '{"err":"9","message":"Device busy"}'), ("print", 'invalid')]:
        name = "".join(rng.choices('É漢 job "a?[b', k=16)) + ".gcode"
        yield dict(host="flashforge", operation=op, api_key="mock-check", name=name,
                   replies=[(200, body)], label=f"Flashforge {op} {body}")


def advanced_cases(seed):
    rng = random.Random(seed)
    for op, model in [("test", "K1"), ("upload", "F009"), ("upload", "K1 Max"), ("print", "K1")]:
        prefix = "jobs/" if model == "F009" else ""
        filename = "".join(rng.choices('abcé漢 " ', k=10)) + ".gcode"
        stored = filename.replace(" ", "_")
        path = "/mnt/UDISK/printer_data/gcodes/" + stored
        yield dict(host="creality", api_key="mock-bearer", operation=op, name=prefix + filename,
                   replies=[(200, json.dumps({"model":model}))]+([(200,"ok")] if op!="test" else []),
                   websocket=[json.dumps({"retGcodeFileInfo2":[{"path":path}]}), "ok"] if op=="print" else [],
                   label=f"Creality {model} {op}")
    for op in ("test", "upload", "print"):
        replies = [(200, "ELEGOO")] + ([(200, '{"code":"000000"}')] if op != "test" else [])
        yield dict(host="elegoo-cc", operation=op, name="jobs/é to print.gcode", replies=replies,
                   websocket=['{"Status":{"CurrentStatus":[0]}}','{"Data":{"Cmd":128,"Data":{"Ack":0}}}'] if op == "print" else [],
                   label=f"Elegoo CC {op}")
        yield dict(host="flashforge-legacy", operation=op, name='jobs/é "to print".gcode',
                   replies=[], label=f"Flashforge legacy {op}")
    for op in ("test", "upload", "print"):
        replies = [(200, '{"error_code":0,"system_info":{"sn":"mock-sn"}}')]
        if op != "test":
            replies.append((200, '{"error_code":0}'))
        yield dict(host="elegoo-cc2", api_key="mock-access", operation=op, name='folder/ëlé " job.gcode',
                   replies=replies, label=f"Elegoo CC2 {op}")
    for op in ("test", "upload", "print"):
        reply = '{"api":"1","text":"PrusaLink","capabilities":{"upload-by-put":true}}'
        replies = [(401, "credentials required"), (200, reply)]
        if op != "test":
            replies += [(401, "credentials required"), (201, "stored")]
        yield dict(host="prusalink-digest", operation=op, name='folder/é " job.gcode',
                   digest=True, replies=replies, label=f"Prusa Digest {op}")
    for op in ("test", "upload"):
        replies = [(200, '"Ultimaker 3"'), (200, '{"message": "authorized"}'), (200, '"ok"')]
        if op == "upload":
            replies = [(200, '{"err":0}'), (401, "credentials required"), (201, '{"err":0}'), (200, "")]
        yield dict(host="ultimaker", operation=op, name='folder/é " job.gcode', digest=True,
                   replies=replies, label=f"UltiMaker {op}")


def cloud_cases(seed):
    rng = random.Random(seed)
    for host, operation in [
        ("simplyprint", "test"), ("simplyprint", "upload"), ("simplyprint", "refresh"),
        ("printeros", "test"), ("printeros", "upload"), ("printeros", "print"),
    ]:
        filename = "".join(rng.choices('abcé漢 " ', k=10)) + ".gcode"
        if host == "simplyprint":
            if operation == "test":
                replies = [(200, '{"scope":"files.temp_upload"}')]
            else:
                replies = [(201, '{"uuid":"dummy-upload"}')]
                if operation == "refresh":
                    replies = [(401, "required"), (200, '{"access_token":"mock-renewed","refresh_token":"mock-refresh2"}')] + replies
        else:
            replies = [(200, '{"result":true}')]
            if operation != "test":
                replies.extend([
                    (200, '{"result":true,"message":[{"name":"Mock Project","id":67}]}'),
                    (200, '{"result":true,"message":[{"description":"Mock Model","id":42}]}'),
                    (200, '{"result":true,"message":{"file_id":73}}'),
                    (200, '{"result":true}'),
                ])
        yield dict(host=host, api_key="mock-access", operation="upload" if operation == "refresh" else operation,
                   name=filename, storage="Mock Project" if host == "printeros" else "",
                   replies=replies, label=f"{host} {operation}")


def cloud_certificates(directory):
    for hostname in ("simplyprint.io", "api.simplyprint.io"):
        addresses = {entry[4][0] for entry in socket.getaddrinfo(hostname, 443)}
        assert addresses == {"127.0.0.1"}, addresses
    ca = directory / "cloud-ca.pem"
    ca_key = directory / "cloud-ca.key"
    certificate = directory / "cloud-printer.pem"
    key = directory / "cloud-printer.key"
    csr = directory / "cloud.csr"
    extensions = directory / "cloud.ini"
    extensions.write_text("basicConstraints=CA:FALSE\nsubjectAltName=DNS:simplyprint.io,DNS:api.simplyprint.io\n")
    def openssl(*options):
        subprocess.run(["openssl", *options], check=True, capture_output=True)
    openssl("req", "-new", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2",
            "-subj", "/CN=Mock CA", "-keyout", ca_key, "-out", ca)
    openssl("req", "-new", "-newkey", "rsa:2048", "-nodes", "-subj", "/CN=Mock printer",
            "-keyout", key, "-out", csr)
    openssl("x509", "-req", "-in", csr, "-CA", ca, "-CAkey", ca_key, "-CAcreateserial",
            "-days", "2", "-extfile", extensions, "-out", certificate)
    return certificate, key, ca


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
    fixtures = args.fixtures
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
        if args.fixed_ports:
            cases += list(fixed_port_cases(args.seed))
        if args.advanced:
            cases += list(advanced_cases(args.seed))
        if args.cloud:
            cases += list(cloud_cases(args.seed))
        results = [(case, None) for case in cases]
    else:
        results = json.loads(fixtures.read_text())
    verified = []
    differences = 0
    cloud_tls = cloud_certificates(source.parent) if args.cloud else None
    for case, expected in results:
        tls = cloud_tls if case["host"] == "simplyprint" else None
        if args.reference:
            if case["host"] in ("duet", "flashair"):
                now = time.time()
                if now % 1 > 0.2:
                    time.sleep(1 - now % 1)
            reference_source = source.with_name("reference.gcode")
            reference_source.write_bytes(source.read_bytes())
            expected = observe(args.reference, case, reference_source, tls)
        actual = observe(args.rust, case, source, tls)
        if case["host"] not in ("duet", "flashair", "mks", "elegoo-cc", "flashforge-legacy"):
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
    parser.add_argument("--fixtures", type=Path, default=Path(__file__).with_name("fixtures.json"))
    parser.add_argument("--rust", required=True)
    parser.add_argument("--seed", type=int, default=1555)
    parser.add_argument("--count", type=int, default=100)
    parser.add_argument("--record", action="store_true")
    parser.add_argument("--additional", action="store_true")
    parser.add_argument("--extra-protocols", action="store_true")
    parser.add_argument("--tls", action="store_true")
    parser.add_argument("--duet", action="store_true")
    parser.add_argument("--cloud", action="store_true", help="Use reference-cloud and local DNS overrides in an isolated namespace")
    parser.add_argument("--advanced", action="store_true", help="Use reference-advanced in an isolated namespace")
    parser.add_argument("--fixed-ports", action="store_true", help="Run only in an isolated network namespace")
    parser.add_argument("--devices", action="store_true", help="Includes the MKS console bound to loopback port 8080")
    args = parser.parse_args()
    if (args.fixed_ports or args.advanced or args.cloud) and {name for _, name in socket.if_nameindex()} != {"lo"}:
        parser.error("Use an isolated network namespace with only loopback for these protocols")
    if args.record and not args.reference:
        parser.error("--record requires --reference")
    with tempfile.TemporaryDirectory(prefix="agent-hosts-", dir=os.environ.get("ORCA_HOSTS_TMP")) as directory:
        source = Path(directory) / "print.gcode"
        source.write_bytes(b"; loopback fixture\nG28\nG1 X1 Y2\n")
        if args.advanced:
            source.write_bytes(b"; loopback fixture\n;START_OF_HEADER\n; generated by OrcaSlicer 20:35:00\n;PRINT.TIME:0\n; estimated printing time (normal mode) = 2m 12s\nG28\n")
        compare(args, source)
        if args.tls:
            tls_checks(args, source)


if __name__ == "__main__":
    main()
