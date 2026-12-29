"""Loopback Moonraker for the native desktop flow."""
import base64
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import socket
import struct
import threading
from urllib.parse import unquote


class Printer(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, root, resources):
        super().__init__(("127.0.0.1", 0), Request)
        self.state = "standby"
        self.calls = []
        self.upload = b""
        self.close_frame = False
        self.errors = []
        data = root / "OrcaSlicer"
        profiles = data / "system"
        profiles.mkdir(parents=True)
        for entry in ["Voron", "Voron.json", "OrcaFilamentLibrary", "OrcaFilamentLibrary.json"]:
            source = resources / "profiles" / entry
            if source.exists():
                (profiles / entry).symlink_to(source)
        preset = "Voron 2.4 250 0.4 nozzle"
        (data / "OrcaSlicer.conf").write_text(json.dumps({
            "app": {"version": "2.5.5"},
            "presets": {
                "machine": preset, "process": "0.20mm Standard @Voron",
                "filament": "Generic PLA @System", "physical_printer": "Loopback * " + preset,
            },
        }))
        physical = data / "physical_printer"
        physical.mkdir()
        (physical / "Loopback.json").write_text(json.dumps({
            "type": "machine", "name": "Loopback", "preset_names": [preset],
            "host_type": "moonraker", "print_host": f"127.0.0.1:{self.server_port}",
            "printhost_apikey": "loopback-key",
        }))
        threading.Thread(target=self.serve_forever, daemon=True).start()


class Request(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def answer(self, value, code=200):
        data = json.dumps(value).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(data)
        self.close_connection = True

    def status(self):
        return {
            "print_stats": {"state": self.server.state, "filename": "Loopback.gcode",
                            "total_duration": 1200, "print_duration": 480},
            "virtual_sdcard": {"progress": .45},
            "extruder": {"temperature": 218.5, "target": 220},
            "heater_bed": {"temperature": 54.5, "target": 55},
            "fan": {"speed": .5},
        }

    def do_GET(self):
        if self.headers.get("X-Api-Key") != "loopback-key":
            return self.answer({"error": "key"}, 401)
        path = unquote(self.path)
        if path == "/websocket":
            return self.websocket()
        if path == "/server/info":
            result = {"machine_name": "Moonraker Loopback", "klippy_state": "ready", "moonraker_version": "v0.9.3"}
        elif path == "/server/database/item?namespace=lane_data":
            result = {"value": {"lane0": {"lane": "0", "color": "#00BB77", "material": "PLA", "filament_id": "GFL99"},
                                "lane3": {"lane": "3", "color": "", "material": ""}}}
        elif path == "/printer/objects/list":
            result = {"objects": [*self.status(), "probe"]}
        elif path == "/server/files/directory?path=gcodes":
            result = {"disk_usage": {"free": 1048576}}
        elif path.startswith("/printer/objects/query?print_stats&"):
            result = {"status": self.status()}
        else:
            return self.answer({"error": path}, 404)
        self.answer({"result": result})

    def do_POST(self):
        if self.headers.get("X-Api-Key") != "loopback-key":
            return self.answer({"error": "key"}, 401)
        body = self.rfile.read(int(self.headers["Content-Length"]))
        if self.path == "/server/files/upload":
            self.server.upload = body
        else:
            args = json.loads(body)
            self.server.calls.append((self.path, args))
            if self.path == "/printer/print/start":
                self.server.state = "printing"
            elif self.path == "/printer/gcode/script":
                self.server.state = {"PAUSE": "paused", "RESUME": "printing", "CANCEL_PRINT": "cancelled"}[args["script"]]
            else:
                return self.answer({"error": self.path}, 404)
        self.answer({"result": "ok"})

    def read_frame(self):
        head = self.connection.recv(2, socket.MSG_WAITALL)
        if len(head) != 2:
            raise EOFError
        opcode, size = head[0] & 15, head[1] & 127
        if size >= 126:
            size = int.from_bytes(self.connection.recv(2 if size == 126 else 8, socket.MSG_WAITALL), "big")
        mask = self.connection.recv(4, socket.MSG_WAITALL)
        data = self.connection.recv(size, socket.MSG_WAITALL) if size else b""
        return opcode, bytes(c ^ mask[i % 4] for i, c in enumerate(data))

    def frame(self, opcode, data):
        size = len(data)
        length = bytes([size]) if size < 126 else b"\x7e" + struct.pack(">H", size)
        self.connection.sendall(bytes([0x80 | opcode]) + length + data)

    def webpage_status(self, data):
        self.frame(1, json.dumps(data).encode())

    def websocket(self):
        key = self.headers["Sec-WebSocket-Key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
        self.send_response(101)
        self.send_header("Upgrade", "websocket")
        self.send_header("Connection", "Upgrade")
        self.send_header("Sec-WebSocket-Accept", base64.b64encode(hashlib.sha1(key.encode()).digest()).decode())
        self.end_headers()
        self.close_connection = True
        try:
            for method in ["server.connection.identify", "printer.objects.subscribe"]:
                _, body = self.read_frame()
                assert json.loads(body)["method"] == method
            self.webpage_status({"id": 1, "result": {"status": self.status()}})
            state = self.server.state
            self.connection.settimeout(.1)
            while True:
                if state != self.server.state:
                    state = self.server.state
                    self.webpage_status({"method": "notify_status_update", "params": [self.status()]})
                try:
                    opcode, body = self.read_frame()
                except TimeoutError:
                    continue
                if opcode == 8:
                    self.server.close_frame = True
                    self.frame(8, body)
                    return
                if opcode == 9:
                    self.frame(10, body)
        except (ConnectionError, EOFError):
            pass
        except Exception as error:
            self.server.errors.append(str(error))
