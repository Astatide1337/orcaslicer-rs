#!/usr/bin/env python3
"""window.py PROGRAM RESOURCES OUT: opens a model in the real window, slices it and exports it with keys and the dialog of
the system. Leaves screenshots in OUT and checks the exported file. For Windows and macOS; oracle/gui/flow.py tests the
window on Linux in detail. Needs pyautogui."""
import json, shutil, subprocess, sys, time, zipfile
from pathlib import Path
import pyautogui

program, resources, out = (Path(a).resolve() for a in sys.argv[1:4])
out.mkdir(parents=True, exist_ok=True)
control = 'command' if sys.platform == 'darwin' else 'ctrl'
data, model, exported = out / 'data', out / 'cube.obj', out / 'exported.gcode.3mf'
shutil.rmtree(data, ignore_errors=True)
(data / 'system').mkdir(parents=True)
for name in ('BBL', 'OrcaFilamentLibrary'):
    shutil.copytree(resources / 'profiles' / name, data / 'system' / name)
    shutil.copy(resources / 'profiles' / f'{name}.json', data / 'system')
(data / 'OrcaSlicer.conf').write_text(json.dumps({
    'app': {'version': '2.5.5'},
    'presets': {'machine': 'Bambu Lab A1 0.4 nozzle', 'process': '0.20mm Standard @BBL A1',
                'filament': 'Bambu PLA Basic @BBL A1'},
    'models': [{'vendor': 'BBL', 'model': 'Bambu Lab A1', 'nozzle_diameter': '"0.4"'}]}))
corners = [(x, y, z) for z in (0, 20) for x, y in ((0, 0), (20, 0), (20, 20), (0, 20))]
faces = [(1, 3, 2), (1, 4, 3), (5, 6, 7), (5, 7, 8), (1, 2, 6), (1, 6, 5), (2, 3, 7), (2, 7, 6), (3, 4, 8), (3, 8, 7),
         (4, 1, 5), (4, 5, 8)]
model.write_text(''.join(f'v {x} {y} {z}\n' for x, y, z in corners) + ''.join(f'f {a} {b} {c}\n' for a, b, c in faces))


def picture(name):
    try:
        pyautogui.screenshot(str(out / f'{name}.png'))
    except Exception as error:
        print('no screenshot', error)


with open(out / 'window.log', 'wb') as log:
    window = subprocess.Popen([program, '--datadir', data, model], stdout=log, stderr=log)
try:
    for i in range(6):
        time.sleep(5)
        picture(f'1-open-{i}')
        assert window.poll() is None, f'the program ended with {window.poll()}'
    width, height = pyautogui.size()
    pyautogui.click(width // 2, height // 2)
    pyautogui.hotkey(control, 'r')
    time.sleep(10)
    picture('2-sliced')
    pyautogui.hotkey(control, 'g')
    time.sleep(5)
    picture('3-dialog')
    if sys.platform == 'darwin':
        # The panel takes a whole path only in its "Go to folder" sheet.
        pyautogui.hotkey('command', 'shift', 'g')
        time.sleep(1)
        pyautogui.write(str(out), interval=.02)
        pyautogui.press('enter')
        time.sleep(1)
    else:
        pyautogui.hotkey(control, 'a')
        pyautogui.write(str(exported), interval=.02)
    picture('4-named')
    pyautogui.press('enter')
    time.sleep(5)
    picture('5-exported')
    files = list(out.glob('*.gcode.3mf'))
    assert files, 'nothing was exported'
    code = zipfile.ZipFile(files[0]).read('Metadata/plate_1.gcode').decode()
    layers = code.count('; CHANGE_LAYER')
    assert layers == 100, f'{layers} layers'
    print(f'{files[0].name}: {len(code.splitlines())} lines, {layers} layers')
finally:
    window.terminate()
    print((out / 'window.log').read_text(errors='replace')[-3000:])
