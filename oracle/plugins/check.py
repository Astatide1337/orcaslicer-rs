"""Exercise the release's unmodified lifecycle fixture in the isolated worker."""
from pathlib import Path
import json
import subprocess
import sys
import tempfile

source = (Path(sys.argv[1]) / 'tests/slic3rutils/test_plugin_lifecycle.cpp').read_text()
echo = source.split('ECHO_PLUGIN_SOURCE = R"PY(', 1)[1].split(')PY"', 1)[0]
worker = Path(__file__).resolve().parents[2] / 'crates/gui/src/plugin_worker.py'


def replay(*requests):
    proc = subprocess.run([sys.executable, '-I', '-B', '-u', worker], text=True, check=True,
                          input=''.join(json.dumps(req) + '\n' for req in requests),
                          capture_output=True, timeout=15)
    responses = [json.loads(line) for line in proc.stdout.splitlines()]
    assert len(requests) == len(responses), responses
    return responses


with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / 'echo.py'
    path.write_text(echo)
    inspect = dict(op='inspect', path=str(path))
    load = dict(inspect, op='load')
    execute = dict(op='execute', name='Echo', version='2.5.5')
    unload = dict(op='unload')
    info, caps, result, end = replay(inspect, load, execute, unload)
    assert info['result']['version'] == '1.0'
    assert caps == {'result': {'Echo': 'Script'}}
    assert result['result']['status'] == 'Success'
    assert end == {'result': None}
    assert 'error' in replay(dict(load, disabled=['Echo']), execute, unload)[1]
    path.write_text(echo + '\nraise RuntimeError("import failed")')
    info, error = replay(inspect, load)
    assert 'result' in info and 'import failed' in error['error']
    path.write_text('raise RuntimeError("must never execute")')
    assert 'error' in replay(inspect)[0]
    print('Echo discovery, load, execute, unload, disabled capability, import failure and missing metadata passed')
    duo = source.split('two_cap_source = R"PY(', 1)[1].split(')PY"', 1)[0]
    path.write_text(duo)
    caps, alpha, beta, end = replay(dict(load, disabled=['Alpha']), dict(execute, name='Alpha'),
                                    dict(execute, name='Beta'), unload)
    assert caps == {'result': {'Alpha':'Script', 'Beta':'Script'}}
    assert 'error' in alpha and beta['result']['status']=='Success'
    import zipfile
    wheel = path.with_suffix('.whl')
    with zipfile.ZipFile(wheel, 'w') as archive:
        archive.writestr('echo/__init__.py',echo)
        archive.writestr('echo-1.dist-info/METADATA','Name: echo\nVersion: 1\n')
        archive.writestr('echo-1.dist-info/WHEEL','Wheel-Version: 1.0\nTag: py3-none-any\n')
        archive.writestr('echo-1.dist-info/RECORD','echo/__init__.py,,\n')
    caps, result, end = replay(dict(load, path=str(wheel)), execute, unload)
    assert caps == {'result': {'Echo':'Script'}} and result['result']['status']=='Success'
    print('Duo selective enable and pure Python wheel passed')
