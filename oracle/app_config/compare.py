"""Byte-compare AppConfig::save in both cross-read orders."""
import json, sys, subprocess, tempfile, difflib
from pathlib import Path

cpp,rust=map(Path,sys.argv[1:])
cases=[
    {'app':{'version':'02.05.05.00','backup_switch':False}},
    {},
    {'app':{'language':'zh_CN','window_mainframe':'16; 22; 1234; 700; 1','legacy_networking':True,'main_frame_pos':'3','angle_defletion':'1.7'}},
    {'app':{'filament_presets':['X','Y'],'filament_colors':['#FF00FF'],'filament_multi_colors':['#001122'],'filament_color_types':['1'],'installed_networking':True}},
    {'recent_projects':{'001':'/tmp/café.3mf','002':'打印.3mf'},'mouse_device:Z':{'invert_x':'true','speed':'1.2'},'empty':{},'future':{'s':'x','flag':False,'bad':12}},
    {'local_machines':{'Z':{'dev_name':'Test','dev_ip':'192.0.2.1','model_code':'XX','ca_file':'/tmp/file'},'192.0.2.2':{'dev_ip':'192.0.2.2'}}},
    {'calis':[{'dev_id':'id','flow_ratio':0.98,'presets':[{'tray_id':3,'nozzle_diameter':0.4,'filament_id':'id','setting_id':'set','name':'name'}]}]},
    {'presets':{'filaments':['A','B'],'machine':'test'},'extras':{'physical_printer':'X'},'filaments':['Q','A','Q'],'models':[{'vendor':'Z','model':'Q','nozzle_diameter':'0.8;0.4;0.8'}],'orca_presets':[{'machine':'Z','flag':False}]},
    {'app':{'linear_deflection':'','linear_defletion':'0.01','backup_switch':'false','log_severity_level':'debug','use_inches':'1'}},
]
with tempfile.TemporaryDirectory() as home:
    path=Path(home)/'OrcaSlicer.conf'
    for i,case in enumerate(cases):
        case.setdefault('app',{})['slicer_uuid']='00112233-4455-4677-8899-000011112222'
        outputs=[]
        for order in ((cpp,rust),(rust,cpp)):
            path.write_text(json.dumps(case))
            for program in order:
                subprocess.run([program,home,Path(home)/'dump'],check=True,stdout=subprocess.DEVNULL)
                outputs.append(path.read_bytes())
        for result in outputs[1:]:
            if outputs[0]!=result:
                print(''.join(difflib.unified_diff(outputs[0].decode().splitlines(True),result.decode().splitlines(True))))
                raise ValueError(i)
print(len(cases),'settings cases, both cross-read orders byte-identical')
