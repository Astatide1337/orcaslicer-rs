"""Run the Rust window on an isolated X server and compare exported bytes with its CLI job.

Requires the pinned release resources linked at target/resources, Xvfb, XTest
and ImageMagick. Never inject input into the caller's display.
"""
import ctypes
import json
import os
import re
import zipfile
from pathlib import Path
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, 'oracle')
import limit  # noqa: F401


def drive():
    x = ctypes.CDLL('libX11.so.6')
    test = ctypes.CDLL('libXtst.so.6')
    x.XOpenDisplay.restype = ctypes.c_void_p
    display = ctypes.c_void_p(x.XOpenDisplay(None))
    if not display:
        raise RuntimeError('Cannot open Xvfb')

    def flush(delay):
        x.XFlush(display)
        time.sleep(delay)

    def click(a, b):
        test.XTestFakeMotionEvent(display, -1, a, b, 0)
        flush(.35)
        for on in (1, 0):
            test.XTestFakeButtonEvent(display, 1, on, 0)
            flush(.35)

    def key(name):
        code = x.XKeysymToKeycode(display, x.XStringToKeysym(name.encode()))
        for on in (1, 0):
            test.XTestFakeKeyEvent(display, code, on, 0)
            flush(.08)

    def until(condition):
        end = time.monotonic() + 60
        while not condition():
            if app.poll() is not None or time.monotonic() > end:
                raise RuntimeError('Window closed or operation timed out')
            time.sleep(.2)

    def capture(name):
        subprocess.run(['import', '-window', 'root', str(output / (name + '.png'))], check=True)

    output = Path(sys.argv[1]).resolve()
    cube = Path.home() / '.local/share/orcaslicer-rs/reference/tests/data/20mm_cube.obj'
    program = Path(os.environ.get('CARGO_TARGET_DIR', 'target'), 'release/orca-slicer').resolve()
    with tempfile.TemporaryDirectory(prefix='desktop-') as temp:
        root = Path(temp)
        env = dict(os.environ, TMPDIR=temp, HOME=temp, XDG_CONFIG_HOME=temp, XDG_RUNTIME_DIR=temp)
        env.pop('WAYLAND_DISPLAY', None)
        if os.environ.get('ORCA_GUI_ARCHIVE'):
            cube = root / 'multi.gcode.3mf'
            with zipfile.ZipFile(cube, 'w', compression=zipfile.ZIP_DEFLATED) as archive:
                for plate, name in [(1, 'small'), (3, 'offset')]:
                    archive.write(f'crates/gcode-viewer/tests/{name}.gcode', f'Metadata/plate_{plate}.gcode')
        env.pop('DBUS_SESSION_BUS_ADDRESS', None)
        env.update(XDG_CURRENT_DESKTOP='KDE', QT_QPA_PLATFORM='xcb', GDK_BACKEND='x11')
        plugin = None
        if os.environ.get('ORCA_GUI_PLUGIN'):
            plugin = root / 'OrcaSlicer/orca_plugins/Probe'
            plugin.mkdir(parents=True)
            (plugin / 'Probe.py').write_bytes(Path('oracle/plugins/fixture.py').read_bytes())
        app = subprocess.Popen([program, cube], env=env, cwd=root)
        try:
            time.sleep(4)
            # Xvfb has no window manager to assign keyboard focus.
            x.XDefaultRootWindow.restype = ctypes.c_ulong
            window = ctypes.c_ulong(x.XDefaultRootWindow(display))
            parent, ancestor = ctypes.c_ulong(), ctypes.c_ulong()
            children = ctypes.POINTER(ctypes.c_ulong)()
            count = ctypes.c_uint()
            x.XQueryTree(display, window, ctypes.byref(ancestor), ctypes.byref(parent),
                         ctypes.byref(children), ctypes.byref(count))
            for child in children[:count.value]:
                name = ctypes.c_char_p()
                x.XFetchName(display, ctypes.c_ulong(child), ctypes.byref(name))
                if name.value == b'OrcaSlicer':
                    x.XSetInputFocus(display, ctypes.c_ulong(child), 2, 0)
                    flush(.2)
                    break
            else:
                raise RuntimeError('No OrcaSlicer window on Xvfb')
            capture('setup')
            click(380, 366)  # BBL
            time.sleep(3)
            click(724, 303)  # A1 0.4
            click(388, 603)  # Finish
            until(lambda: (root / 'OrcaSlicer/OrcaSlicer.conf').is_file())
            time.sleep(3)
            capture('prepare')
            if plugin:
                until(lambda: json.loads((root / 'OrcaSlicer/OrcaSlicer.conf').read_text()).get('models'))
                time.sleep(3)
                click(286, 10)  # Help
                click(304, 56)  # Plugins
                time.sleep(1)
                capture('plugins')
                assert not (plugin / 'loaded').exists()
                click(66, 219)  # Trust and load
                until(lambda: (plugin / 'loaded').exists())
                click(91, 255)  # Echo
                until(lambda: (plugin.parent / 'config.json').exists())
                click(85, 276)  # Enable Mark for post-processing
                capture('plugins_active')
                click(551, 99)

            if os.environ.get('ORCA_GUI_ARCHIVE'):
                click(45, 95)
                time.sleep(.7)
                capture('all')
                click(42, 254)
                click(94, 10)  # View
                click(90, 267)  # Enable dark Mode
                config = root / 'OrcaSlicer/OrcaSlicer.conf'
                until(lambda: json.loads(config.read_text())['app'].get('dark_color_mode') == '1')
                click(510, 440)
                key('c')
                key('Home')
                time.sleep(1)
                capture('thirdplate')
                return
            if os.environ.get('ORCA_GUI_CALIBRATION'):
                click(232, 11)
                time.sleep(1)
                capture('calmenu')
                click(249, 75)
                time.sleep(1)
                capture('padialog')
                click(34, 192)
                time.sleep(1)
                capture('tower')
                click(1100, 44)
                time.sleep(3)
                capture('towerstatus')
                until(lambda: list(root.glob('orca-gui-*/plate_1.gcode')))
                time.sleep(4)
                capture('towerpreview')
                result, = root.glob('orca-gui-*/plate_1.gcode')
                print(result.stat().st_size, 'calibration G-code bytes')
                return
            click(657, 90)  # Arrange
            time.sleep(.5)
            capture('arranged')
            click(1000, 45)  # Slice all
            until(lambda: list(root.glob('orca-gui-*/result.json')))
            time.sleep(4)
            capture('sliced')
            job, = root.glob('orca-gui-*/plate_1.gcode')
            click(1252, 329)  # Layer slider
            click(1252, 306)  # Add command
            time.sleep(2)
            capture('commands')
            first = job.read_bytes()
            click(989, 460)  # Color change
            until(lambda: not job.exists())
            until(lambda: list(root.glob('orca-gui-*/result.json')))
            time.sleep(4)
            capture('resliced')
            job, = root.glob('orca-gui-*/plate_1.gcode')
            snapshot = job.with_name('project.3mf')
            with zipfile.ZipFile(snapshot) as project:
                ticks = project.read('Metadata/custom_gcode_per_layer.xml')
                if b'type="0"' not in ticks or b'color="#' not in ticks:
                    raise RuntimeError('Missing color change in project')
            check = root / 'repeat'
            check.mkdir()
            subprocess.run([program, '--slice', '1', '--outputdir', check, snapshot],
                           cwd=check, env=env, check=True)
            def stable(data):
                return re.sub(rb'(?m)^(; generated by OrcaSlicer .*?) on [^\n]* at [^\n]*$', rb'\1', data)
            if stable(job.read_bytes()) != stable((check / job.name).read_bytes()):
                raise RuntimeError('Reslice differs from independent CLI')
            print('Color change in project, independent CLI matched, bytes changed beyond timestamp:',
                  stable(first) != stable(job.read_bytes()))
            with zipfile.ZipFile(job.with_name('sliced.gcode.3mf')) as sliced:
                if sliced.read('Metadata/plate_1.gcode') != job.read_bytes():
                    raise RuntimeError('Sliced archive differs from CLI G-code')
            click(1224, 44)

            class WindowAttributes(ctypes.Structure):
                # Xlib.h XWindowAttributes. A titled window may not yet be mapped.
                _fields_ = [
                    ('x', ctypes.c_int), ('y', ctypes.c_int), ('width', ctypes.c_int),
                    ('height', ctypes.c_int), ('border', ctypes.c_int), ('depth', ctypes.c_int),
                    ('visual', ctypes.c_void_p), ('root', ctypes.c_ulong),
                    ('gravity_and_backing', ctypes.c_int * 4), ('planes', ctypes.c_ulong),
                    ('pixel', ctypes.c_ulong), ('save_under', ctypes.c_int), ('colormap', ctypes.c_ulong),
                    ('installed', ctypes.c_int), ('map_state', ctypes.c_int),
                    ('masks', ctypes.c_long * 3), ('override', ctypes.c_int), ('screen', ctypes.c_void_p),
                ]

            def focus_save_dialog():
                x.XQueryTree(display, window, ctypes.byref(ancestor), ctypes.byref(parent),
                             ctypes.byref(children), ctypes.byref(count))
                for child in children[:count.value]:
                    name = ctypes.c_char_p()
                    x.XFetchName(display, ctypes.c_ulong(child), ctypes.byref(name))
                    attributes = WindowAttributes()
                    x.XGetWindowAttributes(display, ctypes.c_ulong(child), ctypes.byref(attributes))
                    if (attributes.map_state == 2 and attributes.width > 300 and name.value
                            and (b'Save' in name.value or b'KDialog' in name.value)):
                        x.XSetInputFocus(display, ctypes.c_ulong(child), 2, 0)
                        flush(.2)
                        return True
                return False

            until(focus_save_dialog)
            capture('save_dialog')
            key('Return')
            until(lambda: list(root.glob('*.gcode')))
            capture('export')
            exported, = root.glob('*.gcode')
            data = exported.read_bytes()
            if plugin:
                expected = ['SliceStarted', 'SliceGeometryFinished', 'GCodeExportStarted',
                            'GCodeExportFinished', 'SlicingJobComplete']
                events = (plugin / 'events').read_text().splitlines()
                if events != expected * 2:
                    raise RuntimeError(events)
                if not job.read_bytes() or data != job.read_bytes() + b'; processed':
                    raise RuntimeError('Expected only the plugin marker after the CLI result')
                print(len(events), 'lifecycle events,', len(data), 'export bytes including marker checked')
                return
            if not data or data != job.read_bytes():
                raise RuntimeError('Export differs from the CLI result')
            print(len(data), 'G-code bytes identical')
        finally:
            if app.poll() is None:
                app.terminate()
            app.wait()


if __name__ == '__main__':
    if len(sys.argv) != 2:
        sys.exit('usage: python3 oracle/gui/flow.py SCREENSHOT_DIRECTORY')
    Path(sys.argv[1]).mkdir(parents=True, exist_ok=True)
    subprocess.run(['xvfb-run', '-a', '-s', '-screen 0 1280x820x24', sys.executable, '-c',
                    'from oracle.gui.flow import drive; drive()', sys.argv[1]], check=True)
