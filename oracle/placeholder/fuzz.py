"""Random, often broken, macro texts: fuzz.py <seed> <count>"""
import random,json,sys
r=random.Random(int(sys.argv[1])); C=r.choice
NUMV=['layer_height','nozzle_temperature[0]','nozzle_diameter[1]','nozzle_diameter','initial_layer_print_height','bar','fl','small_perimeter_speed[0]','inner_wall_line_width','line_width','scarf_joint_speed','nozzle_temperature[bar]','position[2]','sparse_infill_density','bridge_line_width','top_surface_line_width','support_line_width','initial_layer_line_width','inner_wall_acceleration','bridge_acceleration','sparse_infill_acceleration','overhang_1_4_speed','overhang_2_4_speed[1]','small_perimeter_speed[1]','missing','filament_retraction_length[0]','retraction_length[0]','retraction_length','z_hop','wall_loops','default_acceleration']
STR=['"abc"','"a\\"b\\\\"','"x\\ny"','filament_type[0]','filament_type[1]','printer_notes','label','version','W','"PLA"','filament_colour[0]','wall_sequence','printer_model','""','"é"','total_weight','seam_position']
BOOL=['true','false','flag','enable_support','is_extruder_used[1]','is_extruder_used[0]','spiral_mode','enable_pressure_advance[0]']
VEC=['nozzle_temperature','nozzle_diameter','filament_type','v1','v2','position','is_extruder_used','filament_retraction_length','small_perimeter_speed','printable_area','overhang_1_4_speed']
def ws(): return C(['']*6+[' ','  ','\n',' \t'])
def digits(): return C(['','0'*r.randrange(20)])+''.join(C('0123456789') for _ in range(r.randrange(24)))
def literal():
    a=digits();b=digits()
    if not a+b: a='7'
    return a+C(['.','.',''] if a and not b else ['.'])+b+C(['','','e5','E-9','e+20'])
def num(d):
    if r.random()<.02: return literal()
    k=r.randrange(13) if d>0 else r.randrange(5)
    if k<3: return C(['1','2','0','-3','10','1.5','.25','2.','1e2','1E-3','007','2147483647','3000000000','0.1','100000','1234567.','1e-7','123456789.5'])
    if k<5: return C(NUMV)
    a=num(d-1);b=num(d-1)
    if k<9: return f'{ws()}{a}{ws()}{C("+-*/%+-*")}{ws()}{b}'
    if k==9: return '('+a+C('+-*')+b+')'
    if k==10: return f'{C(["min","max","min"] if r.random()<.3 else ["min","max"])}({a}{ws()},{ws()}{b})'
    if k==11: return f'{C(["round","int","floor","ceil","-","+"])}({a})'
    return C([f'({boo(d-1)}?{a}:{b})',f'size({C(VEC)})',f'interpolate_table({a},(0,{b}),(1,2),(5,3.5))',f'interpolate_table({a},(0,1),(100,{b}))'])
def st(d):
    k=r.randrange(8) if d>0 else 0
    if k<4: return C(STR)
    if k==4: return st(d-1)+'+'+C([st,num])(d-1)
    if k==5: return f'{C(["digits","zdigits"])}({num(d-1)},{C(["2","5","0","-1","3.",num(0)])}{C(["",",2",",0",",1.5",",3"])})'
    if k==6: return f'regex_replace({st(d-1)},/{C(["a","[a-c]+","(.)b","^P","x|y",".*","(a)|(b)","\\\\d"])}/,{C([st(d-1),chr(34)+"$1z"+chr(34),chr(34)+C(["<$&>","$`|$'","${1}x$2$","\\\\u$&\\\\E-","$+$$","\\\\1\\\\x41","${MATCH}$PREMATCH"])+chr(34)])})'
    return f'({boo(d-1)}?{st(d-1)}:{st(d-1)})'
def boo(d):
    k=r.randrange(10) if d>0 else 0
    if k<2: return C(BOOL)
    if k<5: return num(d-1)+ws()+C(['==','!=','<','>','<=','>='])+ws()+num(d-1)
    if k==5: return st(d-1)+C(['==','!=','<','>=','=~/a.*/','!~/.*b.*/','=~/[A-Z]+/'])+C(['',st(d-1)])
    if k==6: return boo(d-1)+C([' and ',' or ','&&','||'])+boo(d-1)
    if k==7: return C(['not ','!'])+boo(d-1)
    if k==8: return f'one_of({st(d-1)}{C([",",""])}{",".join(C([st(0),"/a.*/","~"+st(0)]) for _ in range(r.randrange(3)))})'
    return C([f'empty({C(VEC)})',f'is_nil({C(VEC)}{C(["","[0]","[1]"])})','('+boo(d-1)+')'])
