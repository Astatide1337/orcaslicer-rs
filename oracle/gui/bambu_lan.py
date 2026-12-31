"""Loopback Bambu fixture. All listeners and SSDP destinations are 127.0.0.1."""
import argparse
import json
from pathlib import Path
import re
import select
import socket
import ssl
import struct
import subprocess
import threading
import time

IP = "127.0.0.1"
SERIAL = "030LOOPBACK001"
CODE = "82465931"
REPORT = f"device/{SERIAL}/report".encode()
REQUEST = f"device/{SERIAL}/request".encode()
ANNOUNCEMENT = (
    "NOTIFY * HTTP/1.1\r\n"
    f"Location: {IP}\r\nUSN: uuid:{SERIAL}::urn:bambulab-com:device:3dprinter:1\r\n"
    "DevName.bambu.com: Loopback Bambu\r\nDevModel.bambu.com: N2S\r\n"
    "DevConnect.bambu.com: lan\r\nNTS: ssdp:alive\r\n\r\n"
).encode()


def listen(port=0):
    server = socket.socket()
    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    server.bind((IP, port))
    server.listen()
    server.settimeout(.2)
    return server


def field(text):
    return struct.pack("!H", len(text)) + text


def fields(data, count):
    output = []
    for _ in range(count):
        size, = struct.unpack("!H", data[:2])
        output.append(data[2:2 + size])
        data = data[2 + size:]
    return output, data


def packet(stream):
    def read(size):
        result = bytearray()
        while len(result) < size:
            data = stream.read(size - len(result))
            if not data:
                raise EOFError
            result.extend(data)
        return bytes(result)

    header = read(1)[0]
    remaining, multiplier = 0, 1
    for _ in range(4):
        digit = read(1)[0]
        remaining += (digit & 127) * multiplier
        if digit < 128:
            return header, read(remaining)
        multiplier *= 128
    raise ValueError("Invalid MQTT packet")


def send(stream, header, body):
    digits = bytearray([header])
    remaining = len(body)
    while remaining >= 128:
        digits.append(0x80 | remaining % 128)
        remaining //= 128
    stream.sendall(digits + bytes([remaining]) + body)


