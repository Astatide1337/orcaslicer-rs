"""Extract desktop tables from the pinned source, or compare the checked-in copies."""
from pathlib import Path
import re
import sys

from layout import layout

gui = Path.home() / '.local/share/orcaslicer-rs/reference/src/slic3r/GUI'
out = Path('crates/gui/src')


def compare(name, rows):
    data = ''.join('\t'.join(row).rstrip() + '\n' for row in rows)
    path = out / (name + '.tsv')
    if '--write' in sys.argv:
        path.write_text(data)
    stored = path.read_text()
    if name == 'layout':
        if absent := set(data.splitlines()) - set(stored.splitlines()):
            sys.exit('Missing tab options: ' + ', '.join(sorted(absent)))
    if stored != data:
        sys.exit(f'{path} differs from reference')
    print(name, len(rows), 'matched')


source = (gui / 'Shortcuts.cpp').read_text()
keys = dict(re.findall(r'constexpr KeyChord (\w+)\{ (.*?) \};', source))
rows = []
for line in source.splitlines():
    if not re.match(r'    (SHORTCUT|STEPPING|REPEATING)\(', line):
        continue
    key, name, contexts, chord = re.search(r'"(\w+)",\s+L\("(.*?)"\),\s+([^,]+),\s+(.*)\),', line).groups()
    chord = keys.get(chord, chord.strip('{} '))
    button, _, modifiers = chord.partition(', ')
    parts = modifiers.title().split('_') if modifiers else []
    rows.append((key, name, contexts, '+'.join(parts + [button.strip("'").removeprefix('WXK_')])))
compare('shortcuts', rows)
tabs = re.findall(r'_L\("([^"]+)"\), "(tab_\w+_active)"', (gui / 'MainFrame.cpp').read_text())
compare('tabs', list(dict.fromkeys(tabs)))

factory = (gui / 'GUI_Factories.cpp').read_text()
object_fields = []
for scope in ('PART', 'OBJECT'):
    block = factory.split(f'SettingsFactory::{scope}_CATEGORY_SETTINGS', 1)[1].split(';', 1)[0]
    block = re.sub(r'//[^\n]*', '', block)
    categories = list(re.finditer(r'\{\s*L\("([^"]+)"\)', block))
    for current, after in zip(categories, categories[1:] + [None]):
        body = block[current.end():after.start() if after else len(block)]
        fields = re.findall(r'\{\s*"([^"]+)"\s*,\s*(?:""|L\("([^"]+)"\))\s*,\s*(\d+)\s*\}', body)
        object_fields.extend((scope, current[1], key, priority, label) for key, label, priority in fields)
compare('object_table', object_fields)

# Compile the non-wx Camera methods verbatim. The viewport supplies min_zoom.
import subprocess
import tempfile
header = (gui / 'Camera.hpp').read_text()
source = (gui / 'Camera.cpp').read_text()
unit = """
#include <algorithm>
#include <iostream>
#include <iomanip>
struct Camera {
    double m_zoom, minimum;
    double min_zoom() const { return minimum; }
    static double ZoomUnit;
    void set_zoom(double);
""" + '\n'.join(line for line in header.splitlines() if 'void update_zoom(' in line or 'double max_zoom()' in line) + """
};
""" + re.search(r'double Camera::ZoomUnit = .*?;', source)[0] + '\n' + re.search(r'void Camera::set_zoom\(.*?\n}', source, re.S)[0] + """
int main() {
    std::cout << std::setprecision(17);
    for (double scale : {0.5, 1., 42., 200., 250.})
        for (int step = -8; step <= 8; ++step) {
            Camera camera{scale, 0.5};
            camera.update_zoom(step);
            std::cout << scale << "\\t" << step << "\\t" << camera.m_zoom << "\\n";
        }
}
"""
with tempfile.TemporaryDirectory() as temp:
    binary = Path(temp) / 'camera'
    subprocess.run(['c++', '-std=c++17', '-x', 'c++', '-', '-o', binary], input=unit, text=True, check=True)
    compare('zoom', [line.split('\t') for line in subprocess.check_output([binary], text=True).splitlines()])

compare('layout', layout(gui))

