"""Replay the literal calls in the pinned Catch test, generated grammar, and profiles."""
import ast
import json
import random
import re
import sys
from pathlib import Path

root = Path(sys.argv[1])


def emit(text, **kwargs):
    print(json.dumps(dict(text=text, **kwargs), separators=(',', ':')))


def upstream():
    source = (root / 'tests/libslic3r/test_placeholder_parser.cpp').read_text()
    lit = r'"(?:[^"\\]|\\.)*"'
    script = ''
    for n, line in enumerate(source.splitlines(), 1):
        if line.strip().startswith('//'):
            continue
        if 'std::string script =' in line:
            script = ''
        if line.strip().startswith('"{') and not 425 <= n <= 432:
            script += ast.literal_eval(line.strip().rstrip(';'))
        calls = re.findall(r'(process|boolean_expression)\((' + lit + r'|script)(?:, (\d))?', line)
        if 425 <= n <= 432:
            calls += [('process', s, '') for s in re.findall(lit, line) if s.startswith('"{')]
        for fn, s, idx in calls:
            text = script if s == 'script' else ast.literal_eval(s)
            args = {}
            if n < 274:
                args['settings'] = dict(nozzle_diameter='0.6,0.6,0.6,0.6', nozzle_temperature='357,359,363,378')
                if n < 145:
                    args['settings'].update(printer_notes='  PRINTER_VENDOR_PRUSA3D  PRINTER_MODEL_MK2  ',
                                            inner_wall_line_width='150%', scarf_joint_speed='50%')
                    args['vars'] = dict(foo=0, bar=2, num_extruders=4)
                else:
                    args['settings'].update(filament_notes='testnotes', enable_pressure_advance='1')
                args['context'] = 'context_with_global_dict' in line
            elif n < 368:
                args['vars'] = dict(foo=0, bar=1, baz=3, num_extruders=4)
                args['settings'] = dict(outer_wall_speed='60,70,80,90', nozzle_diameter='0.4,0.4,0.4,0.4',
                                        pressure_advance='1.5,2,3,4', small_perimeter_speed='50%,80%,0,50%')
            elif n < 403:
                args['vars'] = dict(idx=0)
                args['check'] = n >= 385
                if text == '{if false}{g}{endif}ok':
                    args['continue'] = True
            elif n < 453:
                args['tags'] = dict(total_weight='@TOTAL_WEIGHT@', used_filament='@USED_FILAMENT_LENGTH@')
                args['vars'] = dict(label='W')
                args['check'] = 443 <= n <= 445
            else:
                args.update(id=int(idx), map=[1, 2 if 'idex_parser' in line else 1],
                            settings=dict(z_hop='0.4,3', nozzle_diameter='0.4,0.6'))
            emit(text, bool=fn == 'boolean_expression', **args)


upstream()
for sample in ['{1/0}', '{false and missing}', '{true or missing}', '{true ? 2 : missing}',
               '{random(1,10)} {random(0.,1.)}', '{one_of("foo", "bar", /f.*/)}',
               '{one_of("foo", ~"f.*")}', '{if true}abc{elsif missing}d{endif}', '{1 + }',
               'abc\n{foo}', '{if 1}ok{endif}', '{1', '{if true}test', '{1 2}', '{1+}', '[', '{}',
               '{local a=repeat(0,2);empty(a)}', '{nozzle_temperature[-1]}', '{nozzle_temperature[1.5]}',
               '{nozzle_temperature_1}', '[nozzle_temperature_1]', '{is_nil(layer_height)}',
               '{local a=(1,2);a[1]=3;a[1]}', '{if false}X{elsif true}Y{else}Z{endif}']:
    emit(sample)
for expr in ['is_nil(small_perimeter_speed[0])', 'small_perimeter_speed[0]']:
    emit('{'+expr+'}', settings=dict(small_perimeter_speed='nil,10'))

