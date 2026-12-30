"""Rust desktop smoke test. Arguments: program, reference cube, screenshot directory."""
import ctypes
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import zipfile
import xml.etree.ElementTree as ET

def drive(program, cube, output):
    x = ctypes.CDLL('libX11.so.6')
    xt = ctypes.CDLL('libXtst.so.6')
    x.XOpenDisplay.restype = ctypes.c_void_p
    display = ctypes.c_void_p(x.XOpenDisplay(None))
    if not display:
        raise RuntimeError('Cannot open Xvfb')
    def click(a, b):
        xt.XTestFakeMotionEvent(display, -1, a, b, 0)
        x.XFlush(display)
        time.sleep(.4)
        for on in (1, 0):
            xt.XTestFakeButtonEvent(display, 1, on, 0)
            x.XFlush(display)
            time.sleep(.4)
    def press(name):
        code = x.XKeysymToKeycode(display, x.XStringToKeysym(name.encode()))
        for on in (1, 0):
            xt.XTestFakeKeyEvent(display, code, on, 0)
            x.XFlush(display)
            time.sleep(.08)
    def focus():
        # Xvfb has no window manager to assign keyboard focus.
        x.XDefaultRootWindow.restype = ctypes.c_ulong
        parent, root = ctypes.c_ulong(), ctypes.c_ulong()
        children, count = ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint()
        x.XQueryTree(display, ctypes.c_ulong(x.XDefaultRootWindow(display)), ctypes.byref(root),
                     ctypes.byref(parent), ctypes.byref(children), ctypes.byref(count))
        for child in children[:count.value]:
            name = ctypes.c_char_p()
            x.XFetchName(display, ctypes.c_ulong(child), ctypes.byref(name))
            if name.value == b'OrcaSlicer':
                x.XSetInputFocus(display, ctypes.c_ulong(child), 2, 0)
        x.XFlush(display)
    def capture(name):
        time.sleep(1)
        subprocess.run(['import', '-window', 'root', output / (name+'.png')], check=True)
    home = Path.home()
    config = home/'OrcaSlicer.conf'
    config.write_text(json.dumps({'app':{'single_instance':True, 'default_page':'1', 'backup_interval':'1',
        'recent_models':True, 'version':'2.5.5', 'language':'de_DE'}}))
    cmd = [program, '--datadir', home]
    backup = home/'cache/unsaved.3mf'
    # Accept the save dialog in the isolated home so the recovered mesh can
    # be checked even if the UI still runs after a missed Restore click.
    chooser = home/'kdialog'
    chooser.write_text('#!/bin/sh\nprintf "%s\\n" "$HOME/restored.3mf"\n')
    chooser.chmod(0o755)
    os.environ['PATH'] = str(home) + os.pathsep + os.environ['PATH']

    def meshes(path):
        with zipfile.ZipFile(path) as archive:
            return sorted(
                tuple((v.tag, sorted(v.attrib.items())) for v in mesh.iter() if v.tag.endswith(('}vertex', '}triangle')))
                for name in archive.namelist() if name.endswith('.model')
                for mesh in ET.fromstring(archive.read(name)).iterfind('.//{*}mesh')
            )

    for stage in ('delivery','recovery'):
        app = subprocess.Popen(cmd)
        try:
            time.sleep(6)
            if stage=='delivery':
                # Welcome, region, printers, filaments. All vendors load before the cards.
                def card():
                    return subprocess.check_output(['import', '-window', 'root', '-crop', '180x140+240+225', 'rgb:-'])
                def wait(condition):
                    for _ in range(240):
                        if condition():
                            return
                        time.sleep(.25)
                    capture('failed')
                    raise RuntimeError('Timed out waiting for ' + condition.__name__)
                def printers():
                    # The selected view button is green only on the printer page.
                    return max(subprocess.check_output(['import', '-window', 'root', '-crop', '6x2+708+166',
                                                        '-depth', '8', 'gray:-'])) < 160
                focus()
                click(995,664)
                time.sleep(1)
                click(640,330)  # Region
                click(995,664)
                wait(printers)
                time.sleep(2)
                shown = card()
                click(500,179)
                for c in ['l','a','b','space','a','1']:
                    press(c)
                wait(lambda: card() != shown)
                time.sleep(1)
                click(330,290)  # A1
                time.sleep(1)
                for _ in range(6):
                    click(995,664)
                    time.sleep(2)
                    if json.loads(config.read_text()).get('models'):
                        break
                installed = json.loads(config.read_text())
                assert installed['models'][0]['vendor']=='BBL'
                assert 'A1' in installed['presets']['machine']
                subprocess.run([*cmd, cube], check=True, timeout=15)
                for _ in range(60):
                    if backup.is_file():
                        break
                    time.sleep(.25)
                with zipfile.ZipFile(backup) as archive:
                    assert archive.testzip() is None
                assert json.loads(config.read_text())['recent_projects']['001']==str(cube)
                capture(stage)
                click(211,10)
                capture('preferences')
            else:
                capture(stage)
                expected = meshes(backup)
                assert expected and all(expected)
                focus()
                click(442,421)  # Restore in the centred German dialog
                capture('restored')
                restored = json.loads(config.read_text())
                for key in ('presets', 'models', 'orca_presets'):
                    assert restored[key] == installed[key], (key, installed[key], restored[key])
                ctrl = x.XKeysymToKeycode(display, x.XStringToKeysym(b'Control_L'))
                xt.XTestFakeKeyEvent(display, ctrl, 1, 0)
                press('s')
                xt.XTestFakeKeyEvent(display, ctrl, 0, 0)
                x.XFlush(display)
                saved = home/'restored.3mf'
                wait(saved.is_file)
                assert meshes(saved) == expected, 'Restored geometry differs from the backup'
                # AppConfig::set_defaults restores this legacy key on reload.
                # The first save after restart serializes it alongside the selected printer.
                after_save = json.loads(config.read_text())
                assert after_save['presets'] == dict(installed['presets'], filament_colors='#F2754E')
                for key in ('models', 'orca_presets'):
                    assert after_save[key] == installed[key], (key, installed[key], after_save[key])
            assert app.poll() is None
        finally:
            app.terminate()
            app.wait(timeout=10)
    print('Second launch delivered the model, recent path, backup and restored geometry checked. Inspect the four screenshots.')

if __name__=='__main__':
    program, cube, output = (Path(v).resolve() for v in sys.argv[1:])
    output.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as home:
        env=dict(os.environ, HOME=home, XDG_CONFIG_HOME=home, XDG_RUNTIME_DIR=home,
                 VK_DRIVER_FILES='/usr/share/vulkan/icd.d/lvp_icd.json', LP_NUM_THREADS='2')
        env.pop('WAYLAND_DISPLAY',None)
        subprocess.run(['xvfb-run','-n',str(1000+os.getpid()%50000),'-s','-screen 0 1280x820x24',sys.executable,'-B','-c',
                        'from window import drive;from pathlib import Path;import sys;drive(*map(Path,sys.argv[1:]))',
                        program,cube,output],cwd=Path(__file__).resolve().parent,env=env,check=True)