# Match each reported processing milestone to its source percentage and message.
engine = gui.parents[1] / 'libslic3r'
cpp = '\n'.join((engine / name).read_text() for name in ('PrintObject.cpp', 'PrintObjectSlice.cpp', 'Print.cpp'))
stages = set(re.findall(r'set_status\((\d+), L\("([^"]+)"\)', cpp))
stages.update((percent, text) for text, percent in re.findall(
    r'message = L\("(Generating G-code)"\);\s*this->set_status\((\d+), message\)', cpp))
stages.update(re.findall(r'SlicingStatus slicing_status\{(\d+), "([^"]+)"\}', (gui.parents[1] / 'OrcaSlicer.cpp').read_text()))
rust = Path('crates/export/src/plate.rs').read_text() + Path('crates/cli/src/slice.rs').read_text()
reported = set(re.findall(r'progress\((\d+), "([^"]+)"\)', rust))
if not reported or reported - stages:
    sys.exit(f'unmatched processing milestones: {reported - stages}')
print(len(reported), 'processing milestones matched')
viewer = (gui / 'GCodeViewer.cpp').read_text()
labels = dict(re.findall(r'view_type == libvgcode::EViewType::(\w+)\)\s+return _u8L\("([^"]+)"\)', viewer))
menu = viewer.split('void GCodeViewer::update_by_mode', 1)[1].split('for (int i', 1)[0]
order = re.findall(r'^    view_type_items.push_back\(libvgcode::EViewType::(\w+)\);', menu, re.M)
widget = Path('crates/gcode-viewer/src/widget.rs').read_text()
actual = re.findall(r'\(View::(\w+), "([^"]+)"\)', widget)
if not order or actual != [(key, labels[key]) for key in order]:
    sys.exit('Preview view labels or order differ')
default = re.search(r'multi_material \? libvgcode::EViewType::(\w+) : libvgcode::EViewType::(\w+)', viewer)
if not default or not re.search(r'if multi\s*\{\s*View::%s\s*\} else \{\s*View::%s' % default.groups(),
                                (out / 'preview.rs').read_text()):
    sys.exit('Automatic preview modes differ')
slider = (gui / 'IMSlider.cpp').read_text().split('void IMSlider::render_add_menu()', 1)[1]
commands = re.findall(r'menu_item_with_icon\(_u8L\("([^"]+)"', slider.split('void IMSlider::render_edit_menu', 1)[0])
positions = [widget.index('"' + name + '"', widget.index('let mut menu =')) for name in commands]
if not positions or positions != sorted(positions):
    sys.exit('Layer command order differs')
print(len(order), 'view labels in order, automatic defaults and', len(commands), 'layer commands matched')

hosts = (gui / 'PrintHostDialogs.cpp').read_text()
send = (out / 'send.rs').read_text()
columns = re.findall(r'(?:append_text_column|AppendProgressColumn)\((?:_L_CONTEXT\(L_CONTEXT|_L)\("([^"]+)"',
                     hosts.split('// Note: Keep these in sync with Column', 1)[1].split('//append_text_column', 1)[0])
if not columns or columns != re.findall(r'"([^"]+)"', send.split('for label in [', 1)[1].split(']', 1)[0]):
    sys.exit('Print queue column order differs')
states = re.findall(r'case ST_\w+:\s+job_list->SetValue\(_L\("([^"]+)"', hosts)
if not states or any(f'"{state}"' not in send for state in states):
    sys.exit('Print queue status differs')
print(len(columns), 'print queue columns in order and', len(states), 'status labels matched')

frame = (gui / 'MainFrame.cpp').read_text()
calib = (out / 'calibration.rs').read_text()
cpp = (gui / 'calib_dlg.cpp').read_text()
menu = frame.split('append_menu_item(m_topbar->GetCalibMenu(), wxID_ANY, _L("Temperature")', 1)
if len(menu) != 2:
    sys.exit('Missing calibration menu')
entries = re.findall(r'append_menu_item\(\s*(?:m_topbar->GetCalibMenu\(\)|input_shaping_menu), wxID_ANY, _L\("([^"]+)"',
                     frame[frame.index('append_menu_item(m_topbar->GetCalibMenu(), wxID_ANY, _L("Temperature")'):].split('#else', 1)[0])