emit('{(printer_notes=~/.*HF_NOZZLE.*/ ? 1 : 0)}', vars=dict(printer_notes='notes\nHF_NOZZLE\nmore'))
for sample in [
    '{if}',
    '{if }',
    '{if true}',
    '{if true} {else} {endif}',
    '{if true}a{foo}',
    '{if true then 1}',
    '{if true}x{end}',
    '{if true}x{endif}',
    '{;}',
    '{',
    '{ }',
    '{+}',
    '{*}',
    '{1+2',
    '{1 *',
    '{1 < > 2}',
    '{1 <> 2}',
    '{missing[bad]}',
    '{1 == 1}',
    '{layer_height==0.2}',
    '{nozzle_temperature[0]==200}',
    '{local x=}',
    '{local x = 1; x = 2; x}',
    '{local x=(1,2); size(x[1])}',
    '{round()}',
    '{min(1)}',
    '{max(,2)}',
    '{min(1,)}',
    '{size(1)}',
    '{int("s")}',
    '{true?1}',
    '{0?1:2}',
    '{false?absent:1}',
    '{false && 1/0}',
    '{1/  0}',
    '{1/ (0)}',
    '{1/ min(0,2)}',
    '{1/round(.2)}',
    '{1/ -0}',
    '{if false}{floor(1)}{endif}',
    '{digits(2,3.0)}',
    '{one_of("abc")}',
    '{one_of("abc", "abc", 1)}',
    '{size(layer_height)}',
    '[foo',
    '[nozzle_temperature',
    '[nozzle_temperature_abc]',
    '[layer_height_1]',
    '{local a = (1,2);a[0]=3;a[0]}',
    '{local a = (1,2);a=1}',
    '{local a=1; a=(2,3)}',
    '{local a=1; a=2.9;a}',
    '{local a=(1,2);a[9]=3}',
    '{local b=1; b="x"}',
    '{nozzle_temperature[0]=10}',
    '{if true then 1 else 2 endif}',
    '{if false then 1 elsif true then 2 else 3 endif}',
    '{local x=1; if true then x=3 endif; x}',
    '{1; 2; 3}',
    '[nozzle_temperature_0] {layer_height}',
    '{random(1,10)}{random(1,10)}{random(1.,2.)}',
    '{one_of("abc",/[/)}',
    '{regex_replace("abc", /(/, "x")}',
    '{1==true}',
    '{true + 1}',
    '{1 and 2}',
    '{not 1}',
    '{1.0 == 1.000000001}',
    '{1 + "abc"}',
    '{if false}{missing[bad]}{endif}',
    '{if true}   foo  {endif}',
    '  {1}   {2}  ',
    '{if true}a{else}b{endif}\n',
    '{if true}a{endif} {if false}b{endif}',
    '{if true}a{endif}{if false}b{endif}',
    '{outer_wall_speed}',
    '{is_nil(outer_wall_speed)}',
    '{interpolate_table(-1,(0,3),(2,4))}',
    '{interpolate_table(1,(2,3),(0,4))}',
    '{layer_height[2]}',
    '{1+2*3}',
    '{.2 + 1e-2}',
    '{1 / 3.}',
    '{filament_change(1)}{nozzle_diameter}',
    '{nozzle_temperature[1.2]}',
    '{local a=(true,1)}',
    '{local a=repeat(-1,2)}',
    '{local a=repeat(1.1,2)}',
    '{local a=();empty(a)}',
    '{global x=1}{x}',
    '{if 1}x{else}y{endif}',
    '{local a=1}{a==2}',
    '{local a=1}{a == 2 ? 3 : 4}',
    '{if false}{if true}x{else}y{endif}{else}z{endif}',
    '{if false}{floor(-2)}{endif}',
    '{1/0+1}',
    '{if true}a{elsif false}b{endif}',
    '{a + 3}',
    '{if true then "a"; else "b"; endif}',
    '{local a=1; a+=1}',
    '{foo(1)}',
    '{1e-5}',
    '{true?1:1/0}',
    '{if true}x{elsif 1/0>0}y{endif}',
    '{if true}{local a=1}{else}{local a=2}{endif}{a}',
    '{local x=1; x = x + 2; x}',
    '{one_of("a", ~"a")}',
    '{1/size(nozzle_temperature)}',
    '{floor(-1.2)}',
    '{1 / (1-1)}',
    '{1/0.0}',
    '{1/(-0)}',
    '{1/ 0.0}',
    '{-1%2}',
    '{1+2==3?4:5}',
    '{local a=(1,2);local b=(true,false);a=b}',
    '{local a=(1,2);a=layer_height}',
    '{local a=(1,2);a=nozzle_temperature[0]}',
    '{local a=(1,2);a=(1.5,2.1);a[0]}',
    '{local a=(1,2);local a=3}',
    '{local a=(true);a[0]=2}',
    '{local a=(1,2);a=();empty(a)}',
    '{local a=(1,2);a=repeat(0,3);size(a)}',
    '{local a=(1,2);a[-1]=4;a[0]}',
    '{local a=small_perimeter_speed}',
    '{local a=filament_type; a[0]}',
    '{global a=1;local a=2}',
    '{local a=1;global a=2}',
    '{local layer_height=1}',
    '{is_nil(nozzle_temperature[0])}',
    '{local a=(1,2); is_nil(a[0])}',
    '{1/0}',
    '{local a = 1; a=round("x")}',
    '{random(0,2)}{random(0,2)}{random(0,2)}',
    '{local a=1; a[3]}',
    '{local x = 5; x = (1 + 1);x}',
    '{3==3}',
    '{local x=(1);x=repeat(3,1.2);x[2]}',
    '{local x=3;local x=4;x}',
    '{local x=2;local x=3.4;x}',
    '{local s="x";s=3;s}',
    '{2 / 0}',
    '{if 1 > 0} hi {endif}',
    '{if false}x{elsif true}yes{else}no{endif}',
    '{true?3:missing}',
    '{false?missing:5}',
    '{if false}{random(1,2)}{endif}',
    '{local a=3; a = a*2; a}',
    '{local a=(1,2);a[1]=5.5; a[1]}',
    '{int(-2.5)}',
    '{round(-1.5)}',
    '{digits(-2.5,4)}',
    '{zdigits(-2.5,4)}',
    '{digits(1.5,4,0)}',
    '{digits(2.5,4,0)}',
    '{min(3,4.)/2}',
    '{1+true}',
    '{layer_height + 3}',
    '{1.0/3}',
    '{false ? floor(2) : 3}',
    '{if true then local v=2; v else 3 endif}',
    '{if false}{local v=1}{else}{local v=2}{endif}{v}',
    '{local a=1;[a]}',
    '[version]',
    '{version}',
    '{local a=1;[bad]}',
    '{"abab" =~ /(ab)\\1/}',
    '{"abc" =~ /a(?=b)bc/}',
    '{regex_replace("abc", /(?<=a)b/, "x")}',
]:
    emit(sample)

