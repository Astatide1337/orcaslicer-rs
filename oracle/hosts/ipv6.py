"""Compare original and Rust mDNS packets inside a loopback-only namespace."""
import socket
import struct
import subprocess
import sys


def observe(command):
    with socket.socket(socket.AF_INET6, socket.SOCK_DGRAM) as server:
        server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        server.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_MULTICAST_IF, 1)
        server.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_MULTICAST_HOPS, 0)
        group = socket.inet_pton(socket.AF_INET6, "ff02::fb")
        server.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_JOIN_GROUP, struct.pack("=16sI", group, 1))
        server.bind(("::", 5353))
        server.settimeout(2)
        with subprocess.Popen([command], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as process:
            try:
                packets = [server.recvfrom(512) for _ in range(2)]
                assert all(sender[0] == "::1" for _, sender in packets), packets
                header = struct.pack("!6H", 0, 0x8400, 0, 1, 0, 0)
                name = b"\x0ctest-printer\x05local\x00"
                record = struct.pack("!HHIH", 28, 1, 60, 16)
                server.sendto(header + name + record + socket.inet_pton(socket.AF_INET6, "::1"),
                              ("ff02::fb", 5353, 0, 1))
                stdout, stderr = process.communicate(timeout=3)
                assert process.returncode == 0, stderr
                answers = stdout.splitlines()
                assert answers == ["::1"], (answers, stderr)
                return [data for data, _ in packets], answers
            except BaseException:
                process.kill()
                raise


if __name__ == "__main__":
    assert socket.if_nameindex() == [(1, "lo")]
    assert observe(sys.argv[1]) == observe(sys.argv[2])
    print("2 IPv6 multicast queries and one loopback answer matched")