actual = re.findall(r'item\(ui, "([^"]+)"', calib) + re.findall(r'ui.button\((?:cat\.tr\()?"(Calibration Guide)"', calib)
if not entries or entries != actual:
    sys.exit(f'Calibration menu differs: {entries} / {actual}')
passes = re.findall(r'_L\("([^"]+)"\)', next(l for l in cpp.splitlines() if 'Pass 1 (Coarse)' in l))
options = [re.findall(part, re.search(r'let ' + name + r' = \[([^]]+)\]', calib)[1])
           for name, part in [('passes', r'Pass::(\w+)'), ('names', r'"([^"]+)"')]]
options = list(zip(*options, strict=True))
default = int(re.search(r'm_rbType->SetSelection\((\d+)\)', cpp.split('// FlowRateCalibrationDialog', 1)[1])[1])
if passes != [name for _, name in options] or f'pass: Pass::{options[default][0]}' not in calib:
    sys.exit('Flow ratio pass order or default differs')
reset = cpp.split('void PA_Calibration_Dlg::reset_params()', 1)[1].split('void PA_Calibration_Dlg::on_start', 1)[0]
values = [float(x) for x in re.findall(r'FromDouble\(([\d.]+)\)', reset)]
defaults = Path('crates/calibration/src/dialog.rs').read_text()
for mode, offsets in [('PressurePattern if bowden', (0, 7, 8)), ('PressurePattern', (0, 3, 4)),
                      ('PressureTower | PressureLine if bowden', (0, 7, 9)), ('PressureTower | PressureLine', (0, 5, 6))]:
    found = re.search(re.escape(mode) + r' => \(([^)]+)\)', defaults)
    if not found or [float(x) for x in found[1].split(',')] != [values[i] for i in offsets]:
        sys.exit(f'{mode} defaults differ')
print(len(entries), 'calibration actions in order, flow passes/default and pressure advance defaults matched')

# GCodeViewer.hpp scales IMSlider's dimensions before the canvas DPI factor.
rail = Path('crates/gcode-viewer/src/widget/slider.rs').read_text()
im = (gui / 'IMSlider.cpp').read_text()
hpp = (gui / 'GCodeViewer.hpp').read_text()
canvas = (gui / 'GLCanvas3D.cpp').read_text()
preview = (out / 'preview.rs').read_text()


def scalar(text, pattern):
    return float(re.search(pattern + r'([\d.]+)', text)[1])


for key in ['VERTICAL_SLIDER_WINDOW_WIDTH', 'HORIZONTAL_SLIDER_WINDOW_HEIGHT', 'GROOVE_WIDTH']:
    if scalar(im, key + r'\s*= ') != scalar(rail, key + r': f32 = '):
        sys.exit(f'Slider dimension differs: {key}')
if scalar(hpp, r'GCODE_VIEWER_SLIDER_SCALE = ') != scalar(rail, r'const SCALE: f32 = '):
    sys.exit('Slider scale differs')
if scalar(im, r'handle_radius\s*= ') != scalar(rail, r'HANDLE_RADIUS: f32 = '):
    sys.exit('Thumb radius differs')
brand = re.search(r'BRAND_COLOR\s*= IM_COL32\((\d+, \d+, \d+),', im)[1]
if f'BRAND_COLOR: Color32 = Color32::from_rgb({brand})' not in rail:
    sys.exit('Slider colour differs')
# The window keeps the pair of canvas colours in its theme; both views have to fill with it.
colours = []
for key in ['DEFAULT_BG_LIGHT_COLOR', 'DEFAULT_BG_LIGHT_COLOR_DARK']:
    rgb = re.search(key + r'\s*= \{ ([\d.]+)f, ([\d.]+)f, ([\d.]+)f', canvas).groups()
    colours.append('0x' + ''.join(f'{round(255 * float(v)):02X}' for v in rgb))
if f'canvas: pick({colours[0]}, {colours[1]}),' not in (out / 'look.rs').read_text():
    sys.exit(f'Canvas colours differ: {colours}')
for view in [preview, (out / 'viewport.rs').read_text()]:
    if 'Look::of(ui).canvas' not in view:
        sys.exit('A view does not fill with the canvas colour')
