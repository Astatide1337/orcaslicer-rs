"""Replay Tab.cpp's option registration expressions without creating wx windows."""
from pathlib import Path
import re
import subprocess
import tempfile


def source(path):
    text = re.sub(r'/\*.*?\*/|//[^\n]*', '', path.read_text(), flags=re.S)
    text = re.sub(r'^#if 0\b.*?^#endif.*?$', '', text, flags=re.M | re.S)
    return re.sub(r'^#if 1\b(.*?)^#else.*?^#endif.*?$', r'\1', text, flags=re.M | re.S)


def body(text, method):
    start = text.index(method + '(')
    return text[start:text.index('\n}', start) + 2]


def options(text, name):
    return set(re.findall(r'"(\w+)"', text.split(name, 1)[1].split('};', 1)[0]))


def layout(gui):
    engine = gui.parents[1] / 'libslic3r'
    tab = source(gui / 'Tab.cpp')
    preset = source(engine / 'Preset.cpp')
    publish = source(engine / 'PublishSettings.cpp')
    # Preset::printer_options also appends machine_limits_options and nozzle_options.
    keys = {kind: options(preset, f's_Preset_{name}_options') for kind, name in
            [('Process', 'print'), ('Printer', 'printer'), ('Filament', 'filament'),
             ('SLA Printer', 'sla_printer'), ('SLA Print', 'sla_print'), ('SLA Material', 'sla_material')]}
    keys['Printer'] |= options(preset, 's_Preset_machine_limits_options')
    keys['Printer'] |= options(source(engine / 'PrintConfig.cpp'), 'm_extruder_option_keys =')
    builders = {
        'Process': ['TabPrint::build'],
        'Filament': ['TabFilament::build'],
        'Printer': ['TabPrinter::build_fff', 'TabPrinter::build_kinematics_page', 'TabPrinter::build_unregular_pages'],
        'SLA Printer': ['TabPrinter::build_sla'],
        'SLA Print': ['TabSLAPrint::build'],
        'SLA Material': ['TabSLAMaterial::build'],
    }
    unit = r'''
#include <iostream>
#include <string>
#include <vector>
struct PublishablePrinterOption { std::string key, icon; };
std::string kind, page, group;
void row(std::string k) { std::cout << kind << '\t' << page << '\t' << group << '\t' << k << '\n'; }
void append_option_line(int, std::string k, std::string) { row(k); }
void append_retraction_option(int, std::string k, int) { row(k); }
void append_ironing_option(std::string k, int) { row(k); }
'''
    for name in ['retraction', 'z_hop']:
        unit += 'const std::vector<PublishablePrinterOption>& ' + body(publish, f'publishable_printer_{name}_options') + '\n'
    unit += 'int main(){ int optgroup=0, retraction_optgroup=0, toolchange_optgroup=0, extruder_idx=0;\n'
    required = {}
    for kind, methods in builders.items():
        code = '\n'.join(body(tab, method) for method in methods)
        if kind == 'Filament':
            code = code.replace('add_filament_overrides_page();', body(tab, 'TabFilament::add_filament_overrides_page'))
        # Independent coverage check over every preset-key literal in the active
        # builders, including custom widgets. These two are read for bookkeeping.
        required[kind] = keys[kind] & set(re.findall(r'"(\w+)"', code))
        if kind == 'Printer':
            required[kind] -= {'printer_extruder_variant', 'thumbnails_format'}
        unit += f'kind="{kind}"; page.clear(); group.clear();\n'
        # Keep the original range loops, expressions and lists. Strip only wx
        # construction, callbacks and visibility conditions (union across printers).
        groups = {}
        for line in code.splitlines():
            line = line.strip()
            if m := re.search(r'add_options_page\(L\("([^"]+)"', line):
                unit += f'page="{m[1]}"; group.clear();\n'
            if m := re.search(r'(\w+)\s*=\s*page->new_optgroup\(L\("([^"]+)"', line):
                groups[m[1]] = m[2]
                unit += f'group="{m[2]}";\n'
            # A group stays open in its own variable while others are added after it.
            elif (m := re.search(r'(\w+)(?:->|\.get\(\))', line)) and m[1] in groups:
                unit += f'group="{groups[m[1]]}";\n'
            for key in re.findall(r'(?:append_single_option_line|get_option|create_option_line)\(\s*"(\w+)"(?!\)\.opt\.tooltip)'
                                  r'|create_line_with_widget\(optgroup.get\(\),\s*"(\w+)"'
                                  r'|set_key_value\("(imex_mode_\w+)"', line):
                unit += f'row("{"".join(key)}");\n'
            if line.startswith('for (const PublishablePrinterOption&'):
                unit += line + ' row(opt.key);\n'
        if kind == 'Printer':
            # Replay the entire machine-limit block in its original group order.
            motion = body(tab, 'TabPrinter::build_kinematics_page')
            block = motion[motion.index('const std::vector<std::string> speed_axes'):motion.index('return page;')]
            block = re.sub(r'optgroup = page->new_optgroup\(L\("([^"]+)".*?;', r'group="\1";', block)
            i = unit.index('group="Speed limitation";')
            j = unit.index('page="Multimaterial";', i)
            unit = unit[:i] + block + unit[j:]
        if kind == 'Filament':
            for loop in re.findall(r'for \(const std::string opt_key : \{[^}]+\}\)\s*append_\w+_option\(.*?;', code, re.S):
                fn = loop.split('append_')[1].split('(')[1].split(',')[0]
                group = {'retraction_optgroup': 'Retraction', 'toolchange_optgroup': 'Retraction when switching material',
                         'opt_key': 'Ironing'}[fn]
                marker = 'group="' + group + '";'
                i = unit.index(marker, unit.index('page="Setting Overrides";')) + len(marker)
                unit = unit[:i] + '\n' + loop + '\n' + unit[i:]
    with tempfile.TemporaryDirectory() as tmp:
        binary = Path(tmp) / 'layout'
        subprocess.run(['c++', '-std=c++17', '-x', 'c++', '-', '-o', binary], input=unit+'}', text=True, check=True)
        rows = [line.split('\t') for line in subprocess.check_output([binary], text=True).splitlines()]
    # A page draws its groups in the order in which they were made.
    first = {}
    for row in rows:
        first.setdefault(tuple(row[:3]), len(first))
    pages = {}
    for row in rows:
        pages.setdefault(tuple(row[:2]), len(pages))
    rows.sort(key=lambda row: (pages[tuple(row[:2])], first[tuple(row[:3])]))
    # `build_unregular_pages` puts its pages between the others.
    printer = ['Basic information', 'Machine G-code', 'Multimaterial', 'Extruder', 'Motion ability', 'Notes']
    kinds = list(builders)
    rows.sort(key=lambda row: (kinds.index(row[0]), printer.index(row[1]) if row[0] == 'Printer' else 0))
    for kind, shown in required.items():
        actual = {key for tab, _, _, key in rows if tab == kind}
        if missing := shown - actual:
            raise SystemExit(f'{kind} preset keys missing from layout: {sorted(missing)}')
        print(kind, len(actual & keys[kind]), 'unique preset keys')
    return rows
