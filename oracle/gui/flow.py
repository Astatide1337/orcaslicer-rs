"""Run the Rust window on an isolated X server and compare exported bytes with its CLI job.

Requires the pinned release resources linked at target/resources, Xvfb, XTest
and ImageMagick. Never inject input into the caller's display.
"""
import ctypes
import hashlib
import html
import json
import math
import os
import re
import select
import socket
import zipfile
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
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

    def click(a, b, button=1, count=1):
        test.XTestFakeMotionEvent(display, -1, a, b, 0)
        flush(.35)
        for _ in range(count):
            for on in (1, 0):
                test.XTestFakeButtonEvent(display, button, on, 0)
                flush(.07 if count > 1 else .35)
        if count > 1:
            flush(.35)

    def side(a, b, *more):
        """The sidebar was once 90 points longer above these settings."""
        click(a, b - 90, *more)

    def drag(start, end):
        test.XTestFakeMotionEvent(display, -1, *start, 0)
        flush(.2)
        test.XTestFakeButtonEvent(display, 1, 1, 0)
        flush(.2)
        for i in range(1, 9):
            point = tuple(a + (b - a) * i // 8 for a, b in zip(start, end))
            test.XTestFakeMotionEvent(display, -1, *point, 0)
            flush(.08)
        test.XTestFakeButtonEvent(display, 1, 0, 0)
        flush(.4)

    def key(name):
        code = x.XKeysymToKeycode(display, x.XStringToKeysym(name.encode()))
        for on in (1, 0):
            test.XTestFakeKeyEvent(display, code, on, 0)
            flush(.08)

    def ctrl(name):
        held = x.XKeysymToKeycode(display, x.XStringToKeysym(b'Control_L'))
        test.XTestFakeKeyEvent(display, held, 1, 0)
        flush(.08)
        key(name)
        test.XTestFakeKeyEvent(display, held, 0, 0)
        flush(.08)

    def select_all():
        ctrl('a')

    def until(condition):
        end = time.monotonic() + 180
        while not condition():
            if app.poll() is not None or time.monotonic() > end:
                capture('failed')
                raise RuntimeError('Window closed or operation timed out')
            time.sleep(.2)

    def capture(name):
        subprocess.run(['import', '-window', 'root', str(output / (name + '.png'))], check=True)

    def find(words, which=0):
        """Where the window shows these words, read from an enlarged picture of it."""
        capture('find')
        big = str(output / 'find-big.png')
        subprocess.run(['convert', str(output / 'find.png'), '-resize', '300%', big], check=True,
                       stderr=subprocess.DEVNULL)
        table = subprocess.check_output(['tesseract', big, 'stdout', '--psm', '11', 'tsv'], text=True,
                                        stderr=subprocess.DEVNULL)
        rows = [r.split('\t') for r in table.splitlines()[1:]]
        rows = [r for r in rows if len(r) == 12 and r[11].strip()]
        wanted, found = words.split(), []
        for i in range(len(rows) - len(wanted) + 1):
            part = rows[i:i + len(wanted)]
            if [r[11] for r in part] == wanted:
                left, top = int(part[0][6]), int(part[0][7])
                right = int(part[-1][6]) + int(part[-1][8])
                found.append(((left + right) // 6, (top + int(part[0][9]) // 2) // 3))
        if len(found) <= which:
            raise RuntimeError(f'{words!r} is not on the screen')
        return found[which]

    def find_button(word):
        """The lowest place that shows the word alone: the button under a window."""
        places = []
        while True:
            try:
                places.append(find(word, len(places)))
            except RuntimeError:
                return max(places, key=lambda place: place[1])

    def click_label(name, label, crop, *, phrase=False, offset=0):
        capture(name)
        picture = subprocess.check_output(['convert', str(output / (name + '.png')), '-crop',
                                           crop, '-resize', '200%', 'png:-'])
        words = subprocess.check_output(['tesseract', 'stdin', 'stdout', '--psm', '11', 'tsv'],
                                        input=picture).decode().splitlines()[1:]
        lines = {}
        for word in (w.split('\t') for w in words):
            if len(word) == 12 and word[0] == '5':
                lines.setdefault(tuple(word[1:5]), []).append(word)
        for line in lines.values():
            target = label.lower().split()
            actual = [w[11].lower() for w in line]
            starts = range(len(line) - len(target) + 1) if phrase else [0] if actual == target else []
            for index in starts:
                if actual[index:index + len(target)] == target:
                    _, left, top = crop.split('+')
                    x, y, width, height = map(int, line[index][6:10])
                    click(int(left) + x // 2 + width // 4 + offset, int(top) + y // 2 + height // 4)
                    return
        raise RuntimeError(f'{name} is missing the control {label!r}')

    output = Path(sys.argv[1]).resolve()
    cloud_flow = bool(os.environ.get("ORCA_GUI_CLOUD_ACCOUNT"))
    vendor_flow = os.environ.get("ORCA_GUI_VENDOR_UPDATE")
    bambu_lan = bool(os.environ.get("ORCA_GUI_BAMBU_LAN"))
    help_flow = bool(os.environ.get("ORCA_GUI_HELP"))
    reload_flow = bool(os.environ.get("ORCA_GUI_RELOAD_GCODE"))
    print_all = bool(os.environ.get("ORCA_GUI_PRINT_ALL"))
    rack_flow = bool(os.environ.get("ORCA_GUI_RACK"))
    fonts_flow = bool(os.environ.get("ORCA_GUI_EMBOSS_FONTS"))
    assist_flow = bool(os.environ.get("ORCA_GUI_EXTERNAL_ASSIST"))
    object_details = bool(os.environ.get("ORCA_GUI_OBJECT_DETAILS"))
    archive_import = bool(os.environ.get("ORCA_GUI_FILE_ARCHIVE"))
    download_flow = os.environ.get("ORCA_GUI_MODEL_DOWNLOAD")
    cube = Path.home() / '.local/share/orcaslicer-rs/reference/tests/data/20mm_cube.obj'
    program = Path(os.environ.get('CARGO_TARGET_DIR', 'target'), 'release/orca-slicer').resolve()
    with tempfile.TemporaryDirectory(prefix='desktop-') as temp:
        root = Path(temp)
        env = dict(os.environ, TMPDIR=temp, HOME=temp, XDG_CONFIG_HOME=temp, XDG_RUNTIME_DIR=temp, GTK_THEME='Adwaita')
        env.pop('WAYLAND_DISPLAY', None)
        # Other desktop flows use a refused loopback port for automatic OTA requests.
        env['ORCA_PROFILE_UPDATE_URL'] = 'http://127.0.0.1:1/profile'
        if os.environ.get('ORCA_GUI_ARCHIVE'):
            env['GTK_THEME'] = 'Adwaita:dark'  # The program follows the desktop.
            cube = root / 'multi.gcode.3mf'
            with zipfile.ZipFile(cube, 'w', compression=zipfile.ZIP_DEFLATED) as archive:
                for plate, name in [(1, 'small'), (3, 'offset')]:
                    archive.write(f'crates/gcode-viewer/tests/{name}.gcode', f'Metadata/plate_{plate}.gcode')
        if os.environ.get('ORCA_GUI_ORDER'):
            os.environ['ORCA_GUI_TOWER'] = '1'  # The same two cubes with a filament each.
        if os.environ.get('ORCA_GUI_TOWER') or assist_flow:
            # Two cubes with a filament each make the plate need a prime tower.
            profiles = cube.parents[2] / 'resources/profiles/BBL'
            settings = [profiles / 'machine/Bambu Lab A1 0.4 nozzle.json', profiles / 'process/0.20mm Standard @BBL A1.json']
            filament = str(profiles / 'filament/Bambu PLA Basic @BBL A1.json')
            subprocess.run([program, '--load-settings', ';'.join(map(str, settings)), '--load-filaments', f'{filament};{filament}',
                            '--load-filament-ids', '1,2', '--arrange', '1', '--outputdir', root, '--export-3mf', 'two.3mf', cube, cube],
                           check=True, stdout=subprocess.DEVNULL)
            cube = root / 'two.3mf'
        if os.environ.get('ORCA_GUI_PARTS'):
            # Three cubes in a row as the parts of one object.
            rows = []
            for i in range(3):
                rows.append(root / f'cube{i}.obj')
                rows[i].write_text(''.join(
                    'v {} {} {}\n'.format(float(v[1]) + 30 * i, *v[2:]) if (v := line.split()) and v[0] == 'v' else line
                    for line in cube.read_text().splitlines(True)))
            subprocess.run([program, '--assemble', '--outputdir', root, '--export-3mf', 'parts.3mf', *rows],
                           check=True, stdout=subprocess.DEVNULL)
            cube = root / 'parts.3mf'
        env.pop('DBUS_SESSION_BUS_ADDRESS', None)
        env.update(XDG_CURRENT_DESKTOP='KDE', QT_QPA_PLATFORM='xcb', GDK_BACKEND='x11')
        safety = os.environ.get('ORCA_GUI_SAFETY')
        dialogs = os.environ.get('ORCA_GUI_DIALOGS') or safety
        device = os.environ.get('ORCA_GUI_DEVICE') or dialogs or print_all or rack_flow or assist_flow
        controls = device and os.environ.get('ORCA_GUI_DEVICE_CONTROLS')
        if controls:
            env['ORCA_GUI_FLEET'] = '1'
        if device:
            listener = socket.socket()
            listener.bind(('127.0.0.1', 0))
            listener.listen(1)
            listener.settimeout(30)
            env['ORCA_GUI_DEVICE'] = str(listener.getsockname()[1])
            program = program.parent / 'examples/lan_monitor'
        moonraker = None
        if os.environ.get('ORCA_GUI_MOONRAKER'):
            from oracle.gui.moonraker import Printer
            moonraker = Printer(root, cube.parents[2] / 'resources')
        plugin = None
        if os.environ.get('ORCA_GUI_PLUGIN'):
            plugin = root / 'OrcaSlicer/orca_plugins/Probe'
            plugin.mkdir(parents=True)
            (plugin / 'Probe.py').write_bytes(Path('oracle/plugins/fixture.py').read_bytes())
        plugins_dialog = os.environ.get('ORCA_GUI_PLUGINS')
        if plugins_dialog:
            wheel = root / 'probe-1-py3-none-any.whl'
            with zipfile.ZipFile(wheel, 'w', compression=zipfile.ZIP_DEFLATED) as archive:
                source = Path('oracle/plugins/fixture.py').read_text()
                archive.writestr('probe.py', source.replace('Path(__file__).parent', 'Path(__file__).parent.parent'))
                archive.writestr('probe-1.dist-info/METADATA', 'Name: Probe\nVersion: 1\nSummary: Local fixture\n')
                archive.writestr('probe-1.dist-info/WHEEL', 'Wheel-Version: 1.0\nTag: py3-none-any\n')
                archive.writestr('probe-1.dist-info/RECORD', 'probe.py,,\n')
            tool = root / 'tools/kdialog'
            tool.parent.mkdir()
            tool.write_text('#!/bin/sh\ntest "$1" = --getopenfilename || exit 1\nprintf "%s\\n" "$PWD/probe-1-py3-none-any.whl"\n')
            tool.chmod(0o700)
            env['PATH'] = f"{tool.parent}:{env['PATH']}"
        if os.environ.get("ORCA_GUI_DESIGN"):
            config = root / "OrcaSlicer/OrcaSlicer.conf"
            if os.environ.get("ORCA_GUI_MCP"):
                env["ORCA_CAD_MCP"] = str(root/"design.sock")
            config.parent.mkdir()
            config.write_text(json.dumps({"app": {"version": "2.5.5", "enable_cad_feature": True, "backup_switch": True, "backup_interval": "1"}}))
        grouping = os.environ.get('ORCA_GUI_GROUPING') == '1'
        migrate = os.environ.get('ORCA_GUI_MIGRATE')
        bundles = os.environ.get('ORCA_GUI_BUNDLES')
        purge = os.environ.get('ORCA_GUI_PURGE')
        nozzle = os.environ.get('ORCA_GUI_NOZZLE')
        if (grouping or migrate or bundles or purge or nozzle or reload_flow or print_all or rack_flow
                or assist_flow or object_details or archive_import or download_flow or fonts_flow):
            data = root / 'OrcaSlicer'
            system = data / 'system'
            system.mkdir(parents=True)
            profiles = cube.parents[2] / 'resources/profiles'
            for name in ('BBL', 'BBL.json', 'OrcaFilamentLibrary', 'OrcaFilamentLibrary.json'):
                (system / name).symlink_to(profiles / name)
            (data / 'OrcaSlicer.conf').write_text(json.dumps({
                'app': {'version': '2.5.5'},
                'presets': {'machine': 'Bambu Lab H2D 0.4 nozzle',
                            'process': '0.20mm Standard @BBL H2D',
                            'filament': 'Bambu PLA Basic @BBL H2D'},
            } if grouping or migrate else {
                'app': {'version': '2.5.5'},
                'presets': {'machine': 'Bambu Lab H2C 0.4 nozzle', 'process': '0.20mm Standard @BBL H2C',
                            'filament': 'Bambu PLA Basic @BBL H2C'},
            } if rack_flow else {
                'app': {'version': '2.5.5'},
                'presets': {'machine': 'Bambu Lab A1 0.4 nozzle', 'process': '0.20mm Standard @BBL A1',
                            'filament': 'Bambu PLA Basic @BBL A1'},
            } if assist_flow or fonts_flow else {
                'app': {'version': '2.5.5', **({'save_project_choise': 'no'} if fonts_flow else {})},
                'presets': {'machine': 'My A1', 'process': 'My draft', 'filament': 'My PLA @My A1'},
                'models': [{'vendor': 'BBL', 'model': 'Bambu Lab A1', 'nozzle_diameter': '"0.4"'}],
            } if bundles else {
                'app': {'version': '2.5.5'},
                # A filament that nozzle_incompatibles.json lists for this nozzle.
                'presets': {'machine': 'Bambu Lab X1 Carbon 0.6 nozzle',
                            'process': '0.30mm Standard @BBL X1C 0.6 nozzle',
                            'filament': 'Bambu PLA Silk @BBL X1C'},
            } if nozzle else {
                'app': {'version': '2.5.5'},
                'presets': {'machine': 'Bambu Lab A2L 0.4 nozzle', 'process': '0.20mm Standard @BBL A2L',
                            'filament': 'Bambu PLA Basic @BBL A2L 0.4 nozzle'},
            }))
        if object_details or archive_import or download_flow:
            tool = root / 'tools/kdialog'
            tool.parent.mkdir()
            tool.write_text('#!/bin/sh\nprintf "%s\\n" "$PWD/details.3mf"\n')
            tool.chmod(0o755)
            env['PATH'] = f"{tool.parent}:{env['PATH']}"
        if fonts_flow:
            tool = root / 'tools/kdialog'
            tool.parent.mkdir()
            tool.write_text('#!/bin/sh\ncat "$PWD/emboss-path"\n')
            tool.chmod(0o755)
            env['PATH'] = f"{tool.parent}:{env['PATH']}"
        if print_all:
            tool = root / 'tools/kdialog'
            tool.parent.mkdir()
            tool.write_text('#!/bin/sh\nprintf "%s\\n" "$ORCA_TEST_MODEL"\n')
            tool.chmod(0o755)
            env['PATH'] = f"{tool.parent}:{env['PATH']}"
            env['ORCA_TEST_MODEL'] = str(cube)
        if migrate:
            # The parent listed the P1P with a 0.6 mm nozzle in an older release.
            old = data / 'user/default/filament/Old ABS.json'
            old.parent.mkdir(parents=True)
            old.write_text('{"name":"Old ABS","from":"User","version":"2.4.0.0","inherits":"Bambu ABS @BBL P1P"}')
            original = old.read_bytes()
        filament_flow = any(os.environ.get(f'ORCA_GUI_{mode}') for mode in ('MIXED', 'DECOMPOSE', 'GCODE_EDITOR', 'BED'))
        mixed_drop = os.environ.get('ORCA_GUI_MIXED_DROP')
        if grouping or filament_flow or mixed_drop or any(
                os.environ.get('ORCA_GUI_' + key) for key in ('UNDO_SAVE', 'PUBLISH', 'FIT')):
            # Accepts the suggested name in the working folder.
            tool = root / 'tools/kdialog'
            tool.parent.mkdir()
            tool.write_text('#!/bin/sh\nprintf "%s\\n" "$2"\n')
            if mixed_drop:
                env['EXTRA_OBJ'] = str(cube)
                tool.write_text('#!/bin/sh\nif [ "$1" = --getopenfilename ]; then\n'
                                '  printf "%s\\n" "$HOME/z.3mf" "$EXTRA_OBJ" "$HOME/a.3mf"\n'
                                'else printf "%s\\n" "$2"; fi\n')
            tool.chmod(0o755)
            env['PATH'] = f"{tool.parent}:{env['PATH']}"
        if bundles:
            user = root / 'OrcaSlicer/user/default'
            for kind, name, parent in (('machine', 'My A1', 'Bambu Lab A1 0.4 nozzle'),
                                       ('filament', 'My PLA @My A1', 'Bambu PLA Basic @BBL A1'),
                                       ('process', 'My draft', '0.20mm Standard @BBL A1')):
                (user / kind).mkdir(parents=True)
                extra = {'machine': {'printer_settings_id': name},
                         'filament': {'filament_settings_id': [name], 'nozzle_temperature': ['211', '211']},
                         'process': {'print_settings_id': name, 'wall_loops': '4'}}[kind]
                if kind != 'machine':
                    extra['compatible_printers'] = ['My A1', 'Bambu Lab A1 0.4 nozzle']
                (user / kind / f'{name}.json').write_text(json.dumps(
                    {'name': name, 'from': 'User', 'version': '2.5.5.0', 'inherits': parent, **extra}))
            # Folders are answered with ./shared and files with the lines of ./chosen.
            (root / 'shared').mkdir()
            tool = root / 'tools/kdialog'
            tool.parent.mkdir()
            tool.write_text('#!/bin/sh\nif [ "$1" = --getexistingdirectory ]; then echo "$PWD/shared"; else cat chosen; fi\n')
            tool.chmod(0o755)
            env['PATH'] = f"{tool.parent}:{env['PATH']}"
        help_server = None
        requests = []
        if help_flow:
            from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
            from threading import Thread

            class Releases(BaseHTTPRequestHandler):
                def do_GET(self):
                    requests.append(self.path)
                    body = json.dumps([{"tag_name": "v2.5.6", "prerelease": False,
                                        "html_url": "https://github.com/OrcaSlicer/OrcaSlicer/releases/tag/v2.5.6",
                                        "body": "## Loopback release notes\nA fixture for Check for Updates."}]).encode()
                    if len(requests) > 1:
                        body = b"[]"
                    self.send_response(200)
                    self.send_header("Content-Length", str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)

                def log_message(self, *args):
                    pass

            help_server = ThreadingHTTPServer(("127.0.0.1", 0), Releases)
            Thread(target=help_server.serve_forever, daemon=True).start()
            config = root / "OrcaSlicer/OrcaSlicer.conf"
            config.parent.mkdir(exist_ok=True)
            config.write_text(json.dumps({"app": {"version": "2.5.5",
                "version_check_url": f"http://127.0.0.1:{help_server.server_port}/latest"}}))
            tools = root / "tools"
            tools.mkdir()
            chooser = tools / "kdialog"
            chooser.write_text('#!/bin/sh\nprintf "%s\\n" "$2"\n')
            chooser.chmod(0o755)
            env["PATH"] = f"{tools}:{env['PATH']}"
        if vendor_flow:
            from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
            from urllib.parse import parse_qs, urlsplit

            data = root / 'OrcaSlicer'
            system = data / 'system'
            system.mkdir(parents=True)
            resources = cube.parents[2] / 'resources/profiles'
            library = 'OrcaFilamentLibrary'
            for name in ('BBL', 'BBL.json', library, f'{library}.json'):
                (system / name).symlink_to(resources / name)
            manifest = json.loads((resources / f'{library}.json').read_text())
            manifest['version'] = '99.00.00.01'
            manifest['force_update'] = '1' if vendor_flow == 'forced' else '0'
            archive_path = root / 'vendor.zip'
            with zipfile.ZipFile(archive_path, 'w', compression=zipfile.ZIP_DEFLATED) as archive:
                archive.writestr(f'{library}.json', json.dumps(manifest))
                for path in (resources / library).rglob('*'):
                    if path.is_file():
                        archive.write(path, path.relative_to(resources))
            payload = archive_path.read_bytes()
            digest = hashlib.sha256(payload).hexdigest()
            user_file = data / 'user/default/process/Local draft.json'
            user_file.parent.mkdir(parents=True)
            local = json.dumps({'name': 'Local draft', 'from': 'User', 'version': '2.5.5.0',
                                'inherits': '0.20mm Standard @BBL A1', 'wall_loops': '4'})
            user_file.write_text(local)
            (data / 'OrcaSlicer.conf').write_text(json.dumps({
                'app': {'version': '2.5.5'},
                'presets': {'machine': 'Bambu Lab A1 0.4 nozzle', 'process': 'Local draft',
                            'filament': 'Bambu PLA Basic @BBL A1'},
            }))

            class Vendor(BaseHTTPRequestHandler):
                def do_GET(self):
                    uri = urlsplit(self.path)
                    query = parse_qs(uri.query)
                    requests.append((uri.path, query))
                    if uri.path == '/archive':
                        body = payload
                    elif query.get('vendor') == [library]:
                        body = json.dumps({
                            'vendor_version': manifest['version'],
                            'download_url': f'http://127.0.0.1:{self.server.server_port}/archive',
                            'sha256': digest,
                            'changelog': 'Loopback vendor release notes',
                        }).encode()
                    else:
                        body = b'{}'
                    self.send_response(200)
                    self.send_header('Content-Length', str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)

                def log_message(self, *args):
                    pass

            vendor_server = ThreadingHTTPServer(('127.0.0.1', 0), Vendor)
            threading.Thread(target=vendor_server.serve_forever, daemon=True).start()
            env['ORCA_PROFILE_UPDATE_URL'] = f'http://127.0.0.1:{vendor_server.server_port}/profile'
        if cloud_flow:
            from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
            from urllib.parse import parse_qs, urlencode, urlsplit
            from urllib.request import urlopen

            data = root / 'OrcaSlicer'
            system = data / 'system'
            system.mkdir(parents=True)
            profiles = cube.parents[2] / 'resources/profiles'
            for name in ('BBL', 'BBL.json', 'OrcaFilamentLibrary', 'OrcaFilamentLibrary.json'):
                (system / name).symlink_to(profiles / name)
            profile_id = 'b4305663-eae9-47bb-a73f-782d689abdff'
            remote = {'id': profile_id, 'name': 'Cloud draft', 'updated_time': 21,
                      'content': {'name': 'Cloud draft', 'type': 'print', 'version': '2.5.5.0',
                                  'inherits': '0.20mm Standard @BBL A1', 'wall_loops': '4'}}

            # Presets made without an account, which the first sign-in offers to copy.
            migrates = os.environ['ORCA_GUI_CLOUD_ACCOUNT'] == 'migrate'
            if migrates:
                local_draft = data / 'user/default/process/Local draft.json'
                local_draft.parent.mkdir(parents=True)
                local_draft.write_text(json.dumps({
                    'from': 'User', 'inherits': '0.20mm Standard @BBL A1', 'name': 'Local draft',
                    'print_settings_id': 'Local draft', 'version': '2.5.5.0', 'wall_loops': '5'}))

            class Cloud(BaseHTTPRequestHandler):
                def answer(self, body, code=200):
                    body = json.dumps(body).encode()
                    self.send_response(code)
                    self.send_header('Content-Type', 'application/json')
                    self.send_header('Content-Length', str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)

                def do_POST(self):
                    payload = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
                    requests.append((self.path, payload))
                    if self.path == '/auth/v1/token?grant_type=pkce':
                        assert payload['auth_code'] == 'test-code' and len(payload['code_verifier']) == 43
                        self.answer({'access_token': 'test-access', 'refresh_token': 'test-refresh',
                                     'user': {'id': 'test-user', 'user_metadata': {'username': 'CloudTester'}}})
                    elif self.path == '/auth/v1/logout?scope=local':
                        assert self.headers['Authorization'] == 'Bearer test-access'
                        self.answer({})
                    elif self.path == '/api/v1/sync/push' and migrates:
                        self.answer({'updated_time': 30})
                    else:
                        self.answer({}, 404)

                def do_GET(self):
                    requests.append((self.path, {}))
                    if self.path == '/api/v1/sync/pull':
                        assert self.headers['Authorization'] == 'Bearer test-access'
                        self.answer({} if migrates else {'upserts': [remote], 'next_cursor': 21})
                    elif self.path == '/api/v1/sync/pull?cursor=21':
                        self.answer({'next_cursor': 21})
                    else:
                        self.answer({}, 404)

                def log_message(self, *args):
                    pass

            cloud_server = ThreadingHTTPServer(('127.0.0.1', 0), Cloud)
            threading.Thread(target=cloud_server.serve_forever, daemon=True).start()
            endpoint = f'http://127.0.0.1:{cloud_server.server_port}'
            (data / 'OrcaSlicer.conf').write_text(json.dumps({
                'app': {'version': '2.5.5', 'orca_api_url': endpoint, 'orca_auth_url': endpoint,
                        'use_encrypted_token_file': True, 'sync_user_preset': True},
                'presets': {'machine': 'Bambu Lab A1 0.4 nozzle', 'process': '0.20mm Standard @BBL A1',
                            'filament': 'Bambu PLA Basic @BBL A1'},
            }))
            browser = root / 'browser'
            browser.write_text('#!/bin/sh\nprintf "%s\n" "$1" > "$ORCA_TEST_BROWSER_URL"\n')
            browser.chmod(0o700)
            browser_url = root / 'browser-url'
            env.update(BROWSER=str(browser), ORCA_TEST_BROWSER_URL=str(browser_url), ORCA_LOOPBACK_PORT='0')
        download_server = None
        opened = cube
        if archive_import:
            opened = root / 'models.zip'
            with zipfile.ZipFile(opened, 'w') as archive:
                archive.write(cube, 'alpha.obj')
                archive.write(cube, 'sub/bravo.obj')
        if download_flow:
            from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
            from threading import Event, Thread

            download_started, finish_download = Event(), Event()
            model_bytes = cube.read_bytes()

            class ModelDownload(BaseHTTPRequestHandler):
                def do_GET(self):
                    if self.path != '/fixture.obj':
                        self.send_error(404)
                        return
                    self.send_response(200)
                    self.send_header('Content-Length', str(len(model_bytes)))
                    self.end_headers()
                    self.wfile.write(model_bytes[:64])
                    self.wfile.flush()
                    download_started.set()
                    if finish_download.wait(30):
                        self.wfile.write(model_bytes[64:])

                def log_message(self, *args):
                    pass

            download_server = ThreadingHTTPServer(('127.0.0.1', 0), ModelDownload)
            Thread(target=download_server.serve_forever, daemon=True).start()
            opened = f'orcaslicer://open/?file=http://127.0.0.1:{download_server.server_port}/fixture.obj'
            env['NO_PROXY'] = env['no_proxy'] = '127.0.0.1'
        if reload_flow:
            opened = root / 'belt.gcode'
            fixture = Path('crates/gcode-viewer/tests/offset.gcode').read_text()
            fixture = fixture.replace('; belt_printer = 0', '; belt_printer = 1').replace(
                '; CONFIG_BLOCK_END', '; CONFIG_BLOCK_END\n; belt_slice_rotation_angle = 45')
            opened.write_text(fixture)
        native_printer = None
        if bambu_lan:
            from oracle.gui.bambu_lan import CODE, Printer
            data = root / 'OrcaSlicer'
            system = data / 'system'
            system.mkdir(parents=True)
            profiles = cube.parents[2] / 'resources/profiles'
            for name in ('BBL', 'BBL.json', 'OrcaFilamentLibrary', 'OrcaFilamentLibrary.json'):
                (system / name).symlink_to(profiles / name)
            (data / 'OrcaSlicer.conf').write_text(json.dumps({
                'app': {'version': '2.5.5'},
                'presets': {'machine': 'Bambu Lab A1 0.4 nozzle', 'process': '0.20mm Standard @BBL A1',
                            'filament': 'Bambu PLA Basic @BBL A1'},
            }))
            native_printer = Printer(root / "native-printer", 2021, 8883, 990)
        app = subprocess.Popen([program, opened], env=env, cwd=root)
        try:
            if native_printer:
                def text(name, crop='1280x450+0+0'):
                    capture(name)
                    picture = subprocess.check_output(['convert', str(output / (name + '.png')), '-crop',
                                                       crop, '-resize', '200%', 'png:-'])
                    return subprocess.check_output(
                        ['tesseract', 'stdin', 'stdout', '--psm', '11'], input=picture,
                        stderr=subprocess.DEVNULL, env=dict(os.environ, OMP_THREAD_LIMIT='1')).decode()

                until(lambda: 'Bambu Lab A1' in text('native-prepare', '344x320+0+0'))
                click(1109, 44)
                until(lambda: list(root.glob('orca-gui-*/sliced.gcode.3mf')))
                until(lambda: 'Slice complete' in text('native-sliced', '470x165+810+655'))
                click(415, 45)
                until(lambda: 'Select Printer' in text('native-device'))
                click_label('native-picker-button', 'Select Printer', '1280x180+0+0')
                until(lambda: 'Loopback Bambu' in text('native-discovery'))
                click_label('native-announcement', 'Loopback Bambu', '1280x500+0+0', phrase=True)
                until(lambda: 'Access code' in text('native-pairing'))
                click_label('native-code-input', 'Access code', '1280x600+0+0', offset=82)
                # Xvfb runs without a window manager to set keyboard focus.
                x.XDefaultRootWindow.restype = ctypes.c_ulong
                ancestor, parent = ctypes.c_ulong(), ctypes.c_ulong()
                children, count = ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint()
                x.XQueryTree(display, ctypes.c_ulong(x.XDefaultRootWindow(display)),
                             ctypes.byref(ancestor), ctypes.byref(parent), ctypes.byref(children), ctypes.byref(count))
                focused = False
                for child in children[:count.value]:
                    name = ctypes.c_char_p()
                    x.XFetchName(display, ctypes.c_ulong(child), ctypes.byref(name))
                    if name.value == b'OrcaSlicer':
                        x.XSetInputFocus(display, ctypes.c_ulong(child), 2, 0)
                        focused = True
                    if name:
                        x.XFree(name)
                    if focused:
                        break
                if children:
                    x.XFree(children)
                assert focused, "OrcaSlicer main window is missing"
                flush(.2)
                for digit in CODE:
                    key(digit)
                click_label('native-connect', 'Connect', '1280x600+0+0')

                def status_visible():
                    screen = text('native-status', '1280x570+0+0')
                    return all(word in screen for word in ('Loopback Bambu', '54.5', '218.0', 'IDLE'))

                until(status_visible)
                found, = (data / 'bambu-lan').glob('*.json')
                assert found.stat().st_mode & 0o777 == 0o600
                assert json.loads(found.read_text())['code'] == CODE

                def reports():
                    return [json.loads(line) for line in (native_printer.root / "mqtt").read_text().splitlines()]

                def uploaded():
                    return list(native_printer.root.glob('*.3mf'))

                click_label('native-print-button', 'Print', '140x170+0+306', phrase=True)
                until(lambda: 'Send print job' in text('native-send-dialog', '470x150+18+83'))
                click(99, 258)  # Send only
                until(lambda: 'File uploaded' in text('native-sent'))
                assert not any(packet.get('print', {}).get('command') == 'project_file' for packet in reports())

                click_label('native-print-again', 'Print', '140x170+0+306', phrase=True)
                until(lambda: 'Send print job' in text('native-print-dialog', '470x150+18+83'))
                click(40, 258)  # Print
                if 'Confirm' in text('native-confirmation'):
                    click_label('native-confirm-button', 'Confirm', '900x650+100+50')
                until(lambda: 'Printer accepted the print request' in text('native-accepted'))
                expected, = root.glob('orca-gui-*/sliced.gcode.3mf')
                assert len(uploaded()) == 2
                assert all(path.read_bytes() == expected.read_bytes() for path in uploaded())
                submitted, = [packet['print'] for packet in reports()
                              if packet.get('print', {}).get('command') == 'project_file']
                assert submitted['param'] == 'Metadata/plate_1.gcode'
                print("Native Bambu Device displayed SSDP and MQTT status, then sent and printed the sliced archive over FTPS.")
                return
            if device:
                client, _ = listener.accept()
                client.settimeout(10)
                printer = next(case['discovery'] for case, *_ in json.loads(Path('oracle/device/fixtures.json').read_text())
                               if case.get('discovery', {}).get('connect_type', 'cloud') != 'cloud')
                # HMS.cpp selects its local resource by the three-byte device ID prefix.
                model = 'O1C2' if rack_flow else 'N9' if print_all else 'N6' if safety else 'N2S'
                printer.update(dev_id='093-loopback', dev_type=model)
                client.sendall((json.dumps(printer) + '\n').encode())
                def report(state, **overrides):
                    data = {'command': 'push_status', 'gcode_state': state, 'mc_percent': 45,
                            'bed_temper': 54.5, 'bed_target_temper': 55, 'nozzle_temper': 218,
                            'nozzle_target_temper': 220, 'chamber_temper': 32, 'fan_gear': 4210816,
                            'layer_num': 9, 'total_layer_num': 20, 'mc_remaining_time': 11,
                            'subtask_name': cube.name, 'sdcard': True, 'hms': [{'attr': 0x0C000200, 'code': 0x10001}],
                            'ams': {'ams_exist_bits': '1', 'tray_exist_bits': '2', 'tray_now': '1',
                                    'ams': [{'id': '0', 'humidity_raw': '29', 'temp': '25.5',
                                             'tray': [{'id': '0'}, {'id': '1', 'tray_type': 'PLA',
                                                       'tray_info_idx': 'GFL99', 'remain': 67,
                                                       'nozzle_temp_min': '190', 'nozzle_temp_max': '230',
                                                                 'tray_color': '00FF00FF'}, {'id': '2'}, {'id': '3'}]}]}}
                    data.update(overrides)
                    client.sendall((json.dumps({'print': data}) + '\n').encode())
                report('RUNNING')
                if env.get('ORCA_GUI_FLEET'):
                    first = client
                    client, _ = listener.accept()
                    client.settimeout(10)
                    second = client
                    printer.update(dev_id='093-secondary', dev_name='Second')
                    client.sendall((json.dumps(printer) + '\n').encode())
                    report('IDLE', **({'cfg': '0', 'fun': '0', 'aux': '0', 'stat': '0'} if controls else {}))
                    client = first
                    report('IDLE')
            time.sleep(4)
            # Xvfb has no window manager to assign keyboard focus.
            x.XDefaultRootWindow.restype = ctypes.c_ulong
            window = ctypes.c_ulong(x.XDefaultRootWindow(display))
            parent, ancestor = ctypes.c_ulong(), ctypes.c_ulong()
            children = ctypes.POINTER(ctypes.c_ulong)()
            count = ctypes.c_uint()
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

            def focus_main_window():
                x.XQueryTree(display, window, ctypes.byref(ancestor), ctypes.byref(parent),
                             ctypes.byref(children), ctypes.byref(count))
                for child in children[:count.value]:
                    name = ctypes.c_char_p()
                    x.XFetchName(display, ctypes.c_ulong(child), ctypes.byref(name))
                    if name.value == b'OrcaSlicer':
                        attributes = WindowAttributes()
                        x.XGetWindowAttributes(display, ctypes.c_ulong(child), ctypes.byref(attributes))
                        if attributes.map_state == 2:
                            x.XSetInputFocus(display, ctypes.c_ulong(child), 2, 0)
                            flush(.2)
                            return True
                return False

            def pixels(crop):
                return subprocess.check_output(['import', '-window', 'root', '-crop', crop,
                                                '-depth', '8', 'gray:-'])

            def wizard_visible():
                # A white page over a dimmed menu bar.
                return min(pixels('8x8+300+600')) > 240 and max(pixels('8x8+500+6')) < 230

            until(focus_main_window)
            if nozzle:
                flush(3)
                capture('nozzle')
                # The notification, enlarged so that its small text is read.
                subprocess.run(['convert', str(output / 'nozzle.png'), '-crop', '320x90+870+670', '-resize', '300%',
                                str(output / 'notice.png')], check=True)
                shown = subprocess.check_output(['tesseract', str(output / 'notice.png'), 'stdout'],
                                                text=True, stderr=subprocess.DEVNULL)
                if 'not recommended to print the following filament' not in ' '.join(shown.split()):
                    raise RuntimeError(shown)
                print('The window warns of PLA Silk in a 0.6 mm nozzle')
                return
            if cloud_flow:
                click(67, 43)  # Home
                click_label('cloud-home', 'Login', '170x280+0+65')
                click_label('cloud-login', 'GitHub', '680x450+300+170')
                until(lambda: browser_url.exists() and browser_url.stat().st_size > 0)
                auth = urlsplit(browser_url.read_text().strip())
                assert f'{auth.scheme}://{auth.netloc}' == endpoint and auth.path == '/auth/v1/authorize'
                query = parse_qs(auth.query)
                assert query['provider'] == ['github'] and query['code_challenge_method'] == ['s256']
                with urlopen(query['redirect_to'][0] + '?' +
                             urlencode({'state': query['state'][0], 'code': 'test-code'}), timeout=10) as response:
                    assert response.status == 200
                if migrates:
                    until(lambda: any(path.startswith('/api/v1/sync/pull') for path, _ in requests))
                    flush(1)
                    capture('cloud-migrate')
                    click(424, 447)  # Yes
                    copied = data / 'user/test-user/process/Local draft.json'
                    until(copied.exists)
                    until(lambda: any(path == '/api/v1/sync/push' for path, _ in requests))
                    pushed = next(body for path, body in requests if path == '/api/v1/sync/push')
                    assert (pushed['name'], pushed['content']['wall_loops']) == ('Local draft', '5')
                    until(lambda: 'updated_time = 30' in copied.with_suffix('.info').read_text())
                    assert local_draft.exists() and not local_draft.with_suffix('.info').exists()
                    flush(1)
                    capture('cloud-migrated')
                    cloud_server.shutdown()
                    print('Cloud desktop flow copied a local preset to the new account and synced it')
                    return
                synced = data / 'user/test-user/process/Cloud draft.json'
                token = data / 'orca_refresh_token.sec'
                until(synced.exists)
                assert json.loads(synced.read_text())['wall_loops'] == '4'
                assert token.stat().st_mode & 0o777 == 0o600
                flush(1)
                click_label('cloud-signed-in', 'CloudTester', '180x280+0+65')
                click_label('cloud-account-menu', 'Log Out', '280x360+0+65')
                capture('cloud-sign-out')
                click(586, 419)  # Yes
                until(lambda: not token.exists())
                assert any(path.startswith('/auth/v1/logout') for path, _ in requests)
                assert synced.exists()
                flush(.5)
                capture('cloud-signed-out')
                cloud_server.shutdown()
                print('Cloud desktop flow signed in via loopback, synced a preset, and signed out')
                return
            if vendor_flow:
                until(lambda: any(path == '/archive' for path, _ in requests))
                if vendor_flow != 'forced':
                    def open_vendor_notice():
                        try:
                            click_label('vendor-update-notice', 'More', '1275x810+0+0')
                            return True
                        except RuntimeError:
                            return False

                    until(open_vendor_notice)
                    capture('vendor-update-offer')
                    click(373, 513)  # OK
                active = system / f'{library}.json'
                until(lambda: not active.is_symlink()
                      and json.loads(active.read_text())['version'] == manifest['version'])
                assert user_file.read_text() == local
                assert ('/profile', {'vendor': ['BBL'], 'orca_version': ['2.5.5']}) in requests
                assert ('/profile', {'vendor': [library], 'orca_version': ['2.5.5']}) in requests
                flush(.7)
                capture('vendor-update-installed')
                vendor_server.shutdown()
                print(f'Vendor desktop flow ({vendor_flow}) installed the loopback archive and preserved the user preset')
            if fonts_flow:
                def write(value):
                    for char in value:
                        key('space' if char == ' ' else char)

                def read_config():
                    return json.loads((root / 'OrcaSlicer/OrcaSlicer.conf').read_text())

                def locate(label, crop='580x660+340+75'):
                    capture('emboss-controls')
                    picture = subprocess.check_output(['convert', str(output / 'emboss-controls.png'),
                                                       '-crop', crop, '-resize', '200%', 'png:-'])
                    words = subprocess.check_output(['tesseract', 'stdin', 'stdout', '--psm', '11', 'tsv'],
                                                    input=picture, stderr=subprocess.DEVNULL).decode().splitlines()
                    lines = {}
                    for word in (row.split('\t') for row in words[1:]):
                        if len(word) == 12 and word[0] == '5':
                            lines.setdefault(tuple(word[1:5]), []).append(word)
                    tokens = label.lower().split()
                    for line in lines.values():
                        for i in range(len(line) - len(tokens) + 1):
                            if [w[11].lower() for w in line[i:i + len(tokens)]] == tokens:
                                _, left, top = crop.split('+')
                                x, y, width, height = map(int, line[i][6:10])
                                return int(left) + x // 2 + width // 4, int(top) + y // 2 + height // 4
                    raise RuntimeError(f'Cannot find {label!r} in emboss controls')

                def press(label, dx=0, dy=0, **more):
                    x, y = locate(label, **more)
                    click(x + dx, y + dy)

                def open_text():
                    key('space')
                    flush(.5)
                    write('add text')
                    key('Return')
                    flush(1.5)

                def pick_font(family, screenshot):
                    x, y = locate('Font')
                    click(x + 140, y)
                    flush(.4)
                    write(family.lower())
                    flush(.6)
                    capture(screenshot)
                    crop = f'160x195+{x + 23}+{y + 37}'
                    press(family, crop=crop)

                open_text()
                press('Text', dx=25, dy=46)
                select_all()
                write('sample')
                pick_font('Liberation Sans', 'emboss-font-search')
                font_x, font_y = locate('Font')
                click(font_x + 328, font_y)  # Italic
                click(font_x + 347, font_y)  # Bold
                press('Save as new style')
                select_all()
                write('sample style')
                press('OK')
                until(lambda: read_config().get('font:6', {}).get('name') == 'sample style')
                style = read_config()['font:6']
                assert style['descriptor'] == 'Liberation Sans Bold Italic 10', style

                press('Rename style')
                select_all()
                write('renamed style')
                press('OK')
                until(lambda: read_config()['font:6']['name'] == 'renamed style')
                press('Cancel')
                app.terminate()
                app.wait(timeout=10)
                app = subprocess.Popen([program, opened], env=env, cwd=root)
                until(focus_main_window)
                flush(1)
                # A forced restart may offer to recover the disposable test cube.
                try:
                    locate('OrcaSlicer - Restore')
                except RuntimeError:
                    pass
                else:
                    press('No')
                    flush(1)
                open_text()
                locate('renamed style')
                press('Remove style')
                press('OK')
                until(lambda: 'font:6' not in read_config())
                press('Text', dx=25, dy=46)
                select_all()
                write('sample')

                pick_font('Noto Sans CJK KR', 'emboss-collection-font')
                press('Advanced')
                collection_x, collection_y = locate('Collection')
                click(collection_x + 88, collection_y)
                click(collection_x + 60, collection_y + 46)  # Collection face 1.
                capture('emboss-collection')
                press('Apply')
                flush(2)
                saved = root / 'emboss.3mf'
                (root / 'emboss-path').write_text(str(saved))
                ctrl('s')
                until(saved.exists)
                with zipfile.ZipFile(saved) as archive:
                    entries = {name: archive.read(name) for name in archive.namelist()}
                settings = entries['Metadata/model_settings.config'].decode()
                assert 'face_name="Noto Sans CJK KR"' in settings and 'collection="1"' in settings, settings
                assert 'font_descriptor_type="wxFontDescriptor_Linux"' in settings, settings
                (output / 'emboss.3mf').write_bytes(saved.read_bytes())

                if reference := os.environ.get('ORCA_GUI_EMBOSS_REFERENCE'):
                    rewritten = root / 'emboss-original.3mf'
                    subprocess.run([reference, 'bbs', rewritten], input=str(saved) + '\n',
                                   text=True, stdout=subprocess.DEVNULL, check=True)

                    def font_fields(path):
                        with zipfile.ZipFile(path) as archive:
                            config = archive.read('Metadata/model_settings.config').decode()
                        tag, = re.findall(r'<slic3rpe:text ([^>]+)>', config)
                        return {key: html.unescape(value) for key, value in re.findall(r'(\w+)="([^"]*)"', tag)}

                    assert font_fields(saved) == font_fields(rewritten)
                    (root / 'emboss-path').write_text(str(rewritten))
                    ctrl('o')
                    flush(2)
                    (root / 'emboss-path').write_text(str(root / 'emboss-reopened.3mf'))
                    # Save As forces a fresh write from the document opened from C++.
                    shift = x.XKeysymToKeycode(display, x.XStringToKeysym(b'Shift_L'))
                    test.XTestFakeKeyEvent(display, shift, 1, 0)
                    ctrl('s')
                    test.XTestFakeKeyEvent(display, shift, 0, 0)
                    flush(.1)
                    reopened = root / 'emboss-reopened.3mf'
                    until(reopened.exists)
                    assert font_fields(saved) == font_fields(reopened)
                    print('Rust and original C++ preserved all text attributes in both 3MF directions')

                missing = root / 'emboss-missing.3mf'
                with zipfile.ZipFile(missing, 'w', compression=zipfile.ZIP_DEFLATED) as archive:
                    for name, data in entries.items():
                        archive.writestr(name, data.replace(b'Noto Sans CJK KR', b'Unavailable Emboss Face')
                                         if name == 'Metadata/model_settings.config' else data)
                (root / 'emboss-path').write_text(str(missing))
                ctrl('o')
                flush(2)
                press('sample', crop='250x130+0+115')  # Select the text part in the object tree.
                open_text()
                capture('emboss-font-missing')
                picture = subprocess.check_output(['convert', str(output / 'emboss-font-missing.png'),
                                                   '-crop', '376x45+451+330', '-resize', '300%',
                                                   '-colorspace', 'gray', '-threshold', '85%', 'png:-'])
                warning = subprocess.check_output(['tesseract', 'stdin', 'stdout', '--psm', '6'], input=picture,
                                                  stderr=subprocess.DEVNULL).decode()
                warning = ' '.join(warning.split()).replace('”', '"').replace('“', '"').replace('’', "'")
                assert warning == ('Can\'t load exactly same font ("Unavailable Emboss Face"). '
                                   'Application selected a similar one ("Sans"). '
                                   'You have to specify font for enable edit text.'), warning
                print('Emboss font previews, bold/italic, style save/rename/reload/delete, TTC face and missing-font warning checked')
                return
            if archive_import:
                capture('archive-preview')
                checkboxes = '14x34+460+393'
                unchecked = pixels(checkboxes)
                click(471, 442)  # All
                assert pixels(checkboxes) != unchecked
                capture('archive-all-selected')
                click(509, 442)  # None
                assert pixels(checkboxes) == unchecked
                click(466, 420)  # sub/bravo.obj
                capture('archive-member-selected')
                click(477, 463)  # Open
                flush(2)
                ctrl('s')
                saved = root / 'details.3mf'
                until(saved.exists)
                with zipfile.ZipFile(saved) as archive:
                    settings = archive.read('Metadata/model_settings.config').decode()
                assert 'bravo' in settings and 'alpha' not in settings, settings
                print('Archive preview imported just the selected OBJ member')
                return
            if download_flow:
                flush(1)
                capture('download-confirm')
                click(55, 149)  # Download
                until(download_started.is_set)
                flush(1)
                capture('download-progress')
                folder = root / 'OrcaSlicer/downloads'
                file = folder / 'fixture.obj'
                if download_flow == 'cancel':
                    until(lambda: folder.exists() and any(folder.iterdir()))
                    click(48, 292)  # Cancel
                    finish_download.set()
                    until(lambda: not any(folder.iterdir()))
                    assert not file.exists()
                    print('Cancel removed the partial model download')
                    return
                finish_download.set()
                until(file.exists)
                assert file.read_bytes() == cube.read_bytes()
                flush(2)
                ctrl('s')
                saved = root / 'details.3mf'
                until(saved.exists)
                with zipfile.ZipFile(saved) as archive:
                    settings = archive.read('Metadata/model_settings.config').decode()
                assert 'fixture' in settings, settings
                print('orcaslicer:// downloaded an OBJ over loopback and opened the model')
                return
            if object_details:
                click(85, 146, 3)
                flush(.8)
                capture('height-range-menu')
                click(159, 268)  # Height Range Modifier
                flush(.6)
                click_label('height-range-add', 'OK', '300x220+475+330')
                flush(1)
                capture('height-range-fields')
                click(111, 168)
                ctrl('a')
                key('q')
                key('Return')
                flush(.6)
                capture('height-range-invalid')
                click(111, 168)
                ctrl('a')
                for symbol in ('1', 'comma', '5', 'Return'):
                    key(symbol)
                flush(.5)
                ctrl('s')
                saved = root / 'details.3mf'
                until(saved.exists)
                with zipfile.ZipFile(saved) as archive:
                    ranges = archive.read('Metadata/layer_config_ranges.xml').decode()
                assert 'min_z="1.5"' in ranges, ranges
                click(123, 312)  # Object/Part Settings
                flush(.8)
                capture('object-details-table')
                click(139, 132)  # Strength
                flush(.8)
                capture('object-details-strength')
                text = subprocess.check_output(['tesseract', str(output / 'object-details-strength.png'),
                                                'stdout', '--psm', '11'], text=True)
                assert 'Top solid layers' in text, text
                click(372, 132)
                for symbol in ('w', 'a', 'l', 'l', 'space', 'l', 'o', 'o', 'p', 's'):
                    key(symbol)
                flush(.5)
                for row, value in [(177, '4'), (201, '5')]:
                    click(389, row)
                    ctrl('a')
                    key(value)
                    key('Return')
                    flush(.5)
                capture('object-details-overrides')
                previous = saved.stat().st_mtime_ns
                ctrl('s')
                until(lambda: saved.stat().st_mtime_ns > previous)
                with zipfile.ZipFile(saved) as archive:
                    model = archive.read('Metadata/model_settings.config').decode()
                assert 'key="wall_loops" value="4"' in model and 'key="wall_loops" value="5"' in model, model
                print('The window saved the edited layer range and both object and part wall overrides')
                return
            if assist_flow:
                inactive_preview = pixels('6x6+324+31')
                report('IDLE', home_flag=1 << 8, nozzle_diameter='0.4', nozzle_type='hardened_steel',
                       flag3=1 << 16, ams={'ams_exist_bits': '0', 'tray_exist_bits': '0', 'ams': []})
                click(1109, 44)
                until(lambda: list(root.glob('orca-gui-*/plate_1.gcode')))
                until(lambda: pixels('6x6+324+31') != inactive_preview)
                flush(1)
                click(415, 45)
                flush(1)
                click(34, 428)
                flush(1)
                capture('external-assist')
                click(30, 318)
                flush(1)
                capture('external-assist-enabled')
                click(41, 348)
                with client.makefile('rb') as stream:
                    reply = json.loads(stream.readline())
                assert reply['params']['task_ext_change_assist'], reply
                assert json.loads(reply['params']['ams_mapping2']) == [{'ams_id': 255, 'slot_id': 0}] * 2, reply
                print('Two filaments share one external spool and the LAN job requests manual changes')
                return
            if rack_flow:
                inactive_preview = pixels('6x6+324+31')
                client.settimeout(30)
                report('IDLE', cfg='0', fun=f'{1 << 60:x}', aux='1000', stat='0',
                       flag3=1 << 16,
                       device={'type': 1, 'extruder': {'state': 2, 'info': [
                           {'id': i, 'hnow': i} for i in range(2)]},
                           'nozzle': {'state': 0, 'info': [
                               {'id': i, 'diameter': 0.4, 'type': 'hardened_steel', 'stat': 0}
                               for i in (0, 1, 16)]}})
                click(1109, 44)
                flush(1)
                click(445, 358)  # Custom grouping
                drag((436, 436), (700, 436))
                capture('rack-grouping')
                click(388, 495)
                until(lambda: list(root.glob('orca-gui-*/plate_1.gcode')))
                until(lambda: pixels('6x6+324+31') != inactive_preview)
                flush(1)
                click(415, 45)  # Device
                flush(1)
                click(34, 428)  # Print
                flush(1)
                capture('rack-waiting')
                with client.makefile('rb') as stream:
                    query = json.loads(stream.readline())['print']
                    assert query['command'] == 'get_auto_nozzle_mapping', query
                    assert query['fila_info'][0]['direction'] == 2, query
                    assert query['ams_mapping'][1] == 1, query
                    assert {entry['pos'] for entry in query['nozzle_info']} == {0, 1, 16}, query
                    client.sendall((json.dumps({'print': {
                        'command': query['command'], 'sequence_id': query['sequence_id'],
                        'result': 'success', 'mapping': [16]}}) + '\n').encode())
                    flush(1)
                    capture('rack-mapped')
                    click(364, 155)
                    capture('rack-picker')
                    click(334, 179)  # Override R1 with the mounted right nozzle.
                    flush(1)
                    capture('rack-manual')
                    click(41, 279)
                    reply = json.loads(stream.readline())
                assert reply['params']['nozzle_mapping'] == '[0]', reply
                assert reply['params']['ams_mapping'] == '[1]', reply
                print('H2C rack calculated R1, selected the mounted right nozzle, and sent the revised mapping')
                return
            if print_all:
                click(65, 79)  # Add plate
                ctrl('i')
                flush(1)
                click(1000, 45)  # Slice all
                until(lambda: len(list(root.glob('orca-gui-*/plate_*.gcode'))) == 2)
                flush(3)
                expected = {p.stem.removeprefix('plate_'): p.stat().st_size
                            for p in root.glob('orca-gui-*/plate_*.gcode')}
                report('IDLE', home_flag=3 << 8, nozzle_diameter='0.4', nozzle_type='hardened_steel')
                click(800, 336)  # Close Statistics of All Plates
                flush(1)
                click(16, 11)
                flush(1)
                click_label('print-all-menu', 'Print all', '215x570+0+19')
                flush(1)
                capture('print-all-read-only')
                click(41, 293)  # Print is disabled for read-only storage.
                assert not select.select([client], [], [], 1)[0]
                report('IDLE', home_flag=1 << 8, nozzle_diameter='0.4', nozzle_type='hardened_steel')
                flush(1)
                click(227, 224)  # Auto Bed Leveling → Off
                capture('print-all-dialog')
                click(41, 276)
                with client.makefile('rb') as stream:
                    reply = json.loads(stream.readline())
                assert reply['plates'] == expected, reply
                assert reply['params']['plate_index'] == 2, reply
                assert reply['params']['dev_id'] == '093-loopback', reply
                assert reply['params']['auto_bed_leveling'] == 0, reply
                assert reply['params']['ams_mapping'] == '[1]', reply
                print('Two sliced plates sent in one LAN job starting on plate 2')
                return
            if reload_flow:
                click(922, 333)  # Tool position
                click(600, 791)  # Scrub the move slider
                flush(1)
                capture('belt-designed')
                key('b')
                flush(1)
                capture('belt-raw')
                key('b')
                opened.unlink()
                key('F5')
                flush(1)
                capture('gcode-reload-missing')
                opened.write_text(Path('crates/gcode-viewer/tests/small.gcode').read_text())
                key('F5')
                flush(1)
                capture('gcode-reloaded')
                opened.write_text(fixture)
                click(1218, 44)  # Reload from disk
                flush(1)
                capture('gcode-reload-button')
                for before, after in (('belt-designed', 'belt-raw'), ('gcode-reload-missing', 'gcode-reloaded'),
                                      ('gcode-reloaded', 'gcode-reload-button')):
                    frames = [subprocess.check_output(['convert', str(output / (name + '.png')),
                              '-crop', '720x580+100+160', 'rgb:-']) for name in (before, after)]
                    if frames[0] == frames[1]:
                        raise RuntimeError(f'Preview did not change between {before} and {after}')
                for name, expected in (('gcode-reloaded', 'Unretract'), ('gcode-reload-button', 'Show as designed')):
                    crop = subprocess.check_output(['convert', str(output / (name + '.png')),
                                                   '-crop', '320x300+900+75', '-resize', '200%', 'png:-'])
                    labels = subprocess.check_output(['tesseract', 'stdin', 'stdout', '--psm', '6'], input=crop).decode()
                    if expected not in labels:
                        raise RuntimeError(f'{name} is missing {expected!r}: {labels}')
                print('Belt preview changes frames. F5 and Reload from disk open the replacement G-code.')
                return
            if migrate:
                def seen(name):
                    capture(name)
                    flush(.3)

                seen('ask')
                click(378, 503)
                until(lambda: old.read_bytes() != original)
                flush(.7)
                seen('migrated')
                backup, = data.glob('filament_preset_migration_*_backup.zip')
                with zipfile.ZipFile(backup) as archive:
                    if archive.read('user/default/filament/Old ABS.json') != original:
                        raise RuntimeError('The backup differs from the preset')
                printers = json.loads(old.read_text())['compatible_printers']
                if printers[-1] != 'Bambu Lab P1P 0.6 nozzle':
                    raise RuntimeError(printers)
                click(373, 454)
                flush(.7)
                click(286, 11)
                flush(.5)
                seen('help')
                click(336, 162)
                flush(.7)
                seen('network')
                print('Migrated Old ABS to', printers)
                return
            if grouping:
                import xml.etree.ElementTree as xml

                capture('grouping-prepare')
                click(1109, 44)  # Slice plate
                capture('grouping-before-slice')
                key('Escape')
                assert not list(root.glob('orca-gui-*/project.3mf'))
                click(1109, 44)
                click(445, 358)  # Custom
                capture('grouping-manual')
                drag((436, 436), (700, 436))  # PLA, left to right
                capture('grouping-dragged')
                click(388, 495)  # OK
                until(lambda: list(root.glob('orca-gui-*/result.json')))
                capture('grouping-sliced')
                job, = root.glob('orca-gui-*/plate_1.gcode')
                with zipfile.ZipFile(job.with_name('sliced.gcode.3mf')) as sliced:
                    filament = xml.fromstring(sliced.read('Metadata/slice_info.config')).find('plate/filament')
                    assert filament is not None and filament.attrib['id'] == '1'
                    groups = json.loads(sliced.read('Metadata/filament_sequence.json'))
                    assert groups['plate_1']['optimal_assignment'] == [1], groups
                control = x.XKeysymToKeycode(display, x.XStringToKeysym(b'Control_L'))
                test.XTestFakeKeyEvent(display, control, 1, 0)
                key('s')
                test.XTestFakeKeyEvent(display, control, 0, 0)
                until(lambda: list(root.glob('*.3mf')))
                saved, = root.glob('*.3mf')
                with zipfile.ZipFile(saved) as archive:
                    model = xml.fromstring(archive.read('Metadata/model_settings.config'))
                    plate = model.find('plate')
                    settings = {entry.attrib['key']: entry.attrib['value'] for entry in plate.findall('metadata')}
                    assert settings['filament_map_mode'] == 'Manual', settings
                    assert settings['filament_maps'] == '2', settings
                    assert settings['filament_volume_maps'] == '0', settings
                print('H2D grouping: Cancel prevented slicing, dragged PLA to Right Nozzle, sliced and saved Manual/2/0')
                return
            if moonraker:
                def text(name):
                    capture(name)
                    return subprocess.check_output(['tesseract', str(output / (name + '.png')), 'stdout'],
                                                   text=True, stderr=subprocess.DEVNULL)

                # Slice a real job through the desktop, then start it from the Device page.
                capture('moonraker-prepare')
                click(1000, 45)
                until(lambda: list(root.glob('orca-gui-*/result.json')))
                capture('moonraker-sliced')
                click(415, 45)
                until(lambda: all(word in text('moonraker-idle') for word in ['Loopback', 'PLA', '218.5', '12 min']))
                click(25, 188)
                until(lambda: len(moonraker.calls) >= 1)
                path, args = moonraker.calls[0]
                assert path == '/printer/print/start' and args == {'filename': '20mm_cube.obj.gcode'}, moonraker.calls
                assert b'name="print"\r\n\r\nfalse' in moonraker.upload
                job, = root.glob('orca-gui-*/plate_1.gcode')
                assert job.read_bytes() in moonraker.upload
                until(lambda: 'RUNNING' in text('moonraker-running'))
                click(71, 188)
                until(lambda: 'PAUSE' in text('moonraker-paused'))
                click(74, 188)
                until(lambda: 'RUNNING' in text('moonraker-resumed'))
                click(119, 188)
                capture('moonraker-confirm')
                click(41, 150)
                until(lambda: 'FAILED' in text('moonraker-cancelled'))
                assert moonraker.calls[1:] == [('/printer/gcode/script', {'script': cmd})
                                              for cmd in ['PAUSE', 'RESUME', 'CANCEL_PRINT']], moonraker.calls
                click(218, 85)
                until(lambda: moonraker.close_frame)
                assert not moonraker.errors, moonraker.errors
                capture('moonraker-disconnected')
                print('Moonraker Device: live status and PLA slot, G-code upload, start, pause, resume, stop, close frame')
                return
            if bundles:
                def menu(y):
                    click(20, 12)
                    click(70, y)
                    flush(.7)

                time.sleep(3)
                menu(456)
                capture('export')
                click(445, 302)  # Printer config bundle
                click(347, 521)  # My A1
                click(352, 551)
                shared = root / 'shared/My A1.orca_printer'
                until(shared.is_file)
                flush(.5)
                capture('exported')
                with zipfile.ZipFile(shared) as archive:
                    names = sorted(archive.namelist())
                assert names == ['bundle_structure.json', 'filament/My PLA @My A1.json', 'printer/My A1.json',
                                 'process/My draft.json'], names
                key('Escape')
                flush(.5)
                # Only the answer Yes replaces a preset that exists.
                pla = user / 'filament/My PLA @My A1.json'
                changed = json.loads(pla.read_text())
                changed['nozzle_temperature'] = ['222']
                (root / 'shared' / pla.name).write_text(json.dumps(changed))
                (root / 'chosen').write_text(f'{root}/shared/{pla.name}\n')
                for answer, button, wanted in (('no', 448, '211'), ('yes', 414, '222')):
                    menu(435)
                    capture('ask')
                    click(button, 436)
                    flush(.7)
                    capture(answer)
                    assert json.loads(pla.read_text())['nozzle_temperature'][0] == wanted, answer
                    key('Escape')
                    flush(.5)
                (root / 'chosen').write_text(f'{shared}\n')
                menu(435)
                capture('imported')
                key('Escape')
                flush(.5)
                folder, = (user / '_local').iterdir()
                files = sorted(str(f.relative_to(folder)) for f in folder.rglob('*.json'))
                assert files == ['bundle_metadata.json', 'filament/My PLA @My A1.json', 'machine/My A1.json',
                                 'process/My draft.json'], files
                menu(477)
                capture('bundles')
                click(420, 387, 3)
                click(470, 425)
                flush(.5)
                capture('delete')
                assert folder.is_dir()
                click(334, 436)
                until(lambda: not folder.exists())
                flush(.5)
                capture('deleted')
                assert pla.is_file()
                print('Exported a printer bundle, answered the overwrite question, imported and deleted the bundle')
                return
            if purge:
                time.sleep(3)
                click(*find('Purge mode'))
                capture('purge')
                click(*find('Fast'))
                click(*find_button('Confirm'))
                flush(.6)
                click(*find('Purge mode'))
                capture('fast')
                # The selected card has a tinted background.
                assert max(pixels('4x4+850+470')) < 240 < min(pixels('4x4+600+470'))
                key('Escape')
                flush(.4)
                click(36, 221)  # Filament
                click(159, 314)  # Expert
                click(50, 379)  # Multimaterial
                click(150, 700, 5, 15)
                click(198, 707)
                flush(.5)
                capture('warning')
                key('Escape')
                flush(.6)
                drag((595, 485), (595, 300))
                flush(.5)
                capture('ramming')
                curve = '430x300+348+222'
                shown = subprocess.check_output(['import', '-window', 'root', '-crop', curve, 'rgb:-'])
                click(308, 617)
                flush(.6)
                click(198, 707)
                key('Escape')
                flush(.6)
                capture('reopened')
                assert subprocess.check_output(['import', '-window', 'root', '-crop', curve, 'rgb:-']) == shown
                print('Fast purging is kept, and the ramming editor shows the dragged curve again')
                return
            until(wizard_visible)
            capture('setup')

            def region(rect):
                return subprocess.check_output(['import', '-window', 'root', '-crop', rect, 'rgb:-'])

            title = region('125x15+367+211')
            imex = os.environ.get('ORCA_GUI_IMEX')
            advance = 995, 664  # Get Started, Next, Finish
            first_card = '180x140+240+225'
            click(*advance)
            flush(1)
            click(640, 330)  # Region
            click(*advance)
            # All vendors are read before the printers appear.
            # The selected view button is green only on that page.
            until(lambda: max(pixels('6x2+708+166')) < 160)
            flush(2)
            click(500, 179)
            shown = region(first_card)
            for c in ['v', 'i', 'v', 'e', 'd'] if imex else ['l', 'a', 'b', 'space', 'a', '1']:
                key(c)
            until(lambda: region(first_card) != shown)
            flush(1)
            click(*((950, 290) if imex else (330, 290)))
            flush(.5)
            capture('guide')
            # Desktop can save its version before the wizard has installed a printer.
            config = root / 'OrcaSlicer/OrcaSlicer.conf'

            def installed():
                return config.is_file() and json.loads(config.read_text()).get('models')

            for _ in range(6):
                click(*advance)
                flush(2)
                if installed():
                    break
            if os.environ.get('ORCA_GUI_TOWER') or os.environ.get('ORCA_GUI_PARTS'):
                flush(1)
                click(*find('Discard'))
            until(lambda: installed() and not wizard_visible())
            machine = json.loads(config.read_text())['models'][0]
            if imex:
                time.sleep(3)
                capture('printer')
                side(32, 290)  # Printer
                side(159, 446)  # Expert
                flush(.5)
                side(145, 552)  # Multimaterial
                flush(1)
                capture('settings')
                click(747, 90)  # Plate settings
                flush(.7)
                click(789, 118)
                flush(.7)
                capture('plate_settings')
                for i, name in enumerate(['copy', 'mirror']):
                    if i:
                        click(747, 90)
                        flush(.5)
                        click(789, 118)
                        flush(.7)
                    click(708, 445)  # IDEX/IQEX mode
                    flush(.5)
                    capture('modes')
                    click(640, 490 + 22 * i)
                    flush(.5)
                    click(464, 514)
                    flush(1)
                    capture(name)
                print(machine)
                return
            if ((machine['vendor'], machine['model']) != ('BBL', 'Bambu Lab A1')
                    or '0.4' not in machine['nozzle_diameter'].split(';')):
                raise RuntimeError('Wizard did not install the requested A1 preset')
            # Reloading the installed vendor can take several frames after the config write.
            until(lambda: region('125x15+367+211') != title)
            time.sleep(3)
            capture('prepare')
            if mixed_drop:
                import xml.etree.ElementTree as ET
                ctrl('s')
                until(lambda: list(root.glob('*.3mf')))
                saved, = root.glob('*.3mf')
                before = saved.read_bytes()
                first, last = root / 'a.3mf', root / 'z.3mf'
                first.write_bytes(before)
                last.write_bytes(before)
                ctrl('o')
                flush(2)
                capture('mixed_projects')
                ctrl('s')
                until(lambda: first.read_bytes() != before)
                with zipfile.ZipFile(first) as archive:
                    model = ET.fromstring(archive.read('3D/3dmodel.model'))
                    items = model.findall('{*}build/{*}item')
                if len(items) != 3 or last.read_bytes() != before or saved.read_bytes() != before:
                    raise RuntimeError(('Mixed import saved wrong objects or project', len(items)))
                print('Saved three instances to a.3mf, preserving z.3mf and the original project')
                return
            if os.environ.get('ORCA_GUI_UNDO_SAVE'):
                ctrl('s')
                until(lambda: list(root.glob('*.3mf')))
                saved, = root.glob('*.3mf')
                before = saved.read_bytes()
                with zipfile.ZipFile(saved) as project:
                    project.getinfo('3D/3dmodel.model')
                click(105, 145)
                key('KP_Add')
                flush(.7)
                ctrl('n')
                flush(.7)
                capture('unsaved_edit')
                crop = subprocess.check_output(['convert', str(output / 'unsaved_edit.png'), '-crop',
                                                '530x120+375+344', '-resize', '200%', 'png:-'])
                prompt = subprocess.check_output(['tesseract', 'stdin', 'stdout', '--psm', '6'], input=crop)
                if b'unsaved changes' not in prompt:
                    raise RuntimeError(('Missing prompt after adding an instance', prompt))
                click(540, 430)  # Cancel New Project
                ctrl('z')
                flush(.7)
                capture('undo_to_save')
                ctrl('q')
                try:
                    result = app.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    capture('unexpected_prompt')
                    raise
                if result != 0 or saved.read_bytes() != before:
                    raise RuntimeError(('Quit after Undo changed the saved project or failed', result))
                print('New Project prompted after edit, Undo restored clean exit and preserved saved bytes')
                return
            if os.environ.get('ORCA_GUI_DIAL') or os.environ.get('ORCA_GUI_FIT'):
                def chord(modifier, name):
                    held = x.XKeysymToKeycode(display, x.XStringToKeysym(modifier))
                    test.XTestFakeKeyEvent(display, held, 1, 0)
                    key(name)
                    test.XTestFakeKeyEvent(display, held, 0, 0)
                    flush(.3)

                def write(text):
                    for c in text:
                        key('space' if c == ' ' else c)
                    flush(.3)

                def stored(name):
                    return json.loads(json.loads(config.read_text()).get('speed_dial', {}).get(name, 'null'))

                def run(name):
                    key('space')
                    flush(.7)
                    write(name)
                    key('Return')
                    flush(1)

                if os.environ.get('ORCA_GUI_FIT'):
                    select_all()
                    run('scale to fit')
                    capture('fit')
                    subprocess.run(['convert', str(output / 'fit.png'), '-crop', '1x1+460+470', str(root / 'fit.txt')], check=True)
                    red, green, blue = map(int, re.search(r'\((\d+),(\d+),(\d+)', (root / 'fit.txt').read_text()).groups())
                    # The part has the color of its filament, unlike the bed and the background.
                    if not (red > 120 and red > green + 20 > blue + 20):
                        raise RuntimeError(('The cube does not reach the corner of the bed', red, green, blue))
                    chord(b'Control_L', 'z')
                    flush(1)
                    capture('fit_undone')
                    legend = region('300x300+960+80')
                    run('slice and preview')
                    until(lambda: region('300x300+960+80') != legend)
                    flush(3)
                    capture('fit_sliced')
                    run('toolpaths as')
                    until(lambda: list(root.glob('*.mtl')))
                    flush(1)
                    toolpaths, = root.glob('*.obj')
                    points = [[float(v) for v in line.split()[1:]] for line in toolpaths.read_text().splitlines()
                              if line.startswith('v ')]
                    points = [p for p in points if p[2] > 1]  # Above the lines of the start G-code.
                    low, high = [[round(f(axis), 2) for axis in zip(*points)] for f in (min, max)]
                    print('Cube fitted to the bed; toolpaths of the cube', low, high, len(points), 'toolpath vertices')
                    if any(abs(size - 20) > .2 for size in (high[0] - low[0], high[1] - low[1], high[2])):
                        raise RuntimeError('The toolpaths are not those of the cube')
                    return
                before = region('1280x770+0+50')
                key('space')
                until(lambda: region('1280x770+0+50') != before)
                flush(.5)
                capture('dial')
                write('sparse infill dens')
                capture('dial_search')
                key('Return')
                flush(1)
                capture('dial_setting')
                setting = 'orca_setting:sparse_infill_density:1'
                until(lambda: setting in (stored('stats') or {}))
                key('space')
                flush(.5)
                write('auto orient')
                chord(b'Control_L', 'b')
                until(lambda: len(stored('favourite_actions') or []) == 1)
                capture('dial_favourite')
                key('Escape')
                key('Escape')
                flush(.5)
                key('space')
                flush(.5)
                write('go to tab')
                key('Return')
                flush(.7)
                write('calib')
                capture('dial_tab')
                key('Return')
                flush(1)
                capture('dial_calibration')
                key('space')
                flush(.5)
                chord(b'Alt_L', '1')
                flush(1)
                capture('dial_oriented')
                until(lambda: len(stored('stats')) == 3)
                stats, pinned = stored('stats'), stored('favourite_actions')
                if pinned[0] not in stats or any(s['count'] != 1 for s in stats.values()):
                    raise RuntimeError(('Wrong Speed Dial history', stats, pinned))
                print('Speed Dial ran', sorted(stats), 'with favourite', pinned)
                return
            if filament_flow:
                def save_settings():
                    flush(.6)  # Let the modal close before sending the shortcut.
                    control = x.XKeysymToKeycode(display, x.XStringToKeysym(b'Control_L'))
                    before = {p: p.stat().st_mtime_ns for p in root.glob('*.3mf')}
                    test.XTestFakeKeyEvent(display, control, 1, 0)
                    key('s')
                    test.XTestFakeKeyEvent(display, control, 0, 0)
                    def changed():
                        return [p for p in root.glob('*.3mf') if p.stat().st_mtime_ns != before.get(p)]
                    until(changed)
                    with zipfile.ZipFile(changed()[0]) as archive:
                        return json.loads(archive.read('Metadata/project_settings.config'))

            if os.environ.get('ORCA_GUI_BED'):
                # A round plate from the bed shape dialog, seen in the saved project.
                key('space')
                flush(.7)
                for c in 'printable area':
                    key('space' if c == ' ' else c)
                flush(.5)
                key('Return')
                flush(.7)
                capture('bed_mode')
                click(450, 439)  # Switch the settings mode
                flush(2.5)
                side(198, 522)  # Printable area: Set …
                capture('bed_shape')
                click(435, 274)
                click(380, 318)  # Circular
                capture('bed_circle')
                click(349, 589)  # OK
                flush(1)
                capture('bed_round')
                area = save_settings()['printable_area']
                points = [tuple(map(float, p.split('x'))) for p in area]
                if len(points) != 72 or any(abs(math.hypot(*p) - 100) > 1e-3 for p in points):
                    raise RuntimeError(('Wrong round plate', area))
                print('Round plate of 200 mm saved with 72 points')
                return
            if os.environ.get('ORCA_GUI_MIXED'):
                _, header = find('Filament')
                click(386, header)  # Add a physical filament
                click(*find('Add Mixed Filament'))
                capture('mixed_open')
                cancel, y = find_button('Cancel')
                click(cancel + 110, y)  # OK
                created = save_settings()
                if (created['filament_is_mixed'][-1] != '1'
                        or created['filament_mixed_components'][-1] != '1,2'
                        or created['filament_mixed_sublayer_ratios'][-1] != '0.5000,0.5000'):
                    raise RuntimeError(('Wrong mixed filament defaults', created['filament_mixed_components']))
                _, title = find('Mixed Filament')
                click(23, title + 34)  # Virtual filament swatch
                click(*find('Gradient Effect'))
                click(247, 409)  # Add a custom anchor on the selected curve
                click(176, 524)  # Per-part gradient
                capture('mixed_gradient')
                cancel, y = find_button('Cancel')
                click(cancel + 110, y)  # OK
                edited = save_settings()
                if (edited['filament_mixed_gradient_range'][-1] != '0.9000,0.1000'
                        or edited['filament_mixed_gradient_per_part'][-1] != '1'
                        or edited['filament_mixed_gradient_curve'][-1].count('|') != 2):
                    raise RuntimeError(('Wrong gradient settings', edited['filament_mixed_gradient_curve']))
                _, title = find('Mixed Filament')
                click(425, title)  # Remove all mixed filaments
                capture('mixed_delete')
                no, y = find_button('No')
                click(no - 110, y)  # Yes
                removed = save_settings()
                if removed['filament_is_mixed'] != ['0', '0'] or len(removed['filament_colour']) != 2:
                    raise RuntimeError(('Mixed slot survived deletion', removed['filament_is_mixed']))
                print('Mixed filament defaults, custom gradient and deletion saved')
                return
            if os.environ.get('ORCA_GUI_DECOMPOSE'):
                _, header = find('Filament')
                click(386, header)
                click(386, header)
                click(215, header + 46)
                click(*find('Decompose Color'))
                capture('decompose')
                cancel, y = find_button('Cancel')
                click(cancel - 44, y)  # OK
                saved = save_settings()
                actual = (saved['filament_mixed_components'][-1], saved['filament_mixed_sublayer_ratios'][-1],
                          saved['filament_colour'][-1])
                # ColorDecomposeRecipe.cpp for target #F2754E and two #26A69A PLA Basic slots.
                if actual != ('2,3', '0.2500,0.7500', '#26A699'):
                    raise RuntimeError(('Wrong color decomposition', actual))
                print('Material List recipe saved', actual)
                return
            if os.environ.get('ORCA_GUI_GCODE_EDITOR'):
                side(160, 404)  # Expert
                side(28, 289)  # Printer settings
                side(176, 447)  # Machine G-code
                side(193, 577)  # Start G-code
                capture('gcode_editor')
                click(658, 218)  # Cursor before the first character
                click(431, 218)  # Placeholder search
                for char in 'current':
                    key(char)
                capture('gcode_placeholders')
                click(450, 261, count=2)  # Insert current_extruder
                capture('gcode_inserted')
                click(359, 644)
                saved = save_settings()
                if not saved['machine_start_gcode'].startswith('current_extruder;===== machine: A1'):
                    raise RuntimeError(('Placeholder missing at the cursor', saved['machine_start_gcode'][:90]))
                print('Searched and inserted current_extruder at the start of the saved G-code')
                return
            if controls:
                def camera_source():
                    from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
                    from io import BytesIO
                    from PIL import Image
                    pictures = []
                    for color in ('red', 'lime'):
                        out = BytesIO()
                        Image.new('RGB', (320, 180), color).save(out, 'JPEG')
                        pictures.append(out.getvalue())

                    class Stream(BaseHTTPRequestHandler):
                        def do_GET(self):
                            self.send_response(200)
                            self.send_header('Content-Type', 'multipart/x-mixed-replace; boundary=x')
                            self.end_headers()
                            for picture in pictures:
                                self.wfile.write(b'--x\r\nContent-Type: image/jpeg\r\n\r\n' + picture + b'\r\n')
                            time.sleep(20)

                        def log_message(self, *_):
                            pass

                    server = ThreadingHTTPServer(('127.0.0.1', 0), Stream)
                    server.daemon_threads = True
                    threading.Thread(target=server.serve_forever, daemon=True).start()
                    capture('camera_before')
                    click(94, 125)
                    click(190, 189)
                    shift = x.XKeysymToKeycode(display, x.XStringToKeysym(b'Shift_L'))
                    for char in f'127.0.0.1:{server.server_port}':
                        test.XTestFakeKeyEvent(display, shift, char == ':', 0)
                        key({'.': 'period', ':': 'colon'}.get(char, char))
                    test.XTestFakeKeyEvent(display, shift, 0, 0)
                    capture('camera_menu')
                    click(328, 189)
                    flush(1.5)
                    capture('camera_custom')

                    def pixel(name):
                        with Image.open(output / (name + '.png')) as image:
                            return image.convert('RGB').getpixel((322, 260))

                    red, green, blue = pixel('camera_custom')
                    if red > 10 or green < 245 or blue > 10:
                        raise RuntimeError(('The last picture of the stream is not shown', red, green, blue))
                    key('Escape')
                    click(94, 125)  # Back to the printer's own picture
                    flush(1)
                    capture('camera_own')
                    if pixel('camera_own')[0] < 200:
                        raise RuntimeError('The printer picture did not return')
                    server.shutdown()

                report('IDLE', support_update_remain=True, support_filament_backup=True, home_flag=1 << 29)
                click(415, 45)
                stream = client.makefile('rb')
                click(211, 526)
                payload = json.loads(stream.readline())['print']
                if payload != {'command': 'gcode_line', 'param': 'M106 P1 S153 \n', 'sequence_id': '20000'}:
                    raise RuntimeError('Legacy fan step differs')
                click(50, 608)
                click(30, 132)
                settings = json.loads(stream.readline())['print']
                if settings != {'command': 'ams_user_setting', 'sequence_id': '20001', 'ams_id': -1,
                                'startup_read_option': True, 'tray_read_option': False,
                                'calibrate_remain_flag': False}:
                    raise RuntimeError('AMS startup setting differs')
                # N2S overrides support_update_remain on full reports. Backup is
                # immediately below startup, followed by Air Printing Detection.
                capture('controls_before_backup')
                click(30, 153)
                backup = json.loads(stream.readline())['print']
                if backup != {'command': 'print_option', 'sequence_id': '20002', 'auto_switch_filament': True}:
                    raise RuntimeError(('AMS backup setting differs', backup))
                capture('controls_ams')
                click(73, 629)
                # Calibration and the printer picker stack below the shorter AMS dialog.
                click(176, 256)
                click(98, 298)
                click(133, 323)
                capture('controls_calibration')
                click(52, 360)
                start = json.loads(stream.readline())['print']
                if start != {'command': 'extrusion_cali', 'sequence_id': '20003', 'tray_id': 1,
                             'nozzle_temp': 270, 'bed_temp': 100, 'max_volumetric_speed': 15.0}:
                    raise RuntimeError('Legacy extrusion calibration did not start for the selected tray')
                capture('controls_calibrating')
                click(46, 278)
                if json.loads(stream.readline())['print'] != {'command': 'stop', 'sequence_id': '20004', 'param': ''}:
                    raise RuntimeError('Legacy extrusion calibration did not stop')
                click(661, 85)
                capture('controls_picker')
                click(60, 397)
                click(211, 526)
                with second.makefile('rb') as second_stream:
                    if json.loads(second_stream.readline())['print'] != {
                            'command': 'set_fan', 'sequence_id': '20000', 'fan_index': 1, 'speed': 60}:
                        raise RuntimeError('Modern fan command did not reach the selected LAN printer')
                capture('controls_selected')
                camera_source()
                stream.close()
                print('LAN fan steps, AMS startup and backup, extrusion start and stop, and printer selection verified')
                return
            if help_flow:
                assert not requests, "Update check ran without a click"
                click(285, 10)
                capture("help_menu")
                click(343, 141)
                capture("troubleshoot")
                click(824, 425)  # Export profile overview
                profile = root / "ProfilesOverview.json"
                until(profile.is_file)
                overview = json.loads(profile.read_bytes())
                assert overview["printers_enabled"] == ["Bambu Lab A1"]
                assert overview["Overview"]["printers__act"] == 1
                capture("profile_export")
                key("Escape")
                click(746, 351)  # Pack current session
                capture("logs_only")
                click(466, 433)  # Acknowledge that no project is open
                until(lambda: list(root.glob("OrcaSlicer_PackedDebugInfo_*.zip")))
                archive, = root.glob("OrcaSlicer_PackedDebugInfo_*.zip")
                with zipfile.ZipFile(archive) as packed:
                    log, = packed.namelist()
                    assert log.startswith("debug_") and log.endswith(".log.0")
                    assert packed.read(log) == (root / "OrcaSlicer/log" / log).read_bytes()
                key("Escape")
                click(1010, 195)  # Close Troubleshoot Center
                assert not requests, "Local Help actions contacted the release endpoint"
                click(285, 10)
                click(351, 204)  # Check for Updates
                until(lambda: len(requests) == 1)
                flush(1)
                capture("release")
                key("Escape")
                click(285, 10)
                click(351, 204)
                until(lambda: len(requests) == 2)
                flush(1)
                capture("current_release")
                assert all(path.startswith("/latest?") and "iid=" not in path for path in requests)
                print("Help: profile JSON, exact session log bytes, release offer and current-version response")
                return

            if os.environ.get('ORCA_GUI_ROWS'):
                click(112, 145, 3)
                capture('row_menu')
                click(153, 330)
                flush(.6)
                capture('rename')
                control = x.XKeysymToKeycode(display, x.XStringToKeysym(b'Control_L'))
                test.XTestFakeKeyEvent(display, control, 1, 0)
                key('a')
                test.XTestFakeKeyEvent(display, control, 0, 0)
                for c in 'shell':
                    key(c)
                key('Return')
                flush(.6)
                capture('renamed')
                def shortcut(letter):
                    test.XTestFakeKeyEvent(display, control, 1, 0)
                    key(letter)
                    test.XTestFakeKeyEvent(display, control, 0, 0)
                    flush(.6)

                shortcut('k')
                key('Return')  # One copy
                flush(1.5)
                click(68, 166, 3)
                click(112, 351)
                shortcut('a')
                for c in 'insert':
                    key(c)
                key('Return')
                flush(.5)
                capture('clone')
                order = '94x40+45+135'
                before = region(order)
                test.XTestFakeMotionEvent(display, -1, 69, 166, 0)
                flush(.35)
                test.XTestFakeButtonEvent(display, 1, 1, 0)
                flush(.25)
                for y in [158, 152, 145]:
                    test.XTestFakeMotionEvent(display, -1, 69, y, 0)
                    flush(.25)
                test.XTestFakeButtonEvent(display, 1, 0, 0)
                flush(.7)
                test.XTestFakeMotionEvent(display, -1, 112, 351, 0)
                flush(.4)
                if region(order) == before:
                    raise RuntimeError('Dragging the clone left the rows unchanged')
                capture('reordered')
                shortcut('z')
                until(lambda: region(order) == before)
                capture('undo_reorder')
                shortcut('z')
                shortcut('z')
                key('KP_Add')
                flush(.6)
                click(102, 188)
                key('v')
                flush(.6)
                capture('printable')
                box = '11x11+119+183'
                off = region(box)
                click(124, 188)
                test.XTestFakeMotionEvent(display, -1, 102, 188, 0)
                until(lambda: region(box) != off)
                capture('rechecked')
                print('Rename, clone, drag, undo and instance printability verified')
                return
            if os.environ.get('ORCA_GUI_COLOR'):
                side(29, 349)
                flush(.6)
                capture('color_picker')
                click(618, 258)  # open Palettes
                def palette_ui():
                    return json.loads(config.read_text()).get('color_picker_ui')
                if palette_ui() != {'sidebar_open': '1', 'palette': 'basic'}:
                    raise RuntimeError(('Opening the palette was not persisted', palette_ui()))
                capture('palette_open')
                click(710, 264)
                flush(.6)
                capture('gradient')
                click(408, 559)
                until(lambda: json.loads(json.loads(config.read_text())['color_picker']['favorites']))
                favorites = json.loads(json.loads(config.read_text())['color_picker']['favorites'])
                favorite, = favorites
                if favorite['type'] != 'gradient' or len(favorite['colors']) != 2:
                    raise RuntimeError('Gradient was not saved as an ordered pair')
                capture('favorite')
                click(352, 580)
                colors = [c[:7] if c.endswith('FF') else c for c in favorite['colors']]
                def selected():
                    return json.loads(config.read_text())['orca_presets'][0]
                until(lambda: selected().get('filament_multi_colors') == ' '.join(colors))
                if selected()['filament_colors'] != colors[0] or selected()['filament_color_types'] != '0':
                    raise RuntimeError('Unexpected primary color or gradient type')
                capture('gradient_saved')
                side(29, 349)
                flush(.6)
                capture('gradient_reopened')
                click(654, 264)
                key('Escape')
                flush(.6)
                if selected()['filament_multi_colors'] != ' '.join(colors):
                    raise RuntimeError('Cancelling an edit changed the saved gradient')
                side(29, 349)
                flush(.6)
                click(654, 264)  # solid
                click(690, 343)
                select_all()
                for digit in '654321':
                    key(digit)
                click(852, 288)  # save current preview
                def history():
                    return json.loads(json.loads(config.read_text())['color_picker']['favorites'])
                saved = history()
                if saved != [{'type': 'solid', 'colors': ['#654321FF']}, favorite]:
                    raise RuntimeError(('Saving the current preview did not prepend a solid', saved))
                click(692, 288)  # restore opening gradient
                click(852, 288)
                promoted = [favorite, saved[0]]
                if history() != promoted:
                    raise RuntimeError(('Restored gradient was not promoted', history()))
                click(690, 343)
                select_all()
                for digit in '1234567':
                    key(digit)
                click(852, 288)
                if history() != promoted:
                    raise RuntimeError('Incomplete hex saved a stale colour')
                drag((779, 343), (708, 343))  # editing opacity must keep incomplete hex invalid
                click(852, 288)
                if history() != promoted:
                    raise RuntimeError('Changing opacity discarded invalid hex')
                click(352, 580)  # incomplete hex must block OK
                capture('invalid_hex')
                click(692, 288)
                click(654, 264)
                click(852, 288)
                if history() != saved:
                    raise RuntimeError(('Picker closed or failed to recover from incomplete hex', history()))
                key('Escape')
                flush(.6)
                if history() != saved or selected()['filament_multi_colors'] != ' '.join(colors):
                    raise RuntimeError('Cancel must retain favourites and leave the filament unchanged')
                side(29, 349)
                flush(.6)
                click(425, 263)
                capture('palette_menu')
                click(389, 323)  # RAL Classic
                capture('palette_ral')
                if palette_ui() != {'sidebar_open': '1', 'palette': 'ral'}:
                    raise RuntimeError(('RAL palette was not saved', palette_ui()))
                key('Escape')
                flush(.6)
                side(29, 349)
                flush(.6)
                click(379, 283)
                key('x')
                key('Escape')  # clear the search without cancelling the gradient edit
                flush(.6)
                capture('palette_escape')
                expected = saved
                for code, digits in [('1000', '716F52'), ('1001', '9B8E79')]:
                    click(379, 283)
                    select_all()
                    for word in ('beige', digits[:4].lower(), code):
                        for char in word:
                            key(char)
                        key('space')
                    capture('palette_filter_' + code)
                    click(353, 309)
                    click(852, 288)
                    capture('palette_choice_' + code)
                    ral = {'type': 'gradient', 'colors': ['#' + digits + 'FF', favorite['colors'][1]]}
                    expected = [ral, *expected]
                    if history() != expected:
                        raise RuntimeError(('Filtered RAL colour did not edit the first stop', code, history()))
                key('Escape')
                flush(.6)
                if selected()['filament_multi_colors'] != ' '.join(colors):
                    raise RuntimeError('Cancelling a palette choice changed the project')
                print('Favorite and saved gradient match', colors)
                return
            if os.environ.get('ORCA_GUI_OVERRIDES'):
                side(160, 401)  # Expert
                side(30, 309)  # Filament
                capture('filament')
                side(196, 443)
                capture('overrides')
                side(16, 522)
                side(213, 522)
                control = x.XKeysymToKeycode(display, x.XStringToKeysym(b'Control_L'))
                test.XTestFakeKeyEvent(display, control, 1, 0)
                key('a')
                test.XTestFakeKeyEvent(display, control, 0, 0)
                for name in ['1', 'period', '2', 'Return']:
                    key(name)
                flush(.6)
                capture('overridden')
                side(16, 522)
                flush(.6)
                capture('inherited')
                side(16, 522)
                flush(.6)
                capture('restored')
                side(28, 287)
                capture('printer')
                side(223, 469)
                flush(.6)
                capture('extruder')
                side(60, 422)
                for c in 'retract':
                    key(c)
                flush(.7)
                capture('retraction')
                click(1000, 45)
                until(lambda: list(root.glob('orca-gui-*/plate_1.gcode')))
                job, = root.glob('orca-gui-*/plate_1.gcode')
                with zipfile.ZipFile(job.with_name('project.3mf')) as model:
                    data = json.loads(model.read('Metadata/project_settings.config'))
                values = data.get('filament_retraction_length')
                print('Filament retraction length', values, 'printer', data.get('retraction_length'))
                if not values or float(values[0]) != 1.2 or values == data['retraction_length']:
                    raise RuntimeError('Wrong override in slice project')
                return
            if os.environ.get('ORCA_GUI_CHOOSER'):
                side(151, 287)
                flush(.7)
                capture('machines')
                key('Escape')
                side(151, 309)
                flush(.7)
                capture('materials')
                test.XTestFakeMotionEvent(display, -1, 228, 376, 0)
                flush(1.2)
                capture('generic')
                key('Escape')
                key('Escape')
                side(151, 331)
                flush(.7)
                capture('processes')
                side(138, 416)
                until(lambda: json.loads(config.read_text())['orca_presets'][0]['process'].startswith('0.12mm Fine'))
                capture('fine')
                chosen = json.loads(config.read_text())['orca_presets'][0]['process']
                if '@' not in chosen:
                    raise RuntimeError('Saved process alias instead of full name')
                print('Selected 0.12mm Fine, saved', chosen)
                return
            if os.environ.get('ORCA_GUI_MODES'):
                for x_pos, mode in [(161, 'expert'), (90, 'advanced'), (32, 'simple')]:
                    side(x_pos, 401)
                    until(lambda: json.loads(config.read_text())['app'].get('user_mode') == mode)
                    capture(mode)
                print('Expert, Advanced and Simple saved in the temporary profile')
                return
            if os.environ.get('ORCA_GUI_PARAMETERS'):
                side(34, 380)
                flush(.5)
                for c in 'layer':
                    key(c)
                flush(.5)
                capture('parameter_search')
                key('Escape')
                flush(.6)
                side(110, 380)
                flush(.7)
                capture('parameter_table')
                return
            if os.environ.get('ORCA_GUI_LAYERS'):
                click(748, 90)
                capture('placement')
                click(788, 185)
                flush(.8)
                capture('layers')
                click(693, 329)
                flush(.5)
                capture('layer_stroke')
                key('Escape')
                flush(.6)
                click(49, 125, 3)
                capture('plate_menu')
                click(87, 141)
                flush(.7)
                click(789, 118)
                flush(.7)
                capture('plate_settings')
                return
            if os.environ.get('ORCA_GUI_BENCHMARK'):
                click(286, 11)
                flush(.5)
                click(336, 183)
                flush(.7)
                capture('question')
                key('Tab')
                key('space')
                flush(.7)
                capture('unsaved')
                click(475, 430)
                # A software renderer needs minutes for the 1,800 frames.
                for i in range(int(os.environ['ORCA_GUI_BENCHMARK'])):
                    time.sleep(10)
                    capture(f'run{i:02}')
                return
            if os.environ.get('ORCA_GUI_ORDER'):
                click(61, 287)  # Add the second filament
                flush(1.5)
                click(747, 90)
                flush(.7)
                click(775, 116)  # Plate Settings, in the menu
                flush(1)
                click(738, 479)  # First layer filament sequence: Auto
                flush(.5)
                click(729, 525)  # Customize
                flush(.7)
                drag((512, 491), (465, 491))  # Filament 2 onto filament 1
                click(738, 518)  # Other layer filament sequence: Auto
                flush(.5)
                click(729, 564)  # Customize
                flush(.7)
                drag((512, 530), (465, 530))  # The same for the other layers
                flush(.5)
                capture('orders')
                click(463, 577)  # OK
                flush(.7)
                ctrl('s')
                saved = root / 'two.3mf'

                def plate_settings():
                    with zipfile.ZipFile(saved) as archive:
                        return archive.read('Metadata/model_settings.config').decode()

                until(lambda: 'first_layer_print_sequence' in plate_settings())
                time.sleep(1)
                capture('saved')
                kept = dict(re.findall(r'key="((?:first|other)_layer[^"]*)" value="([^"]*)"', plate_settings()))
                assert kept == {'first_layer_print_sequence': '2 1', 'other_layers_print_sequence': '2 2147483646 2 1',
                                'other_layers_print_sequence_nums': '1'}, kept
                (output / 'order.3mf').write_bytes(saved.read_bytes())
                print('Saved the filament orders', kept)
                return
                click(*find_button('OK'))
                flush(.7)
                ctrl('s')
                saved = root / 'two.3mf'

                def plate_settings():
                    with zipfile.ZipFile(saved) as archive:
                        return archive.read('Metadata/model_settings.config').decode()

                until(lambda: 'first_layer_print_sequence' in plate_settings())
                kept = re.findall(r'key="((?:first|other)_layer[^"]*)" value="([^"]*)"', plate_settings())
                print('Saved', kept)
                assert dict(kept)['first_layer_print_sequence'] == '2 1', kept
                (output / 'order.3mf').write_bytes(saved.read_bytes())
                return
            if os.environ.get('ORCA_GUI_TOWER'):
                click(63, 299)  # The second filament
                flush(1.5)
                capture('tower')
                corner, middle = '60x60+490+420', '60x60+798+440'
                tower, cube_pixels = region(corner), region(middle)
                drag((522, 468), (850, 640))
                flush(1)
                capture('tower_moved')
                drag((845, 465), (700, 600))
                flush(1)
                capture('part_moved')
                if region(corner) == tower or region(middle) == cube_pixels:
                    raise RuntimeError('Dragging left the prime tower or the part in place')
                click(1109, 44)  # Slice plate
                until(lambda: max(pixels('10x10+240+40')) < 200 and region('200x60+850+80') != b'')
                time.sleep(25)
                capture('sliced')
                click(182, 50)
                flush(1)
                capture('real_tower')  # Ribs instead of the estimated box
                return
            if os.environ.get('ORCA_GUI_TOOLS'):
                select_all()
                for name in ['m', 'r', 's']:
                    key(name)
                    flush(1)
                    capture(f'tool_{name}')
                part = '360x360+640+350'
                start = region(part)

                def changed(what, action):
                    before = region(part)
                    action()
                    flush(1)
                    capture(what)
                    if region(part) == before:
                        raise RuntimeError((what, 'changed nothing'))
                    ctrl('z')
                    flush(.8)
                    if region(part) != before:
                        raise RuntimeError((what, 'was not undone'))

                def typed():
                    click(474, 228)
                    for digit in '200':
                        key(digit)
                    key('Return')

                changed('scale_typed_s', typed)
                changed('corner_dragged_s', lambda: drag((842, 537), (900, 537)))
                key('r')
                flush(.7)
                changed('turned_r', lambda: drag((850, 494), (790, 540)))
                key('m')
                flush(.7)
                changed('moved_m', lambda: drag((837, 502), (930, 445)))
                click(449, 257)  # Align left
                flush(1)
                capture('aligned')
                if region(part) == start:
                    raise RuntimeError('Aligning changed nothing')
                return
            if os.environ.get('ORCA_GUI_PARTS'):
                first, middle, last = ['36x24+{}+{}'.format(*p) for p in [(748, 548), (796, 515), (842, 480)]]
                before = {part: region(part) for part in [first, middle, last]}

                def changed(what, *parts):
                    flush(1)
                    capture(what)
                    found = {part for part in before if region(part) != before[part]}
                    if found != set(parts):
                        raise RuntimeError((what, found))

                click(107, 173)
                held = x.XKeysymToKeycode(display, x.XStringToKeysym(b'Control_L'))
                test.XTestFakeKeyEvent(display, held, 1, 0)
                click(107, 216)
                test.XTestFakeKeyEvent(display, held, 0, 0)
                flush(1)
                capture('two_selected')
                before = {part: region(part) for part in before}
                drag((766, 563), (836, 610))
                changed('two_moved', first, last)
                ctrl('z')
                changed('moved_back')
                key('Delete')
                changed('two_deleted', first, middle, last)  # The object that remains is selected
                return
            if os.environ.get('ORCA_GUI_CLONE'):
                click(815, 526)
                flush(.5)
                ctrl('k')
                flush(.7)
                capture('clone')
                key('BackSpace')
                key('3')
                key('Return')
                flush(1.5)
                capture('cloned')
                click(700, 93, 3)  # Arrange options
                flush(.5)
                capture('arrange')
                click(1100, 700)
                click(815, 500)
                ctrl('k')
                flush(.7)
                click(484, 449)  # Fill
                flush(3)
                capture('filled')
                return
            if os.environ.get('ORCA_GUI_SAVE'):
                folder = root / 'OrcaSlicer/user/default/process'
                side(300, 332)
                flush(.7)
                capture('save_form')
                click(438, 463)
                name = '0.20mm Standard @BBL A1 - Copy'
                until(lambda: (folder / f'{name}.info').exists())
                data = json.loads((folder / f'{name}.json').read_text())
                info = (folder / f'{name}.info').read_text().splitlines()
                if data['inherits'] != '0.20mm Standard @BBL A1' or info[0] != 'sync_info = create':
                    raise RuntimeError(('Incorrect preset', data, info))
                time.sleep(.7)
                side(300, 332)
                flush(.7)
                click(700, 399)
                key('space')
                flush(.5)
                capture('refused')
                print('Preset saved as', name)
                return
            if os.environ.get('ORCA_GUI_TEMPLATE'):
                side(121, 265)
                side(146, 286)
                time.sleep(1)
                capture('dialog')
                click(*find('Create Printer'))  # the radio button, under the title of the window
                vendor = find('Vendor')
                click(vendor[0] + 120, vendor[1])
                for char in 'local':
                    key(char)
                click(*find('PLA template'))  # the OCR misreads Generic
                click(*find('process template'))
                capture('chosen')
                click(*find_button('Create'))
                presets = root / 'OrcaSlicer/user/default'
                saved = presets / 'process/base/process template @local Bambu Lab A1 0.4 nozzle.json'
                until(saved.is_file)
                time.sleep(1)
                capture('created')
                data = json.loads(saved.read_text())
                assert data['wall_loops'] == '2' and data['top_shell_layers'] == '5', data
                assert data['compatible_printers'] == ['local Bambu Lab A1 0.4 nozzle'], data
                assert list(presets.glob('filament/base/Generic PLA template @local*.json'))
                print('Created a printer and its presets from the templates')
                return
            if os.environ.get('ORCA_GUI_PRESETS'):
                for i, label in enumerate(('printer', 'filament', 'compare', 'picker', 'sync')):
                    side(121, 265)
                    capture('presets')
                    side(146, 286 + 21 * i)
                    time.sleep(.7)
                    capture(label)
                    if label == 'filament':
                        click(430, 454)
                        for char in 'silk':
                            key(char)
                        click(422, 410)
                        for char in 'sample':
                            key(char)
                        time.sleep(.5)
                        capture('named')
                        click(370, 495)
                        capture('created')
                        folder = root / 'OrcaSlicer/user/default/filament/base'
                        until(lambda: list(folder.glob('sample*.json')))
                        saved, = folder.glob('sample*.json')
                        data = json.loads(saved.read_text())
                        fid = 'P' + hashlib.md5(b'sample PLA silk', usedforsecurity=False).hexdigest()[:7]
                        if (data['filament_vendor'] != ['sample'] or data.get('inherits')
                                or data['filament_id'] != fid or data['compatible_printers'] != ['Bambu Lab A1 0.4 nozzle']):
                            raise RuntimeError(('Incorrect filament', saved, data))
                        print('Created filament', saved.name, fid)
                    else:
                        key('Escape')
                    time.sleep(.4)
                return
            if os.environ.get("ORCA_GUI_DESIGN"):
                if os.environ.get("ORCA_GUI_MCP"):
                    from oracle.cad.control import exercise
                    exercise(root/"design.sock")
                    backup = root/"OrcaSlicer/cache/unsaved.3mf"
                    def committed():
                        if not backup.exists():
                            return False
                        with zipfile.ZipFile(backup) as archive:
                            if "Metadata/orca_cad.bin" not in archive.namelist():
                                return False
                            recipe = archive.read("Metadata/orca_cad.bin")
                            if int.from_bytes(recipe[4:8], "little") != 5:
                                return False
                            (output/"mcp.bin").write_bytes(recipe)
                            return True
                    until(committed)
                    if ref := os.environ.get("ORCA_CAD_REFERENCE"):
                        fields = subprocess.check_output([ref, output/"mcp.bin"], text=True).split()
                        if (fields[:2] != ["5", "2"] or abs(float(fields[2])-8*6*12) > 1e-8
                                or abs(float(fields[3])-math.pi*(20**2-10**2)*10) > 1e-8):
                            raise ValueError(fields)
                        print("C++ socket replay matched bytes, features, bodies, volumes:", fields)
                    capture("mcp")
                    return
                click(168, 43)
                time.sleep(1)
                capture("design")
                slot = bool(os.environ.get("ORCA_GUI_DESIGN_SLOT"))
                if slot:
                    click(204, 113)
                    capture("slot_tool")
                test.XTestFakeMotionEvent(display, -1, 565, 320, 0)
                flush(.3)
                test.XTestFakeButtonEvent(display, 1, 1, 0)
                flush(.3)
                test.XTestFakeMotionEvent(display, -1, 765, 345 if slot else 470, 0)
                flush(.4)
                test.XTestFakeButtonEvent(display, 1, 0, 0)
                flush(.5)
                capture("sketch")
                click(278, 82)
                time.sleep(.5)
                capture("solid")
                click(630, 82)
                time.sleep(1)
                capture("sent")
                backup = root/"OrcaSlicer/cache/unsaved.3mf"
                def sent():
                    if not backup.exists():
                        return False
                    with zipfile.ZipFile(backup) as project:
                        if "Metadata/orca_cad.bin" not in project.namelist():
                            return False
                        recipe = project.read("Metadata/orca_cad.bin")
                        if int.from_bytes(recipe[4:8], "little") != 2:
                            return False
                        if len([p for p in project.namelist() if p.startswith("3D/Objects/")]) < 2:
                            return False
                        (output/"design.bin").write_bytes(recipe)
                        return True
                until(sent)
                if ref := os.environ.get("ORCA_CAD_REFERENCE"):
                    fields = subprocess.check_output([ref, output/"design.bin"], text=True).split()
                    # 5 px/mm. The slot has 40 mm between centres and 5 mm radius.
                    expected = (40*10 + math.pi*25 if slot else 40*30)*10
                    if fields[:2] != ["2", "1"] or abs(float(fields[2])-expected) > 1e-8:
                        raise ValueError(fields)
                    print("C++ replay matched bytes, features, bodies, volume:", fields)
                print("Design backup contains two features and the additional object")
                return
            if os.environ.get('ORCA_GUI_HINT'):
                click(285, 10)
                capture('help')
                click(289, 53)
                time.sleep(1)
                capture('hint')
                key('Escape')
                click(1000, 45)  # Slice all
                until(lambda: list(root.glob('orca-gui-*/result.json')))
                capture('tip_folded')
                return
            if os.environ.get('ORCA_GUI_PAGES'):
                click(522, 42)
                capture('project')
                click(45, 42)
                capture('home')
                return
            if os.environ.get('ORCA_GUI_PUBLISH'):
                modifiers = [x.XKeysymToKeycode(display, x.XStringToKeysym(name)) for name in (b'Control_L', b'Shift_L')]
                for code in modifiers:
                    test.XTestFakeKeyEvent(display, code, 1, 0)
                key('e')
                for code in modifiers:
                    test.XTestFakeKeyEvent(display, code, 0, 0)
                flush(1)
                capture('publish')
                click(337, 376)  # Retraction Length
                click(425, 196)  # Filament
                capture('publish_filament')
                click(337, 251)  # Enable
                flush(.5)
                click(337, 313)  # Type
                capture('publish_enabled')
                click(494, 196)  # Process
                click(470, 173)
                for c in 'layer':
                    key(c)
                flush(.5)
                capture('publish_filter')
                click(337, 271)
                capture('publish_checked')
                click(882, 689)  # OK
                until(lambda: list(root.glob('*.published.3mf')))
                time.sleep(1)
                file, = root.glob('*.published.3mf')
                with zipfile.ZipFile(file) as saved:
                    model = saved.read('3D/3dmodel.model').decode()
                fields = dict(re.findall(r'<metadata name="(orca_published\w*)">([^<]*)<', model))
                capture('published')
                fields = {name: html.unescape(value) for name, value in fields.items()}
                material, = json.loads(fields['orca_published_material_keys'])
                keys = json.loads(fields['orca_published_keys'])
                if keys != ['retraction_length#0', 'initial_layer_infill_speed#0'] or material['type'] != 'PLA':
                    raise RuntimeError(f'Wrong published settings: {keys} {material}')
                if material['publish_color'] or 'retraction_length = 0.8' not in fields['orca_published_config']:
                    raise RuntimeError('Published values differ from the choices')
                print('Published', keys, 'and required', material['type'])
                (output / file.name).write_bytes(file.read_bytes())
                return
            if os.environ.get('ORCA_GUI_OBJECTS'):
                click(112, 145, 3)
                capture('object_menu')
                key('Escape')
                flush(.5)
                key('KP_Add')
                flush(.7)
                capture('instances')
                click(105, 188)
                key('Right')
                flush(.6)
                capture('instance_move')
                return
            if os.environ.get('ORCA_GUI_PREPARE'):
                key('l')
                time.sleep(1)
                capture('painting')
                key('Escape')
                time.sleep(.6)
                key('c')
                time.sleep(1)
                capture('cut_dialog')
                key('Escape')
                time.sleep(.6)
                key('space')
                time.sleep(1)
                capture('speed_dial')
                key('Escape')
                time.sleep(.6)
            if plugins_dialog:
                catalog = root / 'OrcaSlicer/orca_plugins'
                package = catalog / wheel.stem
                sidecar = package / '.install_state.json'
                settings = catalog / 'config.json'
                until(lambda: (root / 'OrcaSlicer/OrcaSlicer.conf').exists()
                      and json.loads((root / 'OrcaSlicer/OrcaSlicer.conf').read_text()).get('models'))
                time.sleep(3)
                click(286, 10)
                click(304, 78)
                capture('plugins-empty')
                click(88, 138)
                capture('plugins-installed')
                until(sidecar.exists)
                assert (package / wheel.name).read_bytes() == wheel.read_bytes()
                assert json.loads(sidecar.read_text())['enabled'] is False
                assert not (package / 'loaded').exists()
                click(247, 190)
                capture('plugins-trust')
                click(452, 431)
                capture('plugins-enabled')
                until(lambda: (package / 'loaded').exists()
                      and json.loads(sidecar.read_text())['enabled'] is True)
                click(120, 250)
                capture('plugins-settings')
                click(452, 382)
                select_all()
                key('7')
                click(443, 447)
                capture('plugins-saved')
                until(settings.exists)
                assert json.loads(settings.read_text())['config'] == [{
                    'plugin_key': wheel.stem, 'capability': 'Echo', 'capability_type': 'script',
                    'plugin_version': '1', 'cap_config': 7}]
                click(245, 190)
                until(lambda: (package / 'unloaded').exists()
                      and json.loads(sidecar.read_text())['enabled'] is False)
                capture('plugins-disabled')
                click(123, 229)
                capture('plugins-delete')
                click(519, 431)
                capture('plugins-uninstalled')
                until(lambda: not package.exists())
                assert settings.is_file() and wheel.is_file()
                print('Installed, enabled, configured, disabled and uninstalled the local wheel')
                return

            if plugin:
                until(lambda: json.loads((root / 'OrcaSlicer/OrcaSlicer.conf').read_text()).get('models'))
                time.sleep(3)
                click(286, 10)  # Help
                click(304, 78)  # Plugins, after the release hint action
                time.sleep(1)
                capture('plugins')
                assert not (plugin / 'loaded').exists()
                click(290, 190)  # Enabled
                click(452, 431)  # Trust and load
                until(lambda: (plugin / 'loaded').exists())
                click(170, 271)  # Run Echo
                until(lambda: (plugin.parent / 'config.json').exists())
                click(201, 291)  # Enable Mark for post-processing
                capture('plugins_active')
                click(669, 105)

            if os.environ.get('ORCA_GUI_ARCHIVE'):
                click(45, 95)
                time.sleep(.7)
                capture('all')
                click(42, 254)
                click(94, 10)  # View
                time.sleep(1.5)
                capture('view_menu')
                key('Escape')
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
                click(34, 236)  # OK below the disabled acceleration and speed fields
                time.sleep(1)
                capture('calibration_save')
                crop = subprocess.check_output(['convert', str(output / 'calibration_save.png'), '-crop',
                                                '530x120+375+344', '-resize', '200%', 'png:-'])
                prompt = subprocess.check_output(['tesseract', 'stdin', 'stdout', '--psm', '6'], input=crop)
                if b'unsaved changes' not in prompt:
                    raise RuntimeError(('Missing save prompt before calibration', prompt))
                click(480, 430)  # Don't save the input cube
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
            if dialogs:
                click(105, 145)
                key('KP_Add')
            click(690, 90)  # Arrange
            time.sleep(.5)
            capture('arranged')
            preview_tab = '65x14+260+38'
            inactive = region(preview_tab)
            click(1000, 45)  # Slice all
            if os.environ.get("ORCA_GUI_FLEET"):
                capture("dispatch")
            until(lambda: list(root.glob('orca-gui-*/result.json')))
            time.sleep(4)
            until(lambda: region(preview_tab) != inactive)
            capture('sliced')
            job, = root.glob('orca-gui-*/plate_1.gcode')
            with zipfile.ZipFile(job.with_name('sliced.gcode.3mf')) as archive:
                for name in ['plate_1', 'plate_no_light_1', 'top_1', 'pick_1', 'plate_1_small']:
                    png = archive.read('Metadata/' + name + '.png')
                    size = 128 if name.endswith('_small') else 512
                    if png[16:24] != size.to_bytes(4, 'big') * 2:
                        raise RuntimeError('Wrong thumbnail dimensions for ' + name)
                    (output / (name + '.png')).write_bytes(png)
            if device:
                if os.environ.get('ORCA_GUI_SWITCH'):
                    click(415, 45)
                    # Two extruders, the right one in use.
                    report('IDLE', device={'extruder': {'state': 0x002}})
                    time.sleep(1.5)
                    capture('nozzles')
                    stream = client.makefile('rb')

                    def sent(**expected):
                        payload = json.loads(stream.readline())['print']
                        if {key: payload.get(key) for key in expected} != expected:
                            raise RuntimeError(('Payload differs', payload, expected))

                    click(23, 554)  # Left
                    sent(command='select_extruder', extruder_index=1)
                    report('IDLE', device={'extruder': {'state': 0x2002}})
                    time.sleep(1.5)
                    capture('switching')
                    report('IDLE', device={'extruder': {'state': 0x3002}})
                    time.sleep(1.5)
                    capture('failed_switch')
                    click(*find('Retry'))
                    sent(command='ams_control', param='resume')
                    report('IDLE', device={'extruder': {'state': 0x012}})
                    time.sleep(1.5)
                    capture('left')
                    print('Changed the extruder over LAN loopback')
                    return
                if os.environ.get('ORCA_GUI_FLEET'):
                    click(520, 45)
                    capture('fleet')
                    click(15, 158)
                    click(15, 179)
                    capture('choices')
                    click(226, 200)
                    capture('sending')
                    click(180, 83)
                    capture('sent')
                    for socket_, expected in [(client, '093-loopback'), (second, '093-secondary')]:
                        with socket_.makefile('rb') as f:
                            reply = json.loads(f.readline())
                        if (reply['params']['dev_id'] != expected or reply['params']['ams_mapping'] != '[1]'
                                or reply['bytes'] != job.stat().st_size):
                            raise RuntimeError(('Fleet routing differs', reply))
                    second.close()
                    print('Two LAN jobs verified', job.stat().st_size)
                    return
                if os.environ.get('ORCA_GUI_ERRORS'):
                    stream = client.makefile('rb')
                    click(415, 45)
                    report('PAUSE', print_error=0x03008003, job_id='77', subtask_id='78')
                    time.sleep(1.5)
                    capture('error')
                    client.sendall((json.dumps({'print': {'command': 'project_file', 'sequence_id': '20003',
                                                          'err_code': 0x05008061, 'err_index': 2}}) + '\n').encode())
                    time.sleep(1)
                    capture('refused')
                    click(630, 500)  # Ignore this and Resume
                    sent = json.loads(stream.readline())
                    if sent != {'print': {'command': 'ignore', 'err': str(0x05008061), 'param': 'reserve',
                                          'job_id': '77', 'sequence_id': '20000'}}:
                        raise RuntimeError(('Error answer differs', sent))
                    click(787, 207)  # Closes the print error
                    sent = json.loads(stream.readline())['system']
                    if (sent['command'], sent['err'], sent['sequence_id']) != ('uiop', '03008003', '20001'):
                        raise RuntimeError(('Closing differs', sent))
                    flush(.6)
                    capture('answered')
                    print('Printer errors answered over LAN loopback')
                    return
                if dialogs:
                    def dialog_report(state, **overrides):
                        ams = {'id': '0', 'info': '3', 'display_name': 'Loopback AMS',
                               'humidity_raw': '29', 'temp': '25.5', 'dry_time': 47, 'dry_sf_reason': []}
                        ams.update(overrides.pop('unit', {}))
                        flags = (1 << 49) | (1 << 31)
                        if safety:
                            flags |= (1 << 62) | (1 << 12)
                        report(state, cfg=overrides.pop('cfg', '0'), fun=f'{flags:x}', fun2='24', aux='1000', stat='0',
                               xcam={'cfg': 1 << 20}, plate_idx=1, subtask_id='4242',
                               ams={'ams_exist_bits': '1', 'tray_exist_bits': '0', 'ams': [ams]}, **overrides)

                    def expect(section, **fields):
                        raw = json.loads(stream.readline())
                        payload = raw[section]
                        if payload != fields:
                            raise RuntimeError(('Dialog payload differs', raw, fields))

                    dialog_report('IDLE', cfg='200000000' if safety else '0')
                    client.sendall((json.dumps({'info': {'command': 'get_version', 'module': [
                        {'name': 'ota', 'sw_ver': '01.02.03.04'}, {'name': 'ams/0', 'sw_ver': '02.03.04.05'}]
                    }}) + '\n').encode())
                    click(415, 45)
                    time.sleep(1)
                    capture('dialogs_status')
                    stream = client.makefile('rb')
                    if safety:
                        click(140, 638)
                        capture('maintenance')
                        click(100, 185)
                        capture('maintenance_notice')
                        if select.select([client], [], [], .5)[0]:
                            raise RuntimeError('Maintenance must prevent sending idle heating changes')
                        dialog_report('IDLE')
                        flush(.7)
                        capture('safety_options')
                        click(30, 132)
                        expect('system', command='set_door_stat', sequence_id='20000', config=1)
                        click(30, 185)
                        expect('print', command='set_against_continued_heating_mode', sequence_id='20001', enable=True)
                        print('Safety Options verified over LAN loopback')
                        return
                    click(49, 587)
                    capture('print_options')
                    click(30, 159)
                    expect('xcam', command='xcam_control_set', sequence_id='20000', module_name='plate_offset_switch',
                           control=False, enable=False, print_halt=True)
                    key('Escape')

                    click(33, 427)
                    capture('send_dialog')
                    click(41, 233)
                    sent = json.loads(stream.readline())
                    dialog_report('RUNNING', subtask_name=sent['params']['task_name'])
                    flush(.6)
                    click(137, 587)
                    capture('skip_objects')
                    click(94, 132)  # Zoom In
                    capture('skip_zoom')
                    click(31, 132)  # Zoom Out to the original crop
                    pixel = subprocess.check_output(['convert', str(output / 'pick_1.png'),
                                                     '-crop', '1x1+250+232', '-depth', '8', 'rgba:-'])
                    if len(pixel) != 4 or pixel[3] != 255:
                        raise RuntimeError('No object at the selected position in the sliced pick image')
                    selected = int.from_bytes(pixel[:3], 'little')
                    click(160, 272)
                    click(39, 517)
                    capture('skip_confirm')
                    click(47, 552)
                    expect('print', command='skip_objects', sequence_id='20001', obj_list=[selected])

                    dialog_report('IDLE')
                    flush(.6)
                    click(261, 587)
                    capture('drying_idle')
                    click(39, 267)
                    capture('drying_confirm')
                    click(39, 286)
                    expect('print', command='ams_filament_drying', sequence_id='20002', ams_id=0,
                           mode=1, filament='PLA', temp=45, duration=12, humidity=0, rotate_tray=False,
                           cooling_temp=50, close_power_conflict=False)
                    dialog_report('IDLE', unit={'info': '400023', 'dry_sf_reason': [6],
                                              'dry_setting': {'dry_filament': 'PLA', 'dry_temperature': 45,
                                                              'dry_duration': 12}})
                    flush(.6)
                    capture('drying_active')
                    click(40, 240)
                    expect('print', command='ams_filament_drying', sequence_id='20003', ams_id=0,
                           mode=0, filament='', temp=0, duration=0, humidity=0, rotate_tray=False,
                           cooling_temp=0, close_power_conflict=False)
                    dialog_report('IDLE', unit={'dry_sf_reason': [1, 2]})
                    flush(.6)
                    capture('drying_blocked')
                    key('Escape')

                    dialog_report('IDLE', upgrade_state={'status': 'IDLE', 'progress': '0', 'new_version_state': 1,
                                                        'ota_new_version_number': '02.00.00.00'})
                    click(579, 85)
                    expect('info', command='get_version', sequence_id='20004')
                    capture('firmware_available')
                    click(60, 221)
                    capture('firmware_confirm')
                    click(48, 179)
                    expect('upgrade', command='upgrade_confirm', sequence_id='20005', src_id=1)
                    for _ in range(3):
                        dialog_report('IDLE', upgrade_state={'status': 'FLASHING', 'progress': '42', 'dis_state': 2})
                    flush(.6)
                    capture('firmware_updating')
                    dialog_report('IDLE', upgrade_state={'status': 'UPGRADE_SUCCESS', 'progress': '100', 'dis_state': 3})
                    expect('info', command='get_version', sequence_id='20006')
                    capture('firmware_finished')
                    stream.close()
                    print('Four device dialogs verified over LAN loopback')
                    return
                if os.environ.get('ORCA_GUI_MEDIA'):
                    import base64
                    client.sendall(b'FRAME ' + base64.b64encode((output / 'plate_1.png').read_bytes()) + b'\n')
                    report('IDLE')
                click(415, 45)
                time.sleep(1)
                capture('device')
                stream = client.makefile('rb')
                if os.environ.get('ORCA_GUI_MEDIA'):
                    click(522, 84)
                    click(151, 118)
                    req = json.loads(stream.readline())
                    if req != {'cmdtype': 1, 'sequence': 0, 'req': {'api_version': 2, 'notify': 'DETAIL', 'type': 'model'}}:
                        raise RuntimeError(('LIST_INFO mismatch', req))
                    files = [{'name': 'cube.3mf', 'path': '/sdcard/cube.3mf', 'size': job.stat().st_size}]
                    client.sendall((json.dumps({'sequence': 0, 'result': 0, 'reply': {'file_lists': files}}) + '\n').encode())
                    time.sleep(1)
                    capture('storage')
                    click(312, 159)
                    capture('storedialog')
                    click(36, 165)
                    sent = json.loads(stream.readline())['storage_print']
                    if (sent['dst_file'], sent['plate_index'], sent['print_type']) != ('/sdcard/cube.3mf', 1, 'from_sdcard_view'):
                        raise RuntimeError(('Stored print mismatch', sent))
                    print('Camera, model list and stored print verified')
                    stream.close()
                    return
                click(81, 424)
                pause = json.loads(stream.readline())['print']
                if pause['command'] != 'pause' or pause['sequence_id'] != '20000':
                    raise RuntimeError('Pause differs from DeviceManager')
                report('PAUSE')
                time.sleep(1)
                click(81, 424)
                if json.loads(stream.readline())['print']['command'] != 'resume':
                    raise RuntimeError('Resume not delivered')
                click(36, 450)
                for node in ['chamber_light', 'chamber_light2']:
                    light = json.loads(stream.readline())['system']
                    if light != {'command': 'ledctrl', 'sequence_id': str(20002 + int(node.endswith('2'))),
                                 'led_node': node, 'led_mode': 'on', 'led_on_time': 500,
                                 'led_off_time': 500, 'loop_times': 1, 'interval_time': 1000}:
                        raise RuntimeError(('LED differs', light))
                click(294, 84)
                capture('hms')
                click(227, 85)
                report('IDLE')
                time.sleep(1)
                click(734, 520)
                capture('selected')
                click(792, 580)
                capture('material')
                click(50, 302)
                command = json.loads(stream.readline())['print']
                if command != {'command': 'ams_filament_setting', 'sequence_id': '20004',
                               'ams_id': 0, 'slot_id': 1, 'tray_id': 1, 'tray_info_idx': 'GFL99',
                               'setting_id': '', 'tray_color': '00FF00FF', 'tray_type': 'PLA',
                               'nozzle_temp_min': 190, 'nozzle_temp_max': 230}:
                    raise RuntimeError(('AMS material differs', command))
                for i, (x_pos, target) in enumerate([(840, 1), (890, 255)]):
                    click(x_pos, 580)
                    command = json.loads(stream.readline())['print']
                    if command != {'command': 'ams_change_filament', 'sequence_id': str(20005 + i),
                                   'curr_temp': 210, 'tar_temp': 210, 'ams_id': 0,
                                   'slot_id': target, 'target': target}:
                        raise RuntimeError(('AMS change differs', command))
                print('AMS material, load and unload verified')
                click(36, 420)
                capture('mapping')
                # PrePrintChecker: these reports must keep the job from leaving the window.
                def refused(name, x_pos, y_pos):
                    time.sleep(1)
                    capture(name)
                    click(x_pos, y_pos)
                    if select.select([client], [], [], 1)[0]:
                        raise RuntimeError(f'The job was sent although the check {name} blocks it')
                report('IDLE', nozzle_diameter='0.6', nozzle_type='hardened_steel')
                refused('nozzle', 44, 325)
                report('IDLE', home_flag=3 << 8, nozzle_diameter='0.4', nozzle_type='hardened_steel')
                refused('storage', 44, 280)
                report('RUNNING')
                refused('busy', 44, 280)
                # A different nozzle may still be used once the user confirms it.
                report('IDLE', home_flag=1 << 8, nozzle_diameter='0.6', nozzle_type='hardened_steel')
                time.sleep(1)
                click(34, 178)
                capture('confirmed')
                click(44, 325)
                reply = json.loads(stream.readline())
                if reply['params']['ams_mapping'] != '[1]' or reply['bytes'] != job.stat().st_size:
                    raise RuntimeError('Print job or AMS tray differs')
                print('LAN pause, resume, mapped print verified, bytes', reply['bytes'])
                click(658, 45)
                capture('wizard')
                click(300, 145)
                capture('history')
                query = json.loads(stream.readline())['print']
                if query['command'] != 'extrusion_cali_get' or query['nozzle_diameter'] != '0.4':
                    raise RuntimeError(('History query differs', query))
                rows = [{'name': 'PLA test', 'filament_id': 'GFL99', 'k_value': '0.034', 'n_coef': '1.4',
                         'cali_idx': 1, 'ams_id': 0, 'slot_id': 1, 'tray_id': 1}]
                client.sendall((json.dumps({'print': {'command': 'extrusion_cali_get',
                                                     'filaments': rows, 'nozzle_diameter': '0.4'}}) + '\n').encode())
                time.sleep(1)
                capture('results')
                print('Calibration history queried')
                stream.close()
                return
            click(1252, 329)  # Layer slider
            time.sleep(1)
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
                settings = json.loads(project.read('Metadata/project_settings.config'))
                # Preset::get_default_bed_type, A1 0.4 machine preset (model N2S).
                if settings['curr_bed_type'] != 'High Temp Plate':
                    raise RuntimeError('Wizard bed differs from Preset.cpp')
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
            time.sleep(1)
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
            if download_server:
                finish_download.set()
                download_server.shutdown()
                download_server.server_close()
            if help_server:
                help_server.shutdown()
                help_server.server_close()
            if native_printer:
                native_printer.close()
            if moonraker:
                moonraker.shutdown()
                moonraker.server_close()
            if device:
                listener.close()
                if 'client' in locals():
                    client.close()


if __name__ == '__main__':
    if len(sys.argv) != 2:
        sys.exit('usage: python3 oracle/gui/flow.py SCREENSHOT_DIRECTORY')
    Path(sys.argv[1]).mkdir(parents=True, exist_ok=True)
    subprocess.run(['xvfb-run', '-n', str(1000 + os.getpid() % 50000), '-s', '-screen 0 1280x820x24', sys.executable, '-c',
                    'from oracle.gui.flow import drive; drive()', sys.argv[1]], check=True)