if not all(f'set_uniform("{end}_color", bottom_color)' in canvas for end in ['top', 'bottom']):
    sys.exit('Canvas gradient changed')
cpp_views = re.findall(r'\{ "(\w+)",\s+libvgcode::EViewType::(\w+) \}', viewer)
names = re.findall(r'\(View::(\w+), "(\w+)"\)', preview)
if not cpp_views or cpp_views != [(key, view) for view, key in names]:
    sys.exit('Saved preview view types differ')
print('Slider dimensions, scale, thumb radius, brand, both canvas colours and', len(names), 'saved view names matched')

project = (gui / 'Project.cpp').read_text()
details = (out / 'pages/project.rs').read_text()
pages = (out / 'pages.rs').read_text()
for name, key in [('FOLDERS', 's_default_folders'), ('LICENSES', 'license_list')]:
    source = project.split(key + ' = {', 1)[1].split('};', 1)[0]
    expected = re.findall(r'"([^"]+)"', re.sub(r'//.*', '', source))
    actual = re.findall(r'"([^"]+)"', details.split('const ' + name, 1)[1].split('];', 1)[0])
    if not expected or actual != expected:
        sys.exit(f'{name} differ: {expected} / {actual}')
tabs = re.findall(r'm_tabpanel->AddPage\(\w+, _L\("([^"]+)"', (gui / 'MultiMachinePage.cpp').read_text())
if not tabs or str(tabs).replace("'", '"') not in pages:
    sys.exit('Multi-device tab order differs')
home = (gui.parents[2] / 'resources/web/homepage/index.html').read_text()
for label in ['Recent', 'OrcaCloud', 'Wiki', 'New Project', 'Open Project', 'Recently opened', 'Clear all',
              'Remove', 'Open Containing Folder']:
    if f'>{label}<' not in home or f'"{label}"' not in pages:
        sys.exit(f'Homepage differs: {label}')
print('Project folders and licences, Multi-device order and Home labels matched')

notifications = (out / 'notifications.rs').read_text()
manager = (gui / 'NotificationManager.hpp').read_text()
source = (gui / 'NotificationManager.cpp').read_text()
levels = re.findall(r'(?m)^\s*(\w+)NotificationLevel\b', manager.split('enum class NotificationLevel', 1)[1].split('};', 1)[0])
found = re.findall(r'^    (\w+),$', notifications.split('enum Level {', 1)[1].split('}', 1)[0], re.M)
if not levels or levels != found:
    sys.exit(f'Notification priority differs: {levels} / {found}')
for name, seconds in re.findall(r'case NotificationLevel::(\w+)NotificationLevel:\s+return (\d+);', manager):
    if f'Self::{name} => {seconds},' not in notifications:
        sys.exit(f'Notification duration differs: {name}')
slicing = (gui / 'SlicingProgressNotification.cpp').read_text().split('SlicingProgressNotification::get_duration()')[1]
ended = set(re.findall(r'SP_(?:CANCELLED|COMPLETED)\)\s+return (\d+);', slicing.split('\n}')[0]))
if len(ended) != 1 or f'const SLICED_SECONDS: u32 = {ended.pop()};' not in notifications:
    sys.exit('Finished slice duration differs')
for label in ['Warning:', 'Serious warning:', 'Error:', 'Jump to', 'Exported successfully', 'Open Folder.']:
    if f'_u8L("{label}")' not in source or label not in notifications:
        sys.exit(f'Notification label differs: {label}')
if scalar(source, r'FADING_OUT_DURATION = ') != scalar(notifications, r'age - duration\) / '):
    sys.exit('Notification fade time differs')
print(len(levels), 'notification levels in order, standard durations, fade and actions matched')

monitor = (gui / 'Monitor.cpp').read_text()
status = (gui / 'StatusPanel.cpp').read_text()
device = (out / 'device.rs').read_text() + (out / 'release_dialogs.rs').read_text()
mapping = (out / 'device/mapping.rs').read_text()
select = (gui / 'SelectMachine.cpp').read_text()
for file, labels in [(monitor, ['Status', 'Assistant(HMS)']),
                     (status, ['Pause', 'Resume', 'Stop', 'Are you sure you want to stop this print?'])]:
    for label in labels:
        if f'"{label}"' not in file or f'"{label}"' not in device:
            sys.exit(f'Device label differs: {label}')
