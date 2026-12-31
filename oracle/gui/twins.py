#!/usr/bin/env python3
"""twins.py OFFICIAL OURS PROFILES MODEL OUT [SEED COUNT [JOBS]] [--printer NAME] [--options MOST]: slices a model in the windows of both programs.

The command line of the original adds and changes settings that its window does not, so equal files from there prove
little about the window. Here both windows start with the same settings file on private screens without a network,
open MODEL, get a click on "Slice plate" and leave their G-code in a temporary folder. The files have to be the same
apart from the date and the numbers that the original counts for its objects. PROFILES is resources/profiles of the
original. MODEL may be a folder of .obj files to choose from. With --options a process preset of the user changes up
to MOST settings at random. Needs Xvfb, XTest and unshare. Differing files stay in OUT."""
import base64, ctypes, difflib, io, json, os, random, re, shutil, signal, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / 'export'))
import overrides

SLICE = (912, 55)
PRESET = 'Twin'
DATE = re.compile(rb'on \d{4}-\d\d-\d\d at \d\d:\d\d:\d\d')
LABEL = re.compile(rb'((?:model|unique) label id: )[\d,]+')
OBJECT = re.compile(rb'(M624|M625|; OBJECT_ID:)[^\n]*')


def printers(profiles):
    """Every nozzle of every printer with its preferred process and filament."""
    for index in sorted(profiles.glob('*.json')):
        listed = json.loads(index.read_text())
        presets = {}
        for entry in listed.get('machine_list', []):
            path = profiles / index.stem / entry['sub_path']
            if path.is_file():
                presets[entry['name']] = json.loads(path.read_text())

        def value(name, key):
            while name in presets:
                if presets[name].get(key):
                    found = presets[name][key]
                    return found[0] if isinstance(found, list) else found
                name = presets[name].get('inherits', '')

        for name, preset in presets.items():
            got = [value(name, k) for k in ('printer_model', 'printer_variant', 'default_print_profile', 'default_filament_profile')]
            if preset.get('instantiation') == 'true' and all(got):
                yield index.stem, name, *got


def settings(case, process):
    vendor, machine, model, variant, _, filament = case
    return {
        'app': {'language': 'en_US', 'version': '2.5.5', 'default_page': '1', 'show_hints': False, 'check_stable_update_only': True,
                'auto_update_check': False, 'show_splash_screen': False, 'single_instance': False, 'region': 'Others'},
        'filaments': [filament],
        'firstguide': {'finish': True, 'privacyuse': False},
        'models': [{'vendor': vendor, 'model': model, 'nozzle_diameter': variant}],
        'orca_presets': [{'machine': machine, 'process': process, 'filament': filament, 'filament_colors': '#26A69A'}],
        'presets': {'machine': machine, 'process': process, 'filaments': [filament]},
    }


def click(display, x, y):
    lib, test = ctypes.CDLL('libX11.so.6'), ctypes.CDLL('libXtst.so.6')
    lib.XOpenDisplay.restype = ctypes.c_void_p
    screen = ctypes.c_void_p(lib.XOpenDisplay(display.encode()))
    if not screen:
        return
    for step in ((test.XTestFakeMotionEvent, -1, x, y, 0), (test.XTestFakeButtonEvent, 1, 1, 0), (test.XTestFakeButtonEvent, 1, 0, 0)):
        step[0](screen, *step[1:])
        lib.XFlush(screen)
        time.sleep(.2)
    lib.XCloseDisplay(screen)


def shot(display, path):
    subprocess.run(['import', '-display', display, '-window', 'root', str(path)], timeout=20, check=False)


def window(program, folder, case, options, model, number):
    """The G-code of a plate that is sliced in a window."""
    shutil.rmtree(folder, ignore_errors=True)
    home, temp = folder / 'home', folder / 'tmp'
    data = home / '.config/OrcaSlicer'
    for path in (data, temp):
        path.mkdir(parents=True)
    process = case[4]
    if options:
        preset = {'type': 'process', 'name': PRESET, 'print_settings_id': PRESET, 'inherits': process, 'from': 'User',
                  'version': '2.5.5.0', 'is_custom_defined': '0', **options}
        presets = data / 'user/default/process'
        presets.mkdir(parents=True)
        (presets / f'{PRESET}.json').write_text(json.dumps(preset, indent=4))
        process = PRESET
    (data / 'OrcaSlicer.conf').write_text(json.dumps(settings(case, process), indent=4))
    display = f':{number}'
    env = {'PATH': os.environ['PATH'], 'HOME': str(home), 'XDG_CONFIG_HOME': str(home / '.config'), 'XDG_RUNTIME_DIR': str(home),
           'TMPDIR': str(temp), 'DISPLAY': display, 'GDK_BACKEND': 'x11', 'LANG': 'C.UTF-8', 'LIBGL_ALWAYS_SOFTWARE': '1',
           'WEBKIT_DISABLE_COMPOSITING_MODE': '1', 'SSL_CERT_FILE': '/etc/ssl/certs/ca-certificates.crt'}
    server = subprocess.Popen(['Xvfb', display, '-screen', '0', '1200x800x24'], stderr=subprocess.DEVNULL)
    time.sleep(1)
    log = open(folder / 'log', 'wb')
    child = subprocess.Popen(['unshare', '-rn', program, str(model)], env=env, stdout=log, stderr=log, start_new_session=True)
    try:
        size, still, end = 0, 0, time.time() + 150
        for step in range(10**6):
            time.sleep(1)
            files = [p for p in temp.rglob('*.gcode') if p.is_file()]
            now = max((p.stat().st_size for p in files), default=0)
            still = still + 1 if now and now == size else 0
            size = now
            if still >= 3:
                shot(display, folder / 'window.png')
                return max(files, key=lambda p: p.stat().st_size).read_bytes()
            if time.time() > end or child.poll() is not None:
                shot(display, folder / 'window.png')
                return None
            # The window may still be loading, and a click on a plate that is being sliced does nothing.
            if step > 5 and step % 4 == 0 and not now:
                click(display, *SLICE)
    finally:
        os.killpg(child.pid, signal.SIGKILL)
        child.wait()
        server.kill()
        server.wait()


