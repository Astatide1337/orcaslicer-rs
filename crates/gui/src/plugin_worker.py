"""Private JSON-lines worker. Only 'load' imports code. One package per process."""
import enum
import email.parser
import zipfile
import zipimport
import importlib.util
import inspect
import json
import os
from pathlib import Path
import sys
import tempfile
import tomllib
import types
import stat


# PluginFsUtils.cpp validates member names before extraction. Keep wheels in
# place for zipimport and check the same boundaries before inspecting/importing.
MAX_PACKAGE_BYTES = 64 * 1024 * 1024
MAX_EXPANDED_BYTES = 256 * 1024 * 1024
MAX_MEMBERS = 8192


def validate_wheel(archive):
    entries = archive.infolist()
    if len(entries) > MAX_MEMBERS or sum(e.file_size for e in entries) > MAX_EXPANDED_BYTES:
        raise ValueError('Wheel exceeds the archive limits')
    names = set()
    for entry in entries:
        name = entry.orig_filename
        key = name.removesuffix('/')
        mode = stat.S_IFMT(entry.external_attr >> 16)
        if (any(c in name for c in '\\:\0')
                or any(part in ('', '.', '..') for part in key.split('/'))):
            raise ValueError('Invalid wheel member path: ' + name)
        if mode not in (0, stat.S_IFDIR if entry.is_dir() else stat.S_IFREG):
            raise ValueError('Wheel links and special files are not supported')
        if entry.flag_bits & 1 or entry.compress_type not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
            raise ValueError('Wheel contains an unsupported entry')
        if key in names:
            raise ValueError('Duplicate wheel member: ' + name)
        names.add(key)


def wheel_metadata(path):
    with zipfile.ZipFile(path) as archive:
        validate_wheel(archive)
        meta, = (f for f in archive.namelist() if f.endswith('.dist-info/METADATA'))
        prefix = meta.rsplit('/', 1)[0] + '/'

        def read(name):
            entry = archive.getinfo(prefix + name)
            if entry.file_size > 4 * 1024 * 1024:
                raise ValueError('Wheel metadata too large')
            return archive.read(entry).decode('utf8')

        parser = email.parser.Parser()
        fields = parser.parsestr(read('METADATA'))
        wheel = parser.parsestr(read('WHEEL'))
        if not fields['Name'] or not fields['Version'] or not wheel['Wheel-Version'] or not read('RECORD'):
            raise ValueError('Missing wheel metadata')
        if not any(tag.endswith('-none-any') for tag in wheel.get_all('Tag', [])):
            raise ValueError('Only pure Python wheels are supported')
        entry = fields['Import-Name']
        if not entry and prefix + 'top_level.txt' in archive.namelist():
            entry = next(iter(read('top_level.txt').split()), '')
        return dict(name=fields['Name'].replace(';', '_'), version=fields['Version'],
                    description=fields.get('Summary', ''), author=fields.get('Author', ''),
                    entry=entry or fields['Name'].lower().replace('-', '_'))


def metadata(path):
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_size > MAX_PACKAGE_BYTES:
        raise ValueError('Expected a regular plug-in package of at most 64 MiB')
    if path.suffix.lower() == '.whl':
        return wheel_metadata(path)
    lines = path.read_text(encoding='utf-8-sig').splitlines()
    try:
        start = lines.index('# /// script') + 1
        end = lines.index('# ///', start)
    except ValueError as exc:
        raise ValueError('Missing PEP 723 script metadata') from exc
    block = lines[start:end]
    if any(line != '#' and not line.startswith('# ') for line in block):
        raise ValueError('Invalid PEP 723 script metadata')
    doc = tomllib.loads('\n'.join(line[2:] for line in block))
    fields = doc['tool']['orcaslicer']['plugin']
    if not isinstance(fields.get('name'), str) or not fields['name'].strip():
        raise ValueError('Missing plugin name')
    fields['name'] = fields['name'].replace(';', '_')
    info = {k: fields.get(k, '') for k in ('name', 'version', 'description', 'author', 'type')}
    info['dependencies'] = doc.get('dependencies', [])
    return info


def module(name):
    sys.modules[name] = obj = types.ModuleType(name)
    return obj