start = re.search(r'#define START_SEQ_ID\s+(\d+)', (gui / 'DeviceManager.hpp').read_text())[1]
if f'sequence: {start},' not in device:
    sys.exit('Initial LAN command number differs')
for key in ['ams_id', 'slot_id', 'ams', 'filamentType', 'filamentId', 'sourceColor', 'targetColor']:
    if f'["{key}"]' not in select or f'"{key}"' not in mapping:
        sys.exit(f'AMS mapping field differs: {key}')
print('Device tabs, actions, initial command number and seven AMS field names matched')
# Check camera/handle constants at their original call sites.
move = (gui / 'Gizmos/GLGizmoMove.cpp').read_text()
viewport = (out / 'viewport.rs').read_text()
cpp_margin = float(re.search(r'DefaultCameraZoomToPlateMarginFactor = ([0-9.]+);', canvas)[1])
camera = (out / 'camera.rs').read_text()
if 'self.fit_box(size, span, BOX_FIT_MARGIN)' not in camera:
    sys.exit('The plates are not fitted with the box margin')
rs_margin = float(re.search(r'const BOX_FIT_MARGIN: f32 = ([0-9.]+);', camera)[1])
cpp_gap = float(re.search(r'space_size\s*=\s*([0-9.]+)f\s*\*\s*INV_ZOOM', move)[1])
rs_gap = float(re.search(r'Grip::Move\(k\), .*\+ ([0-9.]+) / zoom\)', (out / 'manipulation/tools.rs').read_text())[1])
if (cpp_margin, cpp_gap) != (rs_margin, rs_gap):
    sys.exit('Prepare camera margin or move handle spacing differs')
print('Plate zoom margin and move handle spacing matched')

factory = (gui / 'GUI_Factories.cpp').read_text()
tree = (out / 'tree.rs').read_text()
shapes = re.findall(r'load_generic_subobject\(L\("(.*?)"\)', factory)
kinds = re.findall(r'L\("(Add [^"]+)"\),\s*"menu_(?:add_part|add_negative|add_modifier|support_blocker|support_enforcer)"', factory)
for label, cpp in [('SHAPES', shapes), ('KINDS', kinds)]:
    decl = tree.split('const ' + label + ':')[1].split('=', 1)[1].split(';', 1)[0]
    rust = re.findall(r'"([^"]+)"', decl)
    if not cpp or cpp != rust:
        sys.exit(f'{label}: {cpp} != {rust}')
    print(label, len(cpp), 'matched')
widget = Path('crates/gcode-viewer/src/widget.rs').read_text()
viewer = (gui / 'GCodeViewer.cpp').read_text()
# The legend names the six view options it draws itself and the three events after the moves.
legend = Path('crates/gcode-viewer/src/widget/legend.rs').read_text()
names = re.findall(r'"([^"]+)"', legend.split('const OPTION_NAMES')[1].split('= [', 1)[1].split('];', 1)[0])
labels = set(re.findall(r'append_option_item_with_type\(type, [^\n]*?_u8L\("([^"]+)"\)', viewer))
for kind in ('ColorChange', 'PausePrint', 'CustomGCode'):
    labels.add(re.search(r'EMoveType::' + kind + r':\s+\{ return _u8L\("([^"]+)"\);', viewer)[1])
if len(labels) != 9 or len(names) != 9 or set(names) != labels:
    sys.exit(f'Option names differ: {sorted(names)} / {sorted(labels)}')
for name in ('im_gcode_pause', 'im_gcode_custom', 'im_slider_delete'):
    if f'/{name}.svg' not in im or f'"{name}"' not in preview:
        sys.exit(f'Tick resource differs for {name}')
for name in ('tick_box', 'tick_offset', 'icon_size'):
    a, b = re.search(name + r'\s*= ImVec2\((\d+)\.0f, (\d+)\.0f\)', im).groups()
    if f'vec2({a}., {b}.)' not in widget and not all(f'side * {x}.' in widget for x in (a, b)):
        sys.exit(f'Tick dimensions differ for {name}')
print('Nine option texts, tick icons and dimensions matched')