class Printer:
    def __init__(self, root, udp_port, mqtt_port=0, ftps_port=0):
        self.root = Path(root)
        self.root.mkdir()
        self.contexts = [self.context(name) for name in ("printer", "replacement")]
        self.broker = listen(mqtt_port)
        self.ftp = listen(ftps_port)
        self.stop = threading.Event()
        self.threads = [threading.Thread(target=self.announce, args=(udp_port,), daemon=True)]
        for listener, handle in ((self.broker, self.mqtt), (self.ftp, self.ftps)):
            self.threads.append(threading.Thread(target=self.serve, args=(listener, handle), daemon=True))
        for thread in self.threads:
            thread.start()

    def close(self):
        self.stop.set()
        for thread in self.threads:
            thread.join(2)
        self.broker.close()
        self.ftp.close()

    def context(self, name):
        cert, key = (self.root / f"{name}.{suffix}" for suffix in ("crt", "key"))
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
                        "-nodes", "-subj", f"/CN={SERIAL}", "-addext", f"subjectAltName=DNS:{SERIAL}",
                        "-days", "1", "-keyout", key, "-out", cert],
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.minimum_version = context.maximum_version = ssl.TLSVersion.TLSv1_2
        context.load_cert_chain(cert, key)
        return context

    def mark(self, name):
        return (self.root / name).exists()

    def log(self, name, value):
        with (self.root / name).open("a") as output:
            output.write(json.dumps(value) + "\n")

    def announce(self, port):
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as server:
            server.bind((IP, 0))
            while not self.stop.wait(.15):
                server.sendto(ANNOUNCEMENT, (IP, port))

    def serve(self, listener, handle):
        while not self.stop.is_set():
            try:
                client, _ = listener.accept()
            except socket.timeout:
                continue
            try:
                with client:
                    client.settimeout(.25)
                    context = self.contexts[self.mark("rotate")]
                    with context.wrap_socket(client, server_side=True) as secure:
                        handle(context, secure)
            except (EOFError, ConnectionError, ssl.SSLError):
                pass
            except TimeoutError:
                if not self.stop.is_set():
                    self.log("faults", "Timed out waiting for printer client")

    def mqtt(self, _, secure):
        with secure.makefile("rb", buffering=0) as stream:
            header, body = packet(stream)
            assert header == 0x10 and body[:8] == b"\0\x04MQTT\x04\xc2"
            (client, user, code), tail = fields(body[10:], 3)
            assert client and not tail and user == b"bblp"
            send(secure, 0x20, bytes([0, 0 if code == CODE.encode() else 5]))
            if code != CODE.encode():
                return
            header, body = packet(stream)
            assert header == 0x82 and fields(body[2:], 1) == ([REPORT], b"\x01")
            send(secure, 0x90, body[:2] + b"\x01")
            # Use a separate polling deadline before reading each complete packet.
            secure.settimeout(5)
            while not self.stop.is_set():
                if self.mark("drop"):
                    (self.root / "drop").unlink()
                    return
                if not secure.pending() and not select.select([secure], [], [], .1)[0]:
                    continue
                header, body = packet(stream)
                if header == 0xc0:
                    self.log("pings", True)
                    send(secure, 0xd0, b"")
                    continue
                assert header in (0x30, 0x32)
                (topic,), payload = fields(body, 1)
                assert topic == REQUEST
                if header == 0x32:
                    send(secure, 0x40, payload[:2])
                    payload = payload[2:]
                request = json.loads(payload)
                self.log("mqtt", request)
                if "pushing" in request:
                    assert request["pushing"]["sequence_id"]
                    report = {"print": {
                        "command": "push_status", "gcode_state": "IDLE", "mc_percent": 45,
                        "bed_temper": 54.5, "bed_target_temper": 55, "nozzle_temper": 218,
                        "nozzle_target_temper": 220, "chamber_temper": 32, "sdcard": True,
                        "nozzle_diameter": "0.4", "nozzle_type": "stainless_steel",
                        "ams": {"ams_exist_bits": "1", "tray_exist_bits": "2",
                                "ams": [{"id": "0", "humidity": "3", "tray": [
                                    {"id": "1", "tray_type": "PLA", "tray_color": "00FF00FF",
                                     "tray_info_idx": "OFoiVqVM", "nozzle_temp_min": "190",
                                     "nozzle_temp_max": "230"}]}]}}}
                elif "print" in request:
                    report = {"print": {**request["print"], "result": "success"}}
                    if self.mark("reject"):
                        report["print"].update(result="fail", reason="mqtt message verify failed")
                else:
                    continue
                send(secure, 0x30, field(REPORT) + json.dumps(report).encode())

    def ftps(self, context, secure):
        secure.settimeout(5)
        secure.sendall(b"220 Loopback FTPS\r\n")
        passive = None
        protected = False
        with secure.makefile("rb") as control:
            while request := control.readline():
                command, _, arg = request.decode().strip().partition(" ")
                if command == "USER":
                    assert arg == "bblp"
                    answer = b"331 Access code required"
                elif command == "PASS":
                    answer = b"230 Welcome" if arg == CODE else b"530 Wrong access code"
                    if arg != CODE:
                        secure.sendall(answer + b"\r\n")
                        return
                elif command == "PBSZ":
                    answer = b"200 Buffer size accepted"
                elif command == "PROT":
                    protected = arg == "P"
                    answer = b"200 Data protection selected"
                elif command == "TYPE":
                    assert arg == "I"
                    answer = b"200 Binary mode"
                elif command == "EPSV" and self.mark("pasv"):
                    answer = b"502 Use PASV"
                elif command in ("EPSV", "PASV"):
                    passive = listen()
                    passive.settimeout(5)
                    port = passive.getsockname()[1]
                    answer = (f"229 Extended passive (|||{port}|)" if command == "EPSV"
                              else f"227 Passive (192,0,2,123,{port // 256},{port % 256})").encode()
                elif command == "STOR":
                    assert passive and protected and re.fullmatch(r"/[a-zA-Z0-9_-]+\.3mf", arg)
                    secure.sendall(b"150 Opening protected data connection\r\n")
                    with passive:
                        client, _ = passive.accept()
                        with client, context.wrap_socket(client, server_side=True) as data:
                            self.log("reused", data.session_reused)
                            assert data.session_reused, "Printer requires TLS session reuse"
                            with (self.root / arg[1:]).open("wb") as out:
                                while chunk := data.recv(16384):
                                    if self.mark("slow"):
                                        time.sleep(.006)
                                    out.write(chunk)
                    answer = b"226 Transfer complete"
                elif command == "ABOR":
                    answer = b"226 Aborted"
                elif command == "DELE":
                    (self.root / Path(arg).name).unlink(missing_ok=True)
                    self.log("deleted", arg)
                    answer = b"250 Deleted"
                elif command == "QUIT":
                    return
                else:
                    raise ValueError(command)
                secure.sendall(answer + b"\r\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("udp", type=int)
    args = parser.parse_args()
    fixture = Printer(args.root, args.udp)
    print(fixture.broker.getsockname()[1], fixture.ftp.getsockname()[1], flush=True)
    try:
        threading.Event().wait()
    except KeyboardInterrupt:
        fixture.close()