orca = module('orca')
orca.script = module('orca.script')
orca.slicing = module('orca.slicing')
for key, members in {
    'PluginType': 'PrinterConnection Pages Analysis Importer Exporter Visualization Script SlicingPipeline ResourceTexture Unknown',
    'PluginResult': 'Success Skipped RecoverableError FatalError',
    'LifecycleEvtCode': 'Ok Error Warn',
    'LifecycleEvent': (
        'NewProject ProjectOpened ProjectBeforeSave ProjectAfterSave ProjectClosed ProjectDirtyChanged '
        'SliceStarted SliceGeometryFinished GCodeExportStarted GCodeExportFinished SlicingJobComplete '
        'ObjectAdded ObjectDeleted ObjectTransformed ObjectChanged ObjectRenamed PlateCreated PlateDeleted '
        'PlateSelected PlateRenamed PresetSelected PresetSaved PrintStateChanged DeviceOnline DeviceOffline '
        'DeviceDiscovered DeviceSelected UploadStarted UploadFinished PrintJobStarted PrintJobFinished '
        'SendJobStarted SendJobFinished'),
}.items():
    group = enum.Enum(key, members, start=0)
    setattr(orca, key, group)
    vars(orca).update(group.__members__)

orca.slicing.Step = enum.Enum('Step', (
    'posSlice posPerimeters posEstimateCurledExtrusions posPrepareInfill posInfill posIroning '
    'posContouring posSupportMaterial posDetectOverhangsForLift posSimplifyPath psWipeTower '
    'psSkirtBrim psGCodePostProcess'), start=0)
vars(orca.slicing).update(orca.slicing.Step.__members__)
orca.slicing.unscale = lambda coord: coord * 1e-6


class ExecutionResult:
    def __init__(self, status=orca.Success, message='', data=''):
        self.status, self.message, self.data = status, message, data

    @staticmethod
    def success(message='', data=''):
        return ExecutionResult(orca.Success, message, data)

    @staticmethod
    def skipped(message=''):
        return ExecutionResult(orca.Skipped, message)

    @staticmethod
    def failure(status, message, data=''):
        return ExecutionResult(status, message, data)


class Capability:
    def on_load(self):
        pass

    def on_unload(self):
        pass

    def on_lifecycle_event(self, event, ctx):
        pass

    def has_config_ui(self):
        return False

    def get_default_config(self):
        return '{}'

    def _document(self):
        try:
            doc = json.loads(self._config.read_text(encoding='utf8'))
        except (FileNotFoundError, ValueError):
            return {'config': []}
        if not isinstance(doc, dict) or not isinstance(doc.get('config'), list):
            return {'config': []}
        return doc

    def _entry(self, doc):
        legacy = None
        for entry in doc['config']:
            if (isinstance(entry, dict) and entry.get('plugin_key') == self._key
                    and entry.get('capability') == self.get_name()):
                if entry.get('capability_type') == self._kind:
                    return entry
                if not entry.get('capability_type'):
                    legacy = entry
        return legacy

    def get_config(self):
        entry = self._entry(self._document()) or {}
        return json.dumps(entry.get('cap_config', {}))

    def get_config_version(self):
        entry = self._entry(self._document()) or {}
        return entry.get('plugin_version', '')

    def save_config(self, config):
        try:
            value = json.loads(config)
            check_json_depth(value)
            with self._config.with_suffix('.lock').open('a+b') as lock:
                lock.seek(0)
                if os.name == 'nt':
                    import msvcrt
                    msvcrt.locking(lock.fileno(), msvcrt.LK_LOCK, 1)
                else:
                    import fcntl
                    fcntl.flock(lock, fcntl.LOCK_EX)
                doc = self._document()
                entry = self._entry(doc)
                if entry is None:
                    entry = {}
                    doc['config'].append(entry)
                entry.update(plugin_key=self._key, capability=self.get_name(),
                             capability_type=self._kind, plugin_version=version, cap_config=value)
                tmp = tempfile.NamedTemporaryFile(dir=self._config.parent, delete=False, mode='w')
                try:
                    with tmp:
                        json.dump(doc, tmp, allow_nan=False)
                    os.replace(tmp.name, self._config)
                finally:
                    Path(tmp.name).unlink(missing_ok=True)
            return True
        except (OSError, ValueError):
            return False


class Script(Capability):
    def get_type(self):
        return orca.Script


class Pipeline(Capability):
    def get_type(self):
        return orca.SlicingPipeline


class Context(types.SimpleNamespace):
    def cancelled(self):
        return False

    def config_value(self, key):
        return self.config.get(key)


class Package:
    pass


orca.ExecutionResult = ExecutionResult
orca.PluginContext = types.SimpleNamespace
orca.LifecycleEventContext = types.SimpleNamespace
orca.base = Package
orca.PythonPluginBase = Capability
orca.script.ScriptPluginCapabilityBase = Script
orca.slicing.SlicingPipelineCapabilityBase = Pipeline
orca.slicing.SlicingPipelineContext = Context
packages, classes, loaded = [], [], {}
version = ''
materialized = {}


def plugin(cls):
    if not issubclass(cls, Package) or packages:
        raise ValueError('Expected one @orca.plugin package')
    packages.append(cls)
    return cls


orca.plugin = plugin
orca.register_capability = classes.append