grid = (gui / 'GUI_ObjectTable.cpp').read_text().split('void ObjectGridTable::init_cols(')[1].split('\n}')[0]
grid = re.sub(r'/\*.*?\*/|//[^\n]*', '', grid, flags=re.S)
cpp_columns = [key for key in re.findall(r'new ObjectGridCol\(\w+,\s*"([^"]+)"', grid)
               if not key.endswith('_reset')]
summary = (out / 'parameters.rs').read_text().split('const SUMMARY:')[1].split('=', 1)[1].split(';', 1)[0]
rust_columns = re.findall(r'"([^"]+)"', summary)
if not cpp_columns or cpp_columns != rust_columns:
    sys.exit(f'Parameter table: {cpp_columns} != {rust_columns}')
print(len(cpp_columns), 'object table data columns matched')
dialogs = ''.join((out / f).read_text() for f in ['preset_dialogs.rs', 'preset_dialogs/filament.rs', 'profiles.rs', 'compare.rs'])
for unit, labels in {
    'CreatePresetsDialog': ['Create Printer/Nozzle', 'Create Filament', 'Create Printer',
                            'Create Nozzle for Existing Printer', 'Nozzle Diameter', 'Printable Space',
                            'Create Based on Current Filament', 'Create Based on Current Printer',
                            'Vendor', 'Type', 'Serial', 'Filament serial missing; please input serial.'],
    'FilamentPickerDialog': ['Select Filament', 'Custom Color'],
    'SyncAmsInfoDialog': ['Synchronize AMS Filament Information', 'Mapping', 'Overwriting'],
    'UnsavedChangesDialog': ['Compare presets', 'Transfer values from left to right', 'Transfer', 'Save'],
}.items():
    source = (gui / (unit + '.cpp')).read_text()
    for label in labels:
        if f'"{label}"' not in source or f'"{label}"' not in dialogs:
            sys.exit(f'{unit} label differs: {label}')
    print(unit, len(labels), 'preset labels matched')
menu = (out / 'files.rs').read_text()
source = (gui / 'MainFrame.cpp').read_text()
for label in ['Import Configs', 'Export Preset Bundle']:
    if f'_L("{label}") + dots' not in source or f'"{label}..."' not in menu:
        sys.exit(f'MainFrame label differs: {label}')
print('MainFrame 2 preset labels matched')
archive = (gui / 'ExportPresetBundleDialog.cpp').read_text()
host_fields = re.findall(r'config.erase\("([^"]+)"\)', archive)
secure = Path('crates/presets/src/bundle.rs').read_text().split('fn remove_host_settings', 1)[1].split('fn full_config_secure', 1)[0]
if not host_fields or host_fields != re.findall(r'"([^"]+)"', secure):
    sys.exit('Printer bundle host redaction fields differ')
print(len(host_fields), 'host fields matched')

ams = (out / 'device/ams.rs').read_text()
materials = (gui / 'AMSMaterialsSetting.cpp').read_text()
palette = re.findall(r'm_def_colors.push_back\(wxColour\("(#[a-fA-F0-9]+)"', materials)
if not palette or palette != re.findall(r'"(#[a-fA-F0-9]+)"', ams):
    sys.exit('AMS palette or order differs')
for limit in ['MIN_TEMP', 'MAX_TEMP']:
    value = re.search(r'#define FILAMENT_' + limit + r'\s+(\d+)', materials)[1]
    if f'const {limit}: i32 = {value};' not in ams:
        sys.exit(f'AMS {limit} differs')
w, h = re.search(r'AMS_CAN_LIB_SIZE wxSize\(FromDIP\((\d+)\), FromDIP\((\d+)\)',
                 (gui / 'Widgets/AMSItem.hpp').read_text()).groups()
if f'CARD: Vec2 = vec2({w}., {h}.);' not in ams:
    sys.exit('AMS slot size differs')
for source, labels in [(materials, ['Confirm', 'Reset', 'Filament', 'Are you sure you want to clear the filament information?']),
                       ((gui / 'Widgets/AMSControl.cpp').read_text(), ['Load', 'Unload'])]:
    for label in labels:
        if f'"{label}"' not in source or f'"{label}"' not in ams:
            sys.exit(f'AMS label differs: {label}')
