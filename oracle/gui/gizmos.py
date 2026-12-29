"""Extract ordered gizmo names, shortcut keys and icons, and check the source defaults."""
from pathlib import Path
import re
import sys

gui = Path.home() / '.local/share/orcaslicer-rs/reference/src/slic3r/GUI'
src = gui / 'Gizmos'
out = Path('crates/gui/src/gizmo')
keys = {name:(ident, key) for name, ident, key in re.findall(
    r'SHORTCUT\((Gizmo\w+),\s+"([^"]+)",.*?PLATER,\s+\{ \'(.)\' \}', (gui / 'Shortcuts.cpp').read_text())}
rows = []
for ctor, args in re.findall(r'^    m_gizmos.emplace_back\(new GLGizmo(\w+)\((.*)\)\);', (src/'GLGizmosManager.cpp').read_text(), re.M):
    name = ctor.removesuffix('3D')
    source = (src/f'GLGizmo{name}.cpp').read_text()
    get = source.split('::on_get_name() const',1)[1]
    label = re.search(r'_u8L(?:_CONTEXT)?\("([^"]+)"',get)[1]
    icons = re.findall(r'"([^"]+)\.svg"',args)
    shortcut = re.search(r'm_shortcut\s*=\s*Shortcut::(\w+)',source)
    ident,key = keys[shortcut[1]] if shortcut else (name.lower(),'')
    rows.append((ident,label,icons[-1] if icons else '-',key))
path = out/'tools.tsv'
text = ''.join('\t'.join(row).rstrip()+'\n' for row in rows)
if '--write' in sys.argv:
    path.write_text(text)
if path.read_text()!=text:
    sys.exit(f'{path} differs from GLGizmosManager')
print(len(rows),'gizmo entries matched')

# Check the values used by the Rust window against header initializers and
# render-time limits. Keep the extracted text independent of the Rust defaults.
cut = (src/'GLGizmoCut.hpp').read_text()
simplify = (src/'GLGizmoSimplify.hpp').read_text()
boolean = (src/'GLGizmoMeshBoolean.hpp').read_text()
panel = (src/'GLGizmoSimplify.cpp').read_text()
def initial(source, field):
    value = re.search(r'\b'+field+r'\s*(?:\{|=)\s*([\w.]+)',source)[1]
    return value if value in ('true','false') else str(float(value.rstrip('f')))
values = [(name,initial(cut,'m_'+name)) for name in (
    'keep_upper','keep_lower','keep_as_parts','place_on_cut_upper','place_on_cut_lower',
    'rotate_upper','rotate_lower','groove_count','groove_gap','connector_size',
    'connector_depth_ratio','connector_depth_ratio_tolerance','connector_size_tolerance')]
values += [(name,initial(simplify,name)) for name in ('use_count','decimate_ratio','max_error')]
values += [(name,initial(boolean,'m_'+name)) for name in ('diff_delete_input','inter_delete_input')]
values.append(('reduction',initial(panel,'reduction')))
for i,v in re.findall(r'case (\d): m_configuration.max_error = ([\de.\-]+)f;',panel):
    values.append(('detail'+i,str(float(v))))
for name,low,high in re.findall(r'render_groove_(?:int|angle)_input\(m_labels_map\["([^"]+)"\].*?, ([\d.f]+), ([\d.f]+)\);',(src/'GLGizmoCut.cpp').read_text()):
    values.append((name,low.rstrip('f.')+'..'+high.rstrip('f.')))
path = out/'defaults.tsv'
text = ''.join(f'{name}\t{v}\n' for name,v in values)
if '--write' in sys.argv:
    path.write_text(text)
if path.read_text()!=text:
    sys.exit(f'{path} differs from the reference controls')

rules = {
    'Move':['!m_parent.get_selection().is_empty()'],
    'Rotate':['!m_parent.get_selection().is_empty()', '!selection.is_wipe_tower()'],
    'Scale':['!selection.is_empty()', '!selection.is_wipe_tower()'],
    'Flatten':['is_single_full_instance()'],
    'Cut':['is_single_full_instance()', 'CutConnectorType::Dowel','!m_parent.is_layers_editing_enabled()'],
    'Simplify':['is_single_full_object()', 'is_single_volume()'],
    'MeshBoolean':['is_single_full_instance()', 'get_volume_idxs().size() > 1'],
    'Measure':['return selection.volumes_count() > 0;'],
    'Assembly':['selection_volumes_count = 2;', 'return selection.volumes_count() >= selection_volumes_count;'],
}
for name,parts in rules.items():
    code = (src/f'GLGizmo{name}.cpp').read_text().split('::on_is_activable() const',1)[1].split('\n}',1)[0]
    for part in parts:
        if part not in code:
            sys.exit(f'{name} activation condition changed: {part}')
print(len(values),'control values and',len(rules),'activation predicates matched')

painter = (src/'GLGizmoPainterBase.hpp').read_text()
rust = (out.parent/'painting.rs').read_text()
for key, field in [('m_cursor_radius','radius'), ('m_smart_fill_angle','angle'), ('m_triangle_splitting_enabled','split')]:
    value = re.search(r'^            '+field+r': ([\w.]+),',rust,re.M)[1]
    if initial(painter,key) != (value if value in ('true','false') else str(float(value))):
        sys.exit(f'{key} differs from Rust')
for name in ['SmartFillAngle','CursorRadius']:
    lo,hi = [initial(painter,name+bound) for bound in ('Min','Max')]
    if f'{lo}..={hi.rstrip("0")}' not in rust:
        sys.exit(f'{name} range differs from Rust')
