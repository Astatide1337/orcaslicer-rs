"""Extract release Preferences.cpp rows, platform guards and tooltips."""
from pathlib import Path
import ast, re, sys
root = Path(sys.argv[1]) / 'src'
source = (root / 'slic3r/GUI/Preferences.cpp').read_text().split('void PreferencesDialog::create_items()')[1].split('void PreferencesDialog::create_sync_page')[0]
macros = dict(re.findall(r'#define (SETTING_\w+)\s+"(.*?)"',(root / 'libslic3r/AppConfig.hpp').read_text()))
source = re.sub(r'^\s*//.*','', source,flags=re.M)
source = re.sub(r'#if (?:0|!BBL_RELEASE_TO_PUBLIC).*?#endif','',source,flags=re.S)
source = re.sub(r'#if __APPLE__.*?#else(.*?)#endif',r'\1',source,flags=re.S)
source = re.sub(r'#ifdef SLIC3R_CAD(.*?)#endif',lambda m: m[1] if 'item_cad_feature' in m[1] else '',source,flags=re.S)
source = re.sub(r'if \(is_running_in_msix\(\)\) \{.*?\} else \{','',source,flags=re.S)
quoted=r'"(?:[^"\\]|\\.)*"'
special={'language_combobox':'language','downloads':'download_path','backup':'backup_switch','auto_reslice':'auto_slice_after_change','orbit':'camera_orbit_mult','loglevel_combobox':'log_severity_level','region_combobox':'region','network_plugin_version':'network_plugin_version','bambu_cloud':'cloud_providers'}
platform='all'
for hit in re.finditer(r'#ifdef (\w+)|(#endif)|(?:AppendItem|create_item_(\w+)|create_camera_orbit_mult_input)\((.*?)(?:;\s*\n)',source,re.S):
    guard,end,kind,args=hit.groups()
    if guard or end:
        platform=guard or 'all'
        continue
    labels=[ast.literal_eval(x) for x in re.findall(r'_L\(\s*((?:'+quoted+r'\s*)+)\)',args.replace('\n',' '))]
    if not labels: continue
    if hit[0].startswith('AppendItem'):kind='tab'
    if not kind:kind='orbit'
    plain=re.sub(r'_L\(\s*(?:'+quoted+r'\s*)+\)','',args)
    ids=re.findall(r'"([a-z][a-z_0-9]+)"|(SETTING_\w+)',plain)
    keys=[a or macros.get(b,b) for a,b in ids]
    key=special.get(kind,next((k for k in keys if k!='mm'), ''))
    if key=="app":key="sync_after_load_file_show_flag"
    tip=labels[-1] if len(labels)>1 else ''
    print(platform,kind,key,labels[0],tip.replace('\n',r'\n'),sep='\t')
