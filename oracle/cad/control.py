"""Real local client for the GUI flow's isolated Design window."""
import json
import socket
import stat


def exercise(path):
    if stat.S_IMODE(path.stat().st_mode) != 0o600:
        raise RuntimeError('wrong socket permissions')
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(15)
        client.connect(str(path))
        replies = client.makefile('rb')

        def call(method, code=None, **params):
            request = {'jsonrpc': '2.0', 'id': 42, 'method': method, 'params': params}
            client.sendall(json.dumps(request).encode() + b'\n')
            reply = json.loads(replies.readline())
            if reply.get('jsonrpc') != '2.0' or reply.get('id') != 42:
                raise ValueError(reply)
            if code is not None:
                if reply['error']['code'] != code:
                    raise ValueError(reply)
                return
            return reply['result']

        client.sendall(b'{\n')
        if json.loads(replies.readline())['error']['code'] != -32700:
            raise ValueError('parse error missing')
        tools = call('describe_tools')
        if 'extrude' not in [t['name'] for t in tools['tools']]:
            raise ValueError(tools)
        before = call('describe_scene')
        result = call('extrude', width=8, height=6, distance=5, generation=before['generation'])
        if not result['ok']:
            raise ValueError(result)
        after = call('describe_scene')
        bbox = after['bodies'][-1]['bbox']
        if bbox != {'min': [-4, -3, 0], 'max': [4, 3, 5]}:
            raise ValueError(bbox)
        call('extrude', -32010, generation=before['generation'])
        call('extrude', -32602, generation='x')
        call('fillet', -32601)
        if call('revolve')['ok'] or call('describe_scene') != after:
            raise ValueError('failed operation was committed')
        if not call('set_variable',name='d',expr='sqrt(16)+abs(-2)')['ok']:
            raise ValueError('valid expression rejected')
        if not call('set_feature_expr',feature=result['extrude_index'],field='distance',expr='d*2')['ok']:
            raise ValueError('could not bind distance')
        if call('describe_scene')['bodies'][-1]['bbox']['max'][2] != 12:
            raise ValueError('bound dimension ignored')
        if call('set_variable',name='d',expr='d+1')['ok']:
            raise ValueError('cycle accepted')
        call('sketch_begin')
        call('extrude', -32002)
        rectangle = call('sketch_add', rect=[0, 0, 10, 20])
        if rectangle['dof'] != 4 or call('sketch_describe')['constraints'] != 8:
            raise ValueError(rectangle)
        call('sketch_add', type='circle', center=[5, 6], radius=2)
        call('sketch_select', entities=[4])
        call('sketch_construction')
        if not call('sketch_describe')['entities'][4]['construction']:
            raise ValueError('construction flag missing')
        call('sketch_delete')
        if len(call('sketch_describe')['entities']) != 4:
            raise ValueError('expected four lines')
        sketch = call('sketch_describe')
        if sketch['dof'] != 4 or not sketch['solve_ok'] or sketch['constraints'] != 8:
            raise ValueError(sketch)
        call('sketch_commit')
        call('sketch_begin')
        call('sketch_add', -32000, entities=[{'type': 'point'}, {'type': 'arc', 'radius': 4}])
        if call('sketch_describe')['entities']:
            raise ValueError('invalid batch changed sketch')
        call('sketch_add', entities=[
            {'type': 'point', 'p': [4, 7], 'construction': True},
            {'type': 'arc', 'centre': [2, 3], 'radius': 5, 'end_angle': 1.5707963267948966},
        ])
        actual = call('sketch_describe')['entities']
        if actual != [
            {'index': 0, 'type': 'point', 'construction': True, 'p': [4, 7]},
            {'index': 1, 'type': 'arc', 'construction': False, 'center': [2, 3], 'radius': 5,
             'start_angle': 0, 'end_angle': 1.5707963267948966, 'p0': [7, 3], 'p1': [2.0000000000000004, 8]},
        ]:
            raise ValueError(actual)
        call('sketch_select', entities=[1])
        call('sketch_mirror', -32000, entities=[])
        result = call('sketch_mirror')
        if result['first_index'] != 2 or result['added'] != 1 or 'entities' in result:
            raise ValueError(result)
        copy = call('sketch_describe')['entities'][2]
        if (copy['center'] != [-2, 3] or copy['p0'] != [-2.0000000000000004, 8]
                or copy['p1'] != [-7, 3] or copy['end_angle'] <= copy['start_angle']):
            raise ValueError(copy)
        call('sketch_offset', -32000, distance=5, entities=[1])
        result = call('sketch_offset', distance=1, entities=[2])
        offset = call('sketch_describe')['entities'][3]
        if result['first_index'] != 3 or result['added'] != 1 or offset['radius'] != 4 or offset['center'] != [-2, 3]:
            raise ValueError((result, offset))
        call('sketch_cancel')
        if len(call('describe_scene')['features']) != len(after['features']) + 1:
            raise ValueError('wrong committed feature count')
        result = call('revolve', profile=[[-5, 10], [5, 10], [5, 20], [-5, 20]])
        if not result['ok']:
            raise ValueError(result)
        print('CAD socket: private mode, envelope, generation, busy, rollback, sketch edits, extrude and revolve passed')