if 'wxGetApp().filaments_cnt() > 1' not in (src/'GLGizmoMmuSegmentation.cpp').read_text():
    sys.exit('Color Painting activation changed')
print('Brush radius, smart fill angle, splitting and color selection checked')

clipper = (src/'GLGizmosCommon.cpp').read_text()
canvas = (gui/'GLCanvas3D.cpp').read_text()
for token in ('mo->instance_bounding_box(active_inst).radius()', 'm_clp_ratio * 2 * m_active_inst_bb_radius',
              'render_cut({ 0.25f, 0.25f, 0.25f, 1.0f }'):
    if token not in clipper:
        sys.exit(f'ObjectClipper changed: {token}')
if 'normal = -wxGetApp().plater()->get_camera().get_dir_forward()' not in canvas:
    sys.exit('Section camera orientation changed')
print('Section radius, ratio, cap colour and camera direction checked')

texture_header = (gui.parent.parent/'libslic3r/TextureDisplacement.hpp').read_text()
if 'TEXTURE_DISPLACEMENT_MAX_LAYERS = 8;' not in texture_header:
    sys.exit('Texture layer limit changed')
print('Eight displacement mask slots checked')

ears = (src/'GLGizmoBrimEars.cpp').read_text()
drag = ears.split('void GLGizmoBrimEars::on_dragging(',1)[1].split('\n}',1)[0]
if re.findall(r'brim_point.pos\[(\d)\] = pos_and_normal.first.([xy])\(\)',drag) != [('0','x'),('1','y')] or 'world_pos[2]     = -0.0001;' not in ears:
    sys.exit('Brim ear drag coordinates changed')
print('Brim ear local XY and placement height checked')
if 'm_worker = std::thread(' not in panel or 'stop_worker_thread_request();' not in panel:
    sys.exit('Simplify worker model changed')
print('Simplify worker launch and cancellation checked')
measure = (src/'GLGizmoMeasure.cpp').read_text()
volume = (gui/'3DScene.cpp').read_text()
if ('abs(m_parent.get_explosion_ratio() - 1.0f) < 1e-2 && selection.volumes_count() > 0' not in measure
        or 'm.translate(ofs2ass + volofs2obj)' not in volume
        or '##ratio_slider", &m_explosion_ratio, 1.0f, 3.0f' not in canvas):
    sys.exit("Assembly view controls or volume translation changed")
print('Assembly ratio, measurement activation and local translation checked')
texture = (src/'GLGizmoTextureDisplacement.cpp').read_text()
job = (gui/'Jobs/TextureDisplacementBakeJob.cpp').read_text()
if ('m_imgui->disabled_begin(!has_color)' not in texture
        or 'bbl_checkbox(_L("Colors"), color_enabled)' not in texture
        or 'if (is_mixed == nullptr || i >= is_mixed->values.size() || !is_mixed->values[i])' not in texture
        or 'selector.set_facet(int(t), EnforcerBlockerType(filament_of[entry - 1] + 1))' not in job):
    sys.exit("Texture color availability, physical palette or face assignment changed")
print('Texture color availability, physical palette and one-based mask assignment checked')
cut_source = (src/'GLGizmoCut.cpp').read_text()
for action in ('m_rotation_m * rotation_transform(PI * Vec3d::UnitX())', 'm_part_selection.turn_over_selection()',
               'part.selected = !part.selected', 'set_center(m_bb_center)', '_L("Flip cut plane")',
               '_u8L("Reset cutting plane")', 'tbb.max.z() > -limit_val && tbb.min.z() < limit_val'):
    if action not in cut_source:
        sys.exit(f"Cut plane action changed {action}")
print('Cut plane flip, reset and movement limits checked')
emboss = (src/'GLGizmoEmboss.cpp').read_text()
for control in ('tr.alignment = _u8L("Alignment")', 'tr.char_gap = _u8L("Char gap")',
                'tr.line_gap = _u8L("Line gap")', 'int half_ascent = font_info.ascent / 2',
                'int min_char_gap = -half_ascent', 'int max_char_gap = half_ascent',
                'int min_line_gap = -half_ascent', 'int max_line_gap = half_ascent',
                'm_imgui->disabled_begin(!is_multiline)'):
    if control not in emboss:
        sys.exit(f"Emboss layout control changed {control}")
print('Alignment, gap labels, font-relative bounds and multiline gating checked')
for action in ('_u8L("Perpendicular distance")', '_u8L("Direct distance")', '_u8L("Distance XYZ")',
               'std::abs(measure.distance_strict->dist - measure.distance_infinite->dist) > EPSILON',
               'measure.distance_xyz->norm() > EPSILON', 'col_1 + ": " + col_2',
               '_L("Restart selection")', 'm_selected_features.first = m_selected_features.second'):
    if action not in measure:
        sys.exit(f"Measurement readout or selection changed {action}")
print('Measure distances, clipboard and selection reset checked')
svg = (src/'GLGizmoSVG.cpp').read_text()
for action in ('_u8L("Depth")', '_u8L("Size")', '_u8L("Use surface")', '_u8L("From surface")',
               '_u8L("Rotation")', '_u8L("Mirror vertically")', '_u8L("Mirror horizontally")',
               '!use_surface && !m_volume->is_the_only_one_part()'):
    if action not in svg:
        sys.exit(f"SVG control changed {action}")
print('SVG placement, mirroring and surface distance controls checked')
