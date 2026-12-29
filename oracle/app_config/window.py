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
                    raise RuntimeError('Setup guide did not show the printers')
                def printers():
                    # The selected view button is green only on the printer page.
                    return max(subprocess.check_output(['import', '-window', 'root', '-crop', '2x8+697+170',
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
                click(64,173)
                capture('restored')
                restored = json.loads(config.read_text())
                for key in ('presets', 'models', 'orca_presets'):
                    assert restored[key] == installed[key], (key, installed[key], restored[key])
            assert app.poll() is None
        finally:
            app.terminate()
            app.wait(timeout=10)
    print('Second launch delivered the model, recent path and backup archive checked. Inspect the four screenshots.')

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