def unload():
    errors = []
    while loaded:
        _, cap = loaded.popitem()
        try:
            cap.on_unload()
        except BaseException as exc:
            errors.append(str(exc))
    materialized.clear()
    if errors:
        raise RuntimeError(', '.join(errors))


def load(req):
    global version
    path = Path(req['path'])
    info = metadata(path)
    path = path.resolve()
    version = info['version']
    if path.suffix.lower() == '.whl':
        spec = zipimport.zipimporter(str(path)).find_spec(info['entry'])
        if spec is None:
            raise ImportError(info['entry'])
        sys.path.insert(0, str(path))
    else:
        spec = importlib.util.spec_from_file_location('_orca_package', path)
        sys.path.insert(0, str(path.parent))
    obj = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = obj
    spec.loader.exec_module(obj)
    if not packages:
        raise ValueError('Missing @orca.plugin')
    packages[0]().register_capabilities()
    result = {}
    for cls in classes:
        cap = cls()
        name = cap.get_name()
        if not isinstance(cap, (Script, Pipeline)) or not name or ';' in name or name in result:
            raise ValueError('Unsupported or duplicate capability ' + str(name))
        result[name] = cap.get_type().name
        cap._config = path.parent.parent / 'config.json'
        cap._key = req.get('key', path.parent.name)
        cap._kind = 'script' if isinstance(cap, Script) else 'slicing-pipeline'
        materialized[name] = cap
        if name not in req.get('disabled', []):
            toggle(name, True)
    if not result:
        raise ValueError('No capabilities')
    return result


def toggle(name, enabled):
    cap = materialized[name]
    if enabled and name not in loaded:
        loaded[name] = cap
        try:
            cap.on_load()
        except BaseException:
            loaded.pop(name)
            raise
    elif not enabled and name in loaded:
        cap.on_unload()
        loaded.pop(name)


def check_json_depth(value):
    stack = [(value, 0)]
    while stack:
        node, depth = stack.pop()
        if depth > 200:
            raise ValueError('JSON conversion exceeds maximum nesting depth')
        if isinstance(node, dict):
            stack.extend((item, depth + 1) for item in node.values())
        elif isinstance(node, (list, tuple)):
            stack.extend((item, depth + 1) for item in node)


def config(req):
    cap = materialized[req['name']]
    if req['op'] == 'get_config':
        return json.loads(cap.get_config())
    value = json.loads(cap.get_default_config()) if req['op'] == 'restore_config' else req['config']
    check_json_depth(value)
    if not cap.save_config(json.dumps(value, allow_nan=False)):
        raise ValueError('Failed to save capability settings')
    return value


def dispatch(req):
    op = req['op']
    if op == 'inspect':
        return metadata(Path(req['path']))
    if op == 'load':
        try:
            return load(req)
        except BaseException:
            unload()
            raise
    if op == 'unload':
        return unload()
    if op == 'toggle':
        return toggle(req['name'], req['enabled'])
    if op in ('get_config', 'save_config', 'restore_config'):
        return config(req)
    if op == 'event':
        ctx = orca.LifecycleEventContext(name=req.get('name', ''), code=orca.LifecycleEvtCode[req.get('code', 'Ok')],
            msg=req.get('msg', ''), id='', previous_name='', device_id='', job_id='', source=req.get('source', ''),
            index=req.get('index', -1), dirty=req.get('dirty', False))
        for cap in loaded.values():
            cap.on_lifecycle_event(orca.LifecycleEvent[req['event']], ctx)
        return None
    if op != 'execute':
        raise ValueError(op)
    cap = loaded[req['name']]
    if isinstance(cap, Pipeline):
        os.environ['SLIC3R_PP_OUTPUT_NAME'] = req['output_name']
        ctx = Context(orca_version=req['version'], step=orca.slicing.Step.psGCodePostProcess,
                      gcode_path=req['path'], output_name=req['output_name'], host='File',
                      print=None, object=None, config=req['config'])
        answer = cap.execute(ctx)
    else:
        ctx = orca.PluginContext(orca_version=req['version'])
        answer = cap.execute(ctx) if inspect.signature(cap.execute).parameters else cap.execute()
    return dict(status=answer.status.name, message=answer.message, data=answer.data)


if __name__ == '__main__':
    output, sys.stdout = sys.stdout, sys.stderr
    for line in sys.stdin:
        request = {}
        try:
            request = json.loads(line)
            result = dispatch(request)
            check_json_depth(result)
            reply = json.dumps({'result': result}, allow_nan=False)
        except BaseException as err:
            reply = json.dumps({'error': f'{type(err).__name__}: {err}'})
        print(reply, file=output, flush=True)
        if isinstance(request, dict) and request.get('op') == 'unload':
            break
