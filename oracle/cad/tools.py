"""Extract McpControl.cpp's own method descriptions without starting wx."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(sys.argv[1]).resolve()
src = (root/'src/slic3r/GUI/CAD/McpControl.cpp').read_text()
start = src.index('json describe_tools()')
end = src.index('json describe_scene(', start)
with tempfile.TemporaryDirectory() as tmp:
    program = Path(tmp)/'describe'
    code = ('#include <iostream>\n#include <nlohmann/json.hpp>\nusing nlohmann::json;\n'
            + src[start:end] + 'int main(){std::cout<<describe_tools().dump();}')
    subprocess.run(['c++', '-std=c++17', '-x', 'c++', '-I', root/'deps_src', '-o', program, '-'],
                   input=code, text=True, check=True)
    schema = json.loads(subprocess.check_output([program]))
tools = {t['name']: t for t in schema['tools']}
schema['tools'] = [tools[k] for k in ['describe_tools', 'describe_scene', 'extrude', 'revolve', 'pattern', 'mirror', 'transform']]
for t in schema['tools']:
    for p in t['params']:
        if p['name']=='boolean' or (t['name']=='mirror' and p['name']=='mode'):
            p['enum']=['new']
        if p['name']=='end':
            p['enum']=['blind','symmetric','two_sided','through_all']
    t['params']=[p for p in t['params'] if p['name'] not in ('taper','up_to_face')]
print(json.dumps(schema, indent=2, ensure_ascii=False))