def ex(d): return C([num,num,st,boo])(d)
def vec(d): return C([lambda:'('+','.join(ex(d-1) for _ in range(r.randrange(4)))+')',lambda:'('+','.join(num(0) for _ in range(r.randrange(1,4)))+')',lambda:f'repeat({C(["0","1","3","-1","2.","bar","wall_loops","missing"])},{ex(d-1)})',lambda:C(VEC)])()
def stm(d):
    k=r.randrange(9)
    n=C(['v1','v2','a','b','g','a','b','position','layer_height'])
    if k<3: return ex(d)
    if k==3: return f'{C(["local ","global ","local "])}{n}{ws()}={ws()}{C([ex,vec])(d)}'
    if k==4: return f'{n}{ws()}={ws()}{C([ex,vec])(d)}'
    if k==5: return f'{n}[{num(0)}]={ex(d)}'
    if k==6: return n+C(['','[0]','[1]'])
    if k==7 and d>0: return f'if {boo(d-1)} then {";".join(stm(d-1) for _ in range(r.randrange(3)))}{C([""," elsif "+boo(d-1)+" then "+stm(d-1)])}{C([""," else "+stm(d-1)])} endif'
    return ex(d)
def txt(d):
    o=''
    for _ in range(r.randrange(1,5)):
        k=r.randrange(9)
        if k<2: o+=C(['G1 X','abc ','\n','M104 S','}','é',' ','; a\n',']'])
        elif k<6: o+=ws()+'{'+ws()+C([';','','']).join([stm(d)]) +''.join(C([';','; ',' ; '])+stm(d) for _ in range(r.randrange(3)))+C(['','',';'])+'}'
        elif k==6: o+='['+C(VEC+NUMV+STR[3:8]+['nozzle_temperature_1','nozzle_temperature_9','filament_type_0','nozzle_temperature_','layer_height_1','nozzle_temperature_x'])+C(['']*5+['[bar]','[label]','[missing]'])+']'
        elif d>0: o+='{if '+boo(d)+'}'+txt(d-1)+C(['','{elsif '+boo(d)+'}'+txt(d-1)])+C(['','{else}'+txt(d-1)])+'{endif}'
    return o
S=dict(small_perimeter_speed='50%,20',inner_wall_line_width='110%',scarf_joint_speed='50%',nozzle_diameter='0.4,0.6',nozzle_temperature='210,220,230',filament_type='PLA;"PET G"',printer_notes='HF note\\nline2',filament_retraction_length='nil,1.5',bridge_acceleration='50%',sparse_infill_acceleration='75%',overhang_1_4_speed='50%,30',overhang_2_4_speed='0,20%',filament_colour='#FF0000;#00FF00',retraction_length='0.8,0.6',z_hop='0.2,0.4')
def mutate(t):
    # Upstream reads past the end of an interpolation table without points.
    if t and 'interpolate_table' not in t and r.random()<.12:
        i=r.randrange(len(t)); t=C([t[:i]+t[i+1:],t[:i]+C('{}[](),;="/\\ +-1a?:!~')+t[i:],t[:i],t[:i]+t[i+1:]])
    return t
for i in range(int(sys.argv[2])):
    q=dict(text=mutate(txt(2)),vars=dict(foo=0,bar=C([0,1,2,-1]),fl=C([0.5,1.,2.75,-1e-9]),label='L"q',flag=C([True,False]),position=[1.,2.,3.5],is_extruder_used=[1,0]),settings=S,id=r.randrange(3))
    if r.random()<.5: q['tags']=dict(total_weight='@W@')
    if r.random()<.4: q['map']=C([[1,2],[2,1],[1,1]])
    if i and r.random()<.3: q['continue']=True
    if r.random()<.3: q['check']=True
    if r.random()<.1: q['context']=False
    if r.random()<.05: q['bool']=True; q['text']=mutate(boo(2))
    print(json.dumps(q))