print(len(palette), 'AMS colors, limits, slot size and labels matched')

controls = (out / 'device/controls.rs').read_text() + (out / 'device/motion.rs').read_text()
status = (gui / 'StatusPanel.cpp').read_text()
speeds = re.findall(r'step->AppendItem\(_L(?:_CONTEXT)?\("([^"]+)"', status)
if not speeds or speeds != re.findall(r'"([^"]+)"', controls.split('const SPEEDS', 1)[1].split('=', 1)[1].split(';', 1)[0]):
    sys.exit('Print speed choices differ')
threshold = re.search(r'TEMP_THRESHOLD_ALLOW_E_CTRL (\d+)\.0f', status)[1]
if f'MIN_EXTRUDE: f32 = {threshold}.;' not in controls:
    sys.exit('Extrusion threshold differs')
for unit, labels in [('uiAmsHumidityPopup', ['Current AMS humidity', 'Humidity', 'Temperature', 'Left Time']),
                     ('wgtDeviceNozzleRack', ['Induction Hotend Rack', 'Hotends Info', 'Read All'])]:
    source = (gui / 'DeviceTab' / (unit + '.cpp')).read_text()
    for label in labels:
        if f'"{label}"' not in source or f'"{label}"' not in controls:
            sys.exit(f'{unit} label differs: {label}')
print(len(speeds), 'speeds, extrusion threshold and 7 hardware labels matched')

wizard = (out / 'device/wizard.rs').read_text()
for unit, labels in [('CalibrationWizardPage', ['Flow Dynamics Calibration', 'Flow Rate Calibration',
                                                'Manual Calibration', 'Auto-Calibration', 'Start Calibration', 'Manage Result']),
                     ('CaliHistoryDialog', ['Flow Dynamics Calibration Result', 'Nozzle Diameter',
                                            'No History Result', 'Factor K', 'Name', 'Filament'])]:
    source = (gui / (unit + '.cpp')).read_text()
    for label in labels:
        if f'"{label}"' not in source or f'"{label}"' not in wizard:
            sys.exit(f'{unit} label differs: {label}')
    print(unit, len(labels), 'labels matched')

fleet = (out / 'device/multi.rs').read_text()
for unit, labels in [('MultiMachineManagerPage', ['Device Name', 'Task Name', 'Device Status', 'Actions']),
                     ('MultiTaskManagerPage', ['Task Name', 'Device Name', 'Task Status', 'Sent Time', 'Cancel', 'Resume', 'Stop']),
                     ('SendMultiMachinePage', ['Select Printers', 'Send to Multi-device', 'Wait'])]:
    source = (gui / (unit + '.cpp')).read_text()
    for label in labels:
        if f'"{label}"' not in source or f'"{label}"' not in fleet:
            sys.exit(f'{unit} label differs: {label}')
    print(unit, len(labels), 'labels matched')
for setting, field in [('sending_interval', 'minutes'), ('max_send', 'batch')]:
    default = re.search(r'set\("' + setting + r'", "(\d+)"\)', source)[1]
    if f'{field}: {default},' not in fleet:
        sys.exit(f'{setting} default differs')

media = (out / 'device/media.rs').read_text()
for unit, labels in [('MediaFilePanel', ['Timelapse', 'Video', 'Model', 'Delete', 'Download', 'Year', 'Month', 'All Files', 'Select All', 'Delete files']),
                     ('MediaPlayCtrl', ['Playing...', 'LAN Connection Failed (Failed to start liveview)'])]:
    source = (gui / (unit + '.cpp')).read_text()
    for label in labels:
        if f'"{label}"' not in source or f'"{label}"' not in media:
            sys.exit(f'{unit} differs: {label}')
protocol = (gui / 'Printer/PrinterFileSystem.h').read_text()
for command in ['LIST_INFO', 'FILE_DEL', 'FILE_DOWNLOAD', 'TASK_CANCEL']:
    code = int(re.search(r'\b' + command + r'\s*=\s*(0x\w+)', protocol)[1], 16)
    if not re.search(r'self\.send\(\s*agent,\s*' + str(code) + ',', media):
        sys.exit(f'Media packet code differs: {command}')
print('12 media labels and 4 command codes matched')