PICTURE = re.compile(rb'; thumbnail(?:_\w+)? begin (\d+x\d+) \d+\n(.*?); thumbnail(?:_\w+)? end\n', re.S)


def pictures(data):
    """Decoded pictures, as their compressed sizes differ with a single pixel."""
    from PIL import Image
    found = {}
    for size, text in PICTURE.findall(data):
        raw = base64.b64decode(b''.join(line[2:] for line in text.splitlines()))
        try:
            found[size.decode()] = Image.open(io.BytesIO(raw)).convert('RGBA').tobytes()
        except OSError:
            found[size.decode()] = raw
    return found


def painted(files):
    """Pixels of the edges are the mean of four samples, which the graphics driver of the original rounds in its own way.
    So a step of one is counted and not called a difference."""
    a, b = map(pictures, files)
    wrong, steps = [], 0
    for size in sorted({*a, *b}):
        x, y = a.get(size, b''), b.get(size, b'')
        if len(x) != len(y) or any(abs(p - q) > 1 for p, q in zip(x, y)):
            wrong.append(f'picture {size}: {sum(p != q for p, q in zip(x, y))} of {len(x)} values differ')
        steps += sum(p != q for p, q in zip(x, y))
    return wrong, steps


def plain(data):
    data = PICTURE.sub(rb'; picture \1\n', data)
    return OBJECT.sub(rb'\1', LABEL.sub(rb'\1', DATE.sub(b'', data))).decode(errors='replace').splitlines()


def main():
    args = sys.argv[1:]
    named = {}
    for key in ('--printer', '--options'):
        if key in args:
            at = args.index(key)
            named[key] = args[at + 1]
            del args[at:at + 2]
    if len(args) < 5:
        sys.exit(__doc__)
    official, ours, profiles, model, out = (Path(a).resolve() for a in args[:5])
    seed, count, jobs = (int(a) for a in (args[5:] + ['1', '4', '2'][len(args) - 5:])[:3])
    cases = list(printers(profiles))
    rng = random.Random(seed)
    most = int(named.get('--options', 0))
    if '--printer' in named:
        cases = [c for c in cases if c[1] == named['--printer']] * (count if most else 1)
    else:
        cases = rng.sample(cases, count)
    models = sorted(model.glob('*.obj')) if model.is_dir() else [model]
    cases = [(c, overrides.pick(rng, most) if most else {}, rng.choice(models)) for c in cases]

    def compare(item):
        n, (case, options, model) = item
        folder = out / (re.sub(r'\W+', '_', case[1]) + (f'_{seed}_{n}' if options else ''))
        title = ' '.join([case[1], *([model.name, json.dumps(options)] if options else [])])
        with ThreadPoolExecutor(2) as both:
            runs = [both.submit(window, program, folder / name, case, options, model, 700 + 2 * n + i + os.getpid() % 100 * 100)
                    for i, (name, program) in enumerate((('official', official), ('ours', ours)))]
            files = [run.result() for run in runs]
        for name, data in zip(('official', 'ours'), files):
            if data:
                (folder / f'{name}.gcode').write_bytes(data)
                shutil.rmtree(folder / name)
        if None in files:
            return title, ['no G-code from ' + ' and '.join(n for n, f in zip(('official', 'ours'), files) if f is None)]
        changed = [l for l in difflib.unified_diff(*map(plain, files), n=0, lineterm='') if l[:3] not in ('---', '+++', '@@ ')]
        wrong, steps = painted(files)
        changed += wrong
        if not changed:
            shutil.rmtree(folder)
        return title + (f' ({steps} colour values of its pictures are one step off)' if steps else ''), changed

    same = 0
    with ThreadPoolExecutor(jobs) as pool:
        for name, changed in pool.map(compare, enumerate(cases)):
            same += not changed
            print(name, f'{len(changed)} lines differ' if changed else 'the same', *(c[:150] for c in changed[:12]), sep='\n  ', flush=True)
    print(f'{same} of {len(cases)} identical')
    sys.exit(same != len(cases) or not cases)


main()
