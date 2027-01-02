"""Shows what Mojang's server did to one cell of a recorded live scene: live_dump.py <theme> <scene> <cell> [ticks]"""
import json, pathlib, struct, sys
ref = pathlib.Path(__file__).resolve().parent.parent / 'reference/26.4.1'
names = {}
for n, b in json.load(open(ref / 'datagen/generated/reports/blocks.json')).items():
    for s in b['states']:
        names[s['id']] = n[10:] + str(s.get('properties', ''))
theme, scene, cell = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
last = int(sys.argv[4]) if len(sys.argv) > 4 else 99999
data = open(ref / f'oracle/live_{theme}.bin', 'rb').read()
at = 0
def read(f):
    global at
    v = struct.unpack_from('>' + f, data, at); at += struct.calcsize('>' + f)
    return v if len(v) > 1 else v[0]
scenes, ticks = read('ii')
near = {cell: 'here', cell + 1: 'east', cell - 1: 'west', cell + 14: 'south', cell - 14: 'north', cell + 196: 'up', cell - 196: 'down'}
for sc in range(scenes):
    head = read('iiiqq')
    if sc == scene: print('base', head)
    for t in range(ticks):
        ops = read('H')
        for n in range(ops + 1):
            op = read('HH') if n < ops else None
            seed = read('q')
            changes = []
            while (i := read('H')) != 0xFFFF:
                changes.append((i, read('H')))
            entities = read('H') if op is None else 0
            if sc == scene and t <= last:
                hits = [f'{near[i]} -> {names[s]}' for i, s in changes if i in near]
                if hits: print(f't{t} op{n}', 'set ' + near.get(op[0], str(op[0])) + ' ' + names[op[1]] if op else 'TICK', '|', '; '.join(hits), f'seed {seed}')
    if sc == scene: break
