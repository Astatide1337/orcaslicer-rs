"""Replay seeded state transitions and compare raw command JSON."""
import argparse
import json
import random
import subprocess
from pathlib import Path


def cases(seed, count):
    rng = random.Random(seed)
    for i in range(12):
        code = f"{rng.randrange(1 << 32):08X}"
        hms = "030001000001" + code[-4:]
        catalog = {
            "device_error": {"es": [{"ecode": code.lower(), "intro": f"Error {i} ñ"}],
                             "en": [{"ecode": code, "intro": f"Error {i}"}, {"ecode": code, "intro": "duplicate"}]},
            "device_hms": {"es": [{"ecode": hms.lower(), "intro": f"Más {i}"}],
                           "en": [{"ecode": hms, "intro": f"Report {i}"}], **({"": []} if i % 2 else {})},
        }
        yield {"catalog": catalog, "queries": [["error", lang, code] for lang in ["en", "es", "zz", ""]]
               + [["hms", lang, key] for lang in ["en", "es", "zz", ""] for key in [hms, hms.lower(), ""]]}
    for _ in range(12):
        steps = []
        for _ in range(10):
            camera = {f"tl_{side}_free_kb": rng.choice([-1,0,20479,20480,20481])
                      for side in ("external", "internal") if rng.randrange(2)}
            state = {"device":{"cam":camera}}
            if rng.randrange(2):
                state["sdcard"] = bool(rng.randrange(2))
            steps.append({"status":state,"count":rng.randrange(4),
                          **{key:bool(rng.randrange(2)) for key in ["supported","visible","enabled","kit","internal"]}})
        yield {"preflight":steps}
    for i in range(12):
        yield {"job_params":{"dev_id":f"mock-printer-{i}", "filename":f"té st {i}.3mf",
                            "plate_index":rng.randrange(1, 9), "task_bed_leveling":i % 2 == 0,
                            "try_emmc_print":i % 3 == 1, "username":"mock-user",
                            "extruder_cali_manual_mode":rng.randrange(-1, 3), "ams_mapping":"[0,1]"}}
    for i in range(20):
        material = rng.choice(["TPU","PLA","PET-CF","PVA","PLA Glow","PPA-CF","PA6-GF"])
        yield {"filament_check":{"fila_name":f"Bambu {material}", "fila_type":material, "fila_vendor":"Bambu Lab",
                                 "model_id":rng.choice(["O1D","BL-P001","N2S"]), "ams_id":rng.choice([0,255]),
                                 "nozzle_diameter":rng.choice([0.4,0.6]), "has_filament_switch":i % 3 == 0},
               "demote":i % 2 == 0}
    for i in range(12):
        steps = []
        for j in range(8):
            status = {"upgrade_state":{"status":rng.choice(["DOWNLOADING", "FLASHING", "UPGRADE_SUCCESS", "IDLE"]),
                                       "progress":str(rng.randrange(101)), "new_version_state":j % 3, "err_code":-(j%5)}}
            if rng.randrange(2):
                status["upgrade_state"]["dis_state"] = rng.randrange(4)
            if rng.randrange(2):
                status["upgrade_state"]["new_ver_list"] = [{"name":"ota", "cur_ver":"01.00.00.00", "new_ver":"02.00.00.00"}]
            if rng.randrange(2):
                status["holder"] = {"stat":rng.randrange(-2,11),"pos":rng.randrange(-1,5),"info":rng.randrange(-1,2)}
            if rng.randrange(2):
                status["cfg"] = rng.choice(["00","04"])
            steps.append(status)
        yield {"upgrade":steps,"lan":i % 2 == 0,"upgrade_metrics":True}
    for i in range(count):
        reports = []
        for j in range(rng.randint(2, 20)):
            print_state = {"command": "push_status"}
            for field, choice in [
                ("mc_percent", lambda: rng.choice([rng.randrange(101), str(rng.randrange(101)), "20.5", "+10"])),
                ("bed_temper", lambda: rng.randrange(401) / 4),
                ("bed_target_temper", lambda: rng.randrange(110)),
                ("fan_gear", lambda: rng.randrange(1 << 24)),
                ("cooling_fan_speed", lambda: str(rng.randrange(16))),
                ("big_fan1_speed", lambda: str(rng.randrange(16))),
                ("big_fan2_speed", lambda: str(rng.randrange(16))),
                ("heatbreak_fan_speed", lambda: str(rng.randrange(16))),
                ("lights_report", lambda: [{"node":"status_led", "mode":"on"}, {"node":"chamber_light",
                                     "mode":rng.choice(["on","off","flashing","unknown"])}]),
                ("device", lambda: {"bed_temp":rng.randrange(100) | (rng.randrange(100) << 16)}),
                ("hms", lambda: [{"attr":rng.randrange(1 << 32), "code":rng.randrange(1 << 19)}
                                 for _ in range(rng.randrange(7))]),
                ("job_attr", lambda: rng.randrange(64)),
                ("mc_print_stage", lambda: rng.choice([rng.randrange(50), " +3 ready", "invalid"])),
                ("mc_remaining_time", lambda: rng.choice([rng.randrange(50), "11 mins", "0"])),
                ("print_error", lambda: rng.choice([0,-1,0x07ffc010])),
                ("mc_print_error_code", lambda: rng.randrange(5)),
                ("err2", lambda: {"img_id":f"mock-image-{j}"}),
            ]:
                if rng.random() < .4:
                    print_state[field] = choice()
            if i % 3 == 0:
                print_state["msg"] = int(j % 4 != 0)
            reports.append({"print": print_state})
        reports.append({"print":{"command":"extrusion_cali_get_result","nozzle_diameter":"0.4",
                        "filaments":[{"k_value":rng.choice(["0.025","0.038",-1,"11","0.02s"]),
                                      "n_coef":"1.3","name":f"Calibration {i}","nozzle_id":rng.choice(["HS00-0.4","HH00-0.4"])}]}})
        reports.append({"print":{"command":"flowrate_get_result","filaments":[{"flow_ratio":rng.choice(["1.1","1.06","0.99"]),
                                                                             "nozzle_diameter":"0.4","tray_id":i % 4}]}})
        materials = ["PLA", "PETG", "ABS"]
        palette = [[255, 255, 255, 255], [12, 45, 87, 255], [150, 20, 30, 255], [0, 0, 0, 255]]
        def filament(index):
            return {"id":index, "material":rng.choice(materials), "filament_id":f"F{rng.randrange(3)}",
                    "rgba":rng.choice(palette)}
        sliced = [filament(index) for index in range(rng.randrange(1, 6))]
        trays = []
        for unit, count, kind, bound in [
            (0, rng.randrange(5), "Ams", [True, False]),
            (25, rng.randrange(2), "N3s", [False, True]),
            (254, rng.randrange(2), "External", [False, True]),
            (255, rng.randrange(2), "External", [True, False]),
        ]:
            for slot in range(count):
                material = filament(slot)
                trays.append({"station":kind, "ams":unit, "slot":slot, "extruders":bound,
                              "ready":True, "loaded":rng.randrange(4) > 0, "filament":material,
                              "color":"".join(f"{byte:02x}" for byte in material["rgba"]),
                              "ctype":rng.randrange(3), "colors":[]})
        mapping = {"sliced":sliced, "trays":trays, "options":{"ams":[True,i % 2 == 1],
                   "external":[i % 3 != 0, True], "prefer_ams":i % 4 == 0}}
        yield {"sequence":rng.randrange(1 << 30), "messages":reports, "mapping":mapping, "model":rng.choice(["BL-P001","C12","N2S","O1D"]), "firmware":"01.08.00.00",
               "commands":[["pause"], ["resume"], ["stop"], ["cancel",f"é 漢 \"{i}"], ["skip",[i,42]],
                           ["buzzer"], ["nozzle",i % 2,rng.randrange(180,290)], ["refresh"], ["select_extruder",i % 2],
                           ["chamber",rng.randrange(100)], ["speed",rng.randrange(1,5)], ["dry_stop"],
                           ["filament", rng.choice([0,1,7,128,254,255]), rng.randrange(4), f"材質{i}",
                            f"filament-{i}", "F123ABFF", rng.choice(["PLA","PETG","ABS"]), 180, 240,
                            ["123456FF", "ABCDEF00"] if i % 2 == 0 else [], i % 3],
                           ["upgrade_confirm"], ["consistency_confirm"], ["upgrade_start",f"http://127.0.0.1/firmware-{i}",rng.choice(["ota","ams","mc"]),f"01.00.{i:02}.01"], ["record",i % 2 == 0],
                           ["timelapse",i % 3 == 1], ["resolution",rng.choice(["720p","1080p"])],
                           ["fan",i % 3,rng.randrange(255),i % 2 == 1], ["light",i % 2 == 1], ["snapshot"],
                           ["clear_error",f"job-{i}",0x07ffc010], ["version"], ["access"]],
               "discovery":{"dev_name":f"É printer {i}", "dev_id":f"test-{i}", "dev_ip":"127.0.0.1",
                            "dev_type":"BL-P001", "dev_signal":"-42", "bind_state":"bound",
                            "connect_type":rng.choice(["farm","lan","cloud"]),
                            **({"ssdp_version":"2", "sec_link":"secure"} if i % 2 else {})}}

    for step in range(11):
        modes = [[0, -1], [0, 0], [0, 1], [1, -1], [3, -1]]
        tray = rng.choice([0, 3, 7, 15, 255])
        nozzle, bed = rng.randrange(180, 270), rng.randrange(35, 110)
        speed, k = rng.choice([9.4, 12.0, 24.3]), rng.choice([0.026, 0.1, 1.987])
        yield {"sequence": rng.randrange(1 << 30), "messages": [{"print": {"command": "push_status", "gcode_state": "RUNNING"}}],
               "control_packets": True,
               "discovery": {"dev_name": "Controls", "dev_id": "loopback-controls", "dev_ip": "127.0.0.1",
                             "dev_type": "C12", "dev_signal": "-42", "bind_state": "bound", "connect_type": "lan"},
               "commands": [["pause"], ["resume"], ["stop"], ["fan_step", 1 + step % 3, step, True], ["fan_step", step % 7, step, False],
                            *[["air_duct", *mode] for mode in modes],
                            ["ams_read", bool(step & 1), bool(step & 2), bool(step & 4)],
                            ["ams_refill", bool(step & 1)], ["ams_air_print", bool(step & 2)], ["ams_type", step % 2],
                            ["extrusion_start", tray, nozzle, bed, speed], ["extrusion_stop", False],
                            ["extrusion_stop", True], ["extrusion_save", tray, nozzle, bed, speed, k],
                            ["extrusion_save", tray, nozzle, -1, speed, k]]}

    for i in range(20):
        query = {"filament": f"測試 {i}", "diameter": rng.choice([0.2, 0.4, 0.6, 0.8, 0.5992, 0.41])}
        if i % 2 == 0:
            query.update(position=i, serial=f"nozzle-{i}", extruder=i % 2)
        if i % 3:
            query["flow"] = i % 4
        reply = {"filaments": [{"name": query["filament"], "k_value": rng.choice([0, 0.024, "0.062", 10, 10.1, -1]),
                                 "nozzle_id": rng.choice(["HS00-0.4", "HU00-0.4", "HB00-0.4", "HH00-0.4"]),
                                 "nozzle_pos": i, "nozzle_sn": f"nozzle-{i}"}],
                 "nozzle_diameter": rng.choice(["0.4", 0.6])}
        if i % 3 == 0:
            reply.update(result="fail", reason="printer rejected query")
        yield {"sequence": rng.randrange(1 << 30), "pa_history": [
            reply, {"query": query}, reply, {"filaments": []}, {"reset": True}, reply]}

    for i in range(28):
        reports = []
        kind = i % 6
        unit_id = "128" if kind == 4 else str(i % 4)
        bit = 12 if kind == 5 else 4 if kind == 4 else int(unit_id)
        tray_bit = 24 if kind == 5 else 16 if kind == 4 else 4 * int(unit_id)
        for j in range(5):
            info = kind | ((j % 4) << 4) | (rng.choice([0, 1, 14]) << 8) | (rng.randrange(1 << 10) << 18)
            unit = {"id":unit_id, "info":hex(info), "display_name":f"AMS {i}", "temp":rng.choice(["24","30.5","-3.75"]),
                    "humidity":str(rng.randrange(8)), "dry_time":rng.randrange(400),
                    "dry_sf_reason":[0, rng.randrange(11)]}
            if j % 2 == 0:
                unit["dry_setting"] = {"dry_filament":"PLA", "dry_temperature":55}
                unit["tray"] = [{"id":str(k), "tray_info_idx":"GFS01" if j == 0 else "GFA00",
                                 "tray_type":"PLA", "tray_color":"FFAABBFF", "setting_id":"preset",
                                 "tray_weight":"1000", "nozzle_temp_min":"210", "k":0.0125, "cali_idx":j}
                                for k in range(4 if j == 0 else 2)]
            reports.append({"ams":{"ams":[unit] if j < 4 else [], "ams_exist_bits":hex(1 << bit),
                                   "tray_exist_bits":hex(15 << tray_bit), "tray_read_done_bits":"1",
                                   "tray_reading_bits":"2", "tray_is_bbl_bits":"3",
                                   "insert_flag":True, "power_on_flag":False, "cali_stat":j,
                                   "cfs":[1,2,9] if j == 0 else [], "version":1}, "key_only":j == 1})
        if i % 2 == 0:
            reports[0]["aux"] = "20000000"
            reports[0]["device"] = {"fila_switch":{"in":[-1,(int(unit_id)<<8)|1],"out":[14,1],"stat":1,"info":i%3}}
            reports[4]["aux"] = "0"
        reports.extend([{"agent":{"units":[{"id":"6","type":"n3s","extruder":1,
                            "humidity_percent":20,"dry_time_min":12,
                            "slots":[{"index":0,"loaded":True,"material":"PETG","preset_id":"test",
                                      "colors":["FFFFAAFF","ABABCDEF"],"weight_g":530,"diameter_mm":1.75}]}],
                            "external":[{"extruder":1,"loaded":True,"material":"ASA","color":"FFFFAAFF"}]}},
                        {"agent":{"units":[{"id":"6","type":"ams"}]}},
                        {"agent":{"units":[],"external":[]}}])
        yield {"ams_reports":reports,"observe_switch":True,"remote":i % 3 != 0,"track":i % 2 == 0,"lite":i % 2 == 1,
               "backup":[rng.randrange(1 << 32),0,15 << 24], "sequence":i + 100,
               "dry_controls":[[], [int(unit_id), "PLA", 54, 6, i % 2 == 0, 40, False], [int(unit_id)]]}

    for i in range(22):
        steps = [{"time":100,"record":True,"timelapse":True,"resolution":"1080p","check":["internal",i]}]
        for j in range(8):
            steps.append({"time":100+j, "print":{"ipcam":{"ipcam_dev":str(j % 2),"timelapse":"disable",
                         "ipcam_record":"disable","resolution":"720p","resolution_supported":["360p","720p","1080p"],
                         "virtual_camera":"enabled","liveview":{"local":rng.choice(["none","local","rtsp","unknown"]),
                                                                "remote":rng.choice(["tutk","agora","tutk_agaro"])},
                         "file":{"local":"local","remote": "agora","model_download":"enabled"},
                         "rtsp_url":rng.choice(["","disable","rtsps://mock","rtsp://mock"]),
                         **({"stream_url":"mock-stream","tutk_server":"ok"} if j % 2 == 0 else {})}}})
        steps.extend([{"time":111,"camera":{"command":"ipcam_get_media_info","sub_command":"is_timelapse_storage_enough",
                      "result":i%2,"is_enough":i%2==0,"file_count":i}},
                      {"time":113,"delete":["external",i],"camera":{"command":"ipcam_record_set","control":"enable"}}])
        yield {"camera_steps":steps,"sequence":i*10}

    for i in range(24):
        dynamic = i % 2 == 0
        sequence = rng.randrange(30000, 40000)
        groups = [[j, j%2, rng.choice(["0.4","0.60","0.8"]), rng.randrange(3)] for j in range(4)]
        filaments = [{"id":j,"ams":j%2,"slot":j,"category":f"FA-{j}","color":"FFAABBFF",
                      "groups":[groups[j],groups[(j+1)%4]] if j % 3 == 0 else [groups[j]]} for j in range(4)]
        inventory = [{"position":position,"diameter":rng.choice(["0.4","0.6"]),"flow":"Standard","wear":0.125,
                      "category":"F1000","color":"FFFFAAFF"} for position in [0,1,16,18]]
        def reply(seq):
            return {"command":"get_auto_nozzle_mapping","sequence_id":str(seq),"result":"success",
                    "version":int(dynamic),"errno":0,"reason":"","type":"auto","mapping":[17,1,18,0],"detail":{"mock":i}}
        yield {"rack_mapping":{"sequence":sequence,"dynamic":dynamic,"groups":groups + groups[:1],
                 "inventory":inventory,"filaments":filaments,"calibration":i%3,"pa":i%2,
                 "order":[2,1,0,2,3,1] if i%4 else [],
                 "volume":[[[rng.randrange(25,400) for _ in range(4)] for _ in range(4)] for _ in range(2)],
                 "replies":[reply(sequence-1),reply(sequence),reply(sequence),
                            {"edit":[0,1]},{"edit":[2,0]},{"edit":[3,18]},{"edit":[9,0]}],
                 **({"replacement":17} if i%3 else {})}}
    for i in range(24):
        yield {"calibration_commands":[
            {"extruder":j%2,"tray":j,"ams":j//4,"slot":j%4,"bed":55,"temp":210,"diameter":rng.choice([0.2,0.4,0.6,0.8]),
             "flow":(i+j)%4,"filament":f"材料-{j}","setting":f"GFA00-{j}","speed":12.8125,
             "ratio":0.984375,"name":f"PA {i}","index":j-1,"k":0.046875,"n":1.5,"pos":j-1,"sn":f"ABC-{j}"}
            for j in range(1+i%4)],"mode":i%3,"auto":i%2==1,"sequence":200+i*10}
    for i in range(48):
        yield {"axis_move":{
            "sequence":rng.randrange(10000),"core_xy":i%2==0,"printing":i%3!=0,
            "reports":[{"fun":"0","home_flag":i%8},{"home_flag":(i+1)%8},{"fun":format(1<<32,"x")},
                       {"fun":format(1<<38,"x")},{"fun":format((1<<32) | (1<<38),"x")},{}],
            "move":[["X","Y","Z","E","U"][i%5],rng.choice([1,0.5,2.0]),rng.choice([-10,-2.5,-1,0,0.25,1,10,25]),rng.randrange(300,4000)]
        }}
    for i in range(48):
        yield {"filament_advisories":{
            "normal":i%4!=1,"extruders":2 if i%3 else 1,
            "mapped":[[rng.choice([None,0,1]) for _ in range(i%4)] for _ in range(i%3+1)],
            "detect":[i%5!=0,i%3] if i%4 else None,
            "filaments":[rng.choice(["","GFU00","GFA11","GFU98","GFS01"]) for _ in range(i%5)],
            "diameters":[rng.choice([0.2,0.29999,0.3,0.4,0.49999,0.5,0.6]) for _ in range(i%3)]
        }}
    for i in range(24):
        yield {"print_dialog": {"sequence": rng.randrange(20_000), "on": bool(i % 2),
               "mode": i % 3, "level": rng.choice(["low", "medium", "high"]),
               "report": {"command": "push_status", "cfg": f"{rng.randrange(1 << 48):x}",
                          "fun2": f"{rng.getrandbits(96):x}", "xcam": {"cfg": rng.randrange(1 << 24)}}}}
        count = [1, 2, 3, 63, 64, 65][i % 6]
        yield {"skip_dialog": {"sequence": rng.randrange(20_000), "count": count,
               "selected": list(range(count)) if i % 4 == 0 else [rng.randrange(count)] if i % 4 != 1 else [],
               "skipped": [count - 1] if i % 3 == 0 else [], "labeled": i % 5 != 0}}
        yield {"dry_dialog": {"kind": i % 6, "remote": i % 3 != 1, "status": i % 7,
               "substatus": i % 3, "reasons": rng.choices(range(11), k=i % 6)}}

    for bits in range(32):
        yield {"track_gate": [bool(bits & (1 << i)) for i in range(5)]}


