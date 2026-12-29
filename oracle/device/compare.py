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
                                       "progress":str(rng.randrange(101)), "new_version_state":j % 3}}
            if rng.randrange(2):
                status["upgrade_state"]["dis_state"] = rng.randrange(4)
            if rng.randrange(2):
                status["upgrade_state"]["new_ver_list"] = [{"name":"ota", "cur_ver":"01.00.00.00", "new_ver":"02.00.00.00"}]
            if rng.randrange(2):
                status["holder"] = {"stat":rng.randrange(-2,11),"pos":rng.randrange(-1,5),"info":rng.randrange(-1,2)}
            if rng.randrange(2):
                status["cfg"] = rng.choice(["00","04"])
            steps.append(status)
        yield {"upgrade":steps,"lan":i % 2 == 0}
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
                           ["buzzer"], ["nozzle",i % 2,rng.randrange(180,290)], ["refresh"],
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


def run(binary, inputs):
    text = "".join(json.dumps(case, ensure_ascii=False) + "\n" for case in inputs)
    process = subprocess.run([binary], input=text, text=True, capture_output=True, timeout=30, check=True)
    result = [json.loads(line) for line in process.stdout.splitlines()]
    assert len(result) == len(inputs)
    return result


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
        assert left == right, (i, inputs[i], left, right)
    if args.record:
        assert args.reference
        args.record.write_text(json.dumps(list(zip(inputs[:3] + inputs[12:15] + inputs[24:27] + inputs[36:39] + inputs[56:59] + inputs[68:71] + inputs[-4:], expected[:3] + expected[12:15] + expected[24:27] + expected[36:39] + expected[56:59] + expected[68:71] + expected[-4:], strict=True)), ensure_ascii=False) + "\n")
    print(f"{len(inputs)}/{len(inputs)} device sequences matched")


if __name__ == "__main__":
    main()
