"""Mixed modal state, planner limits, event tags and firmware retraction."""
import random
import sys

rng = random.Random(int(sys.argv[1]))
print("T0\nG90\nM83\nG1 X10 Y10 Z0.2 F3600")
commands = [
    "G90", "G91", "M82", "M83", "G92 E0", "M106 S128", "M107", "M104 S235",
    "M109 R216", "G4 P600", "M400", "M204 S1250", "M205 X5 Y6 Z0.4 E2",
    "M201 X3000 Y2000 Z120 E500", "M203 X350 Y280 E90", "M221 S90", "G10",
    "G11", "M900 K0.25", "M572 S0.15", "M401", "M402", ";TYPE:Outer wall",
    ";TYPE:Inner wall", ";TYPE:Sparse infill", ";TYPE:Bridge", ";LAYER_CHANGE",
    ";HEIGHT:0.25", ";WIDTH:0.5", ";SKIRT", ";PAUSE_PRINT", ";COLOR_CHANGE,T0,#abcdff",
    "; SKIPPABLE_START", "; SKIPTYPE: timelapse", "; SKIPPABLE_END", "G28 X",
    ";WIPE_START", ";WIPE_END", "G92 X0 Y0", "G22", "G23", "G29", "M191 S45",
    "M1", "SYNC T2.3", "M140 S70", "M190 S90", "M566 X300 Y260 E180", "M132 X Y", "M702 C",
]
for _ in range(1500):
    if rng.random() < 0.55:
        print(rng.choice(commands))
    else:
        print(f"G1 X{rng.randint(0, 50)} Y{rng.randint(0, 50)} Z{rng.randint(1, 40)/10} "
              f"E{rng.randint(-100, 300)/100} F{rng.randint(100, 5000)}")