rng = random.Random(8123)
choose = rng.choice


def number(depth):
    if not depth or rng.randrange(4) == 0:
        return choose(['2', '-3', '0', '1.5', '.25', '42', '1e2'])
    a, b = number(depth-1), number(depth-1)
    return choose([f'({a} {choose("+-*/%")} {b})', f'{choose(["min","max"])}({a},{b})',
                   f'{choose(["round","floor","int","ceil"])}({a})', f'(true ? {a} : {b})'])


for _ in range(1500):
    a, b = number(3), number(2)
    test = a + choose([' == ', ' > ', ' <= ', ' != ']) + b
    emit(choose(['{'+a+'}', '{if '+test+'}ok{else}bad{endif}', '{'+test+' ? '+a+' : '+b+'}',
                 '{'+a+choose([' + }', ' * }', ' / 0}', ' + unknown}', ''])]))

if len(sys.argv) > 2:
    sys.exit()
profiles = {}
for path in sorted((root / 'resources/profiles').rglob('*.json')):
    try:
        obj = json.loads(path.read_text(encoding='utf-8-sig'))
    except (ValueError, UnicodeError):
        continue
    if isinstance(obj, dict):
        profiles[path] = obj
names = {(p.parent, d.get('name')): d for p, d in profiles.items() if isinstance(d.get('name'), str)}
for path, obj in profiles.items():
    for key, value in obj.items():
        if not key.endswith(('_gcode', '_gcodes')) and key not in ('filename_format', 'output_filename_format'):
            continue
        if key in ('high_precision_gcode', 'emit_machine_limits_to_gcode'):
            continue
        for text in value if isinstance(value, list) else [value]:
            if not isinstance(text, str):
                continue
            merged = obj.copy()
            parent = obj.get('inherits')
            seen = set()
            while isinstance(parent, str) and parent not in seen and (path.parent, parent) in names:
                seen.add(parent)
                base = names[path.parent, parent]
                merged = base | merged
                parent = base.get('inherits')
            emit(text, profile=merged, vars=dict(current_extruder=0, initial_extruder=0, previous_extruder=0,
                 next_extruder=1, layer_num=1, layer_z=0.4, max_layer_z=10., total_layer_count=50,
                 first_layer_print_min=[10.,10.], first_layer_print_max=[90.,90.], first_layer_print_size=[80.,80.],
                 print_bed_min=[0.,0.], print_bed_max=[220.,220.], print_bed_size=[220.,220.],
                 bed_temperature_initial_layer_single=60, initial_tool=0, current_object_idx=0, toolchange_count=1,
                 print_time='1h 10m', filament_name='PLA', plate_number=1, temperature=[215.,215.],
                 flush_volumetric_speeds=[10.,10.], outer_wall_volumetric_speed=8., extruded_weight_total=12.,
                 overall_chamber_temperature=30, old_filament_e_feedrate=3., new_filament_e_feedrate=3.,
                 flush_temperatures=[220.,220.], flush_length_1=40., flush_length_2=30., flush_length_3=20.,
                 flush_length_4=10., min_vitrification_temperature=55, print_preset='Standard',
                 print_time_total_sec=4200, adaptive_bed_mesh_min=[5.,5.], adaptive_bed_mesh_max=[95.,95.],
                 print_settings_id='Standard', next_filament_id=1, previous_filament_id=0,
                 printer_preset='Test printer', flush_length=50., first_layer_center_no_wipe_tower=[50.,50.],
                 bed_temperature=[60.,60.], first_layer_bed_temperature=[60.,60.], first_layer_temperature=[215.,215.],
                 first_layer_height=0.2, initial_no_support_extruder=0, max_print_height=250., z_after_toolchange=1.,
                 bed_temperature_initial_layer=[60.,60.], position=[20.,20.,0.4], is_extruder_used=[1,0], old_filament_temp=210, new_filament_temp=215,
                 toolchange_z=1., during_print_exhaust_fan_speed_num=[0.,0.], filament_extruder_id=0, input_filename_base='part', plate_name='plate', year=2026, month=4, day=1,
                 hour=12, minute=0, second=0, timestamp='20260401-120000'))