def run(binary, inputs):
    text = "".join(json.dumps(case, ensure_ascii=False) + "\n" for case in inputs)
    process = subprocess.run([binary], input=text, text=True, capture_output=True, timeout=30, check=True)
    result = [json.loads(line) for line in process.stdout.splitlines()]
    assert len(result) == len(inputs)
    return result

def first_difference(left, right, path=""):
    if isinstance(left, dict) and isinstance(right, dict) and left.keys() == right.keys():
        for key in left:
            if left[key] != right[key]:
                return first_difference(left[key], right[key], f"{path}/{key}")
    if isinstance(left, list) and isinstance(right, list) and len(left) == len(right):
        for index, (a, b) in enumerate(zip(left, right, strict=True)):
            if a != b:
                return first_difference(a, b, f"{path}/{index}")
    return path, left, right



def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference")
    parser.add_argument("--rust", required=True)
    parser.add_argument("--seed", type=int, default=61219)
    parser.add_argument("--count", type=int, default=80)
    parser.add_argument("--record", type=Path)
    args = parser.parse_args()
    if args.reference:
        inputs = list(cases(args.seed, args.count))
        expected = run(args.reference, inputs)
    else:
        inputs, expected = zip(*json.loads(Path(__file__).with_name("fixtures.json").read_text()), strict=True)
    actual = run(args.rust, inputs)
    for i, (left, right) in enumerate(zip(expected, actual, strict=True)):
        assert left == right, (i, first_difference(left, right))
    if args.record:
        assert args.reference
        indices = [index for start in (0, 12, 24, 36, 56, 68) for index in range(start, start + 3)
                   if index < len(inputs)]
        indices += [i for i, entry in enumerate(inputs) if "pa_history" in entry][-4:]
        indices += [i for i, entry in enumerate(inputs) if "ams_reports" in entry][-4:]
        indices += [i for i, entry in enumerate(inputs) if "camera_steps" in entry][-4:]
        indices += [i for i, entry in enumerate(inputs) if "rack_mapping" in entry][-4:]
        indices += [i for i, entry in enumerate(inputs) if "track_gate" in entry][-4:]
        indices += [i for i, entry in enumerate(inputs) if "filament_advisories" in entry][-4:]
        indices += [i for i, entry in enumerate(inputs) if "axis_move" in entry][-4:]
        indices += [i for i, entry in enumerate(inputs) if "calibration_commands" in entry][-4:]
        indices += [i for i, entry in enumerate(inputs) if "control_packets" in entry]
        # The window test replays local printers and needs one that resumes and one that refuses.
        local = [i for i, entry in enumerate(inputs)
                 if entry.get("discovery", {}).get("connect_type", "cloud") != "cloud"]
        resumes = {i: any(json.loads(row[0]).get("print", {}).get("command") == "resume"
                          for row in expected[i]["commands"]) for i in local}
        for outcome in (True, False):
            if not any(resumes.get(i) == outcome for i in indices):
                indices.append(next(i for i in local if resumes[i] == outcome))
        selected = [(inputs[i], expected[i]) for i in indices]
        args.record.write_text(json.dumps(selected, ensure_ascii=False) + "\n")

    print(f"{len(inputs)}/{len(inputs)} device sequences matched")


if __name__ == "__main__":
    main()
