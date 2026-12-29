"""Compare request bytes and results on a loopback mock. Use synthetic secrets."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import random
import subprocess
import tempfile
from threading import Thread


def call(command, case):
    result = subprocess.run([command], input=json.dumps(case) + "\n", capture_output=True, text=True, timeout=8)
    assert result.returncode == 0, (case["op"], result.returncode)
    return json.loads(result.stdout.splitlines()[-1])


def observe(command, case):
    if case["op"] == "profile_conflict":
        with tempfile.TemporaryDirectory() as scratch:
            return {"result": call(command, {**case, "scratch":scratch})}
    if "replies" not in case:
        return {"result": call(command, case)}
    traffic = []
    replies = iter(case["replies"])

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def handle_request(self):
            length = int(self.headers.get("Content-Length", "0"))
            body = self.rfile.read(length)
            traffic.append([self.command, self.path, self.headers.get("Authorization") == "Bearer mock-token",
                            self.headers.get("Content-Type"), self.headers.get("User-Agent"), body.decode()])
            if case["op"] == "release":
                traffic[-1] = [self.command, self.path, self.headers.get("Accept"),
                               self.headers.get("X-Orca-Ts"), self.headers.get("X-Orca-Sig")]
            if case["op"] in ("pkce", "refresh_token"):
                traffic[-1].extend([self.headers.get("apikey"), self.headers.get("Authorization") is None])
            status, reply = next(replies, (500, "Unexpected request"))
            data = reply.encode()
            self.send_response(status)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        do_GET = do_POST = do_DELETE = handle_request

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = Thread(target=server.serve_forever, args=(0.01,), daemon=True)
        thread.start()
        try:
            result = call(command, {**case, "endpoint": f"http://127.0.0.1:{server.server_port}"})
        finally:
            server.shutdown()
            thread.join()
    return {"result": result, "requests": traffic}


def cases(seed, count):
    rng = random.Random(seed)
    for i in range(count):
        name = "".join(rng.choices('אבγx " ', k=9))
        profile = "12345678-0000-4000-8000-123456781234"
        cursor = rng.randrange(10, 100000)
        op = "pkce" if i % 2 == 0 else "refresh_token"
        meta = {"username":"mock", ["name","full_name","nickname","display_name"][i % 4]: name}
        response = {"access_token":"mock-access","refresh_token":"rotated-mock",
                    "user":{"id":f"mock-{i}","user_metadata":meta}}
        yield {"op":op,"code":f"mock-code-{i}","verifier":f"mock-verifier-{i}","token":f"mock-refresh-{i}",
               "replies":[(401, "{}") if i % 4 == 3 else (200,json.dumps(response))]}
        profile_name = f"User {i}"
        yield {"op":"profile_conflict","profiles":[
            {"name":"Base","id":"base","time":10,"walls":2},
            {"name":profile_name,"id":"first","time":20,"walls":3,"parent":"Base"},
            {"name":profile_name,"id":"equal","time":20,"walls":8,"parent":"Base"},
            {"name":profile_name,"id":"older","time":rng.randrange(19),"walls":9,"parent":"Base"},
            {"name":profile_name,"id":"newer","time":30,"walls":4},
            {"name":profile_name,"id":"last","time":31,"walls":5,"parent":"Base"},
        ]}
        versions = [{"tag_name": tag, "prerelease": pre, "html_url": f"https://example.invalid/{j}", "body": name}
                    for j, (tag, pre) in enumerate([("v2.6", False), ("v2.6.0-dev", True), ("v2.6.0-beta", True),
                                                   ("v2.6.0-beta.3", True), ("v2.5.0.12", False), ("v2.7.0+metadata", True)])]
        rng.shuffle(versions)
        yield {"op":"release","iid":f"Mock ?&=!{i}","os_info":name,"current":rng.choice(["2.5.5","2.6.0","2.8.0"]),
               "stable":i%2==0,"signed":i%3==1,"replies":[
                   (200, json.dumps(versions if i%5 else versions[0])) if i%7 else (503,"")]}
        yield {"op":"id","name":name,"user":f"mock-{i % 4}"}
        yield {"op":"version","current":"2.5.100","offered":f"2.{rng.randrange(4,7)}.{rng.randrange(80,220)}",
               "patch":i % 2 == 0}
        reply = json.dumps({"next_cursor":cursor, "deletes":[profile],
                            "upserts":[{"id":profile,"name":name,"updated_time":cursor}]})
        yield {"op":"pull","cursor":cursor,"replies":([(410,"")] if i % 2 else []) + [(200,reply)]}
        yield {"op":"push","id":profile,"name":name,"content":{"name":name,"type":"filament","density":"0.1"},
               "cursor":str(cursor),"force":i % 2 == 1,
               "replies":[(409,'{"code":-3,"server_profile":null}') if i % 3 == 1
                           else (200,json.dumps({"updated_time":cursor+1}))]}
        yield {"op":"delete","id":profile if i % 2 == 0 else "local-system-id",
               "replies":[(404,'{"status":"failed"}')] if i % 2 == 0 else []}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--reference")
    parser.add_argument("--rust", required=True)
    parser.add_argument("--seed", type=int, default=35711)
    parser.add_argument("--count", type=int, default=32)
    parser.add_argument("--record", type=Path)
    args = parser.parse_args()
    if args.reference:
        fixtures = [(case, observe(args.reference, case)) for case in cases(args.seed, args.count)]
        rng = random.Random(args.seed + 1)
        for i in range(16):
            secret = "".join(rng.choices('abc123漢🌈"', k=12+i))
            seal = {"op":"seal","secret":secret}
            for source, target in [(args.reference,args.rust), (args.rust,args.reference)]:
                sealed = call(source, seal)
                assert call(target, {"op":"open","sealed":sealed}) == secret, "session envelope round-trip failed"
                bad = sealed[:3] + ("0" if sealed[3] != "0" else "1") + sealed[4:]
                assert call(target, {"op":"open","sealed":bad}) is None, "tampered session accepted"
            fixtures.append(({"op":"open","sealed":call(args.reference, seal)}, {"result":secret}))
        print("32 bidirectional encrypted envelopes and tamper checks matched")
    else:
        fixtures = json.loads(Path(__file__).with_name("fixtures.json").read_text())
    for i, (case, expected) in enumerate(fixtures):
        actual = observe(args.rust, case)
        assert actual == expected, (i, case["op"], "reference and Rust differ")
    if args.record:
        assert args.reference
        args.record.write_text(json.dumps(fixtures[:15], indent=2, ensure_ascii=False) + "\n")
    print(f"{len(fixtures)}/{len(fixtures)} cloud cases matched")


if __name__ == "__main__":
    main()
