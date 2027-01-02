"""Prints one recorded live scene: every operation, change and random seed. live_scene.py <theme> <scene> <from tick> <to tick> [cells]"""
import json, pathlib, struct, sys
ref = pathlib.Path(__file__).resolve().parent.parent / 'reference/26.4.1'
names = {}
for n, b in json.load(open(ref / 'datagen/generated/reports/blocks.json')).items():
    for s in b['states']:
        names[s['id']] = n[10:] + '[' + ','.join(f'{k}={v}' for k, v in s.get('properties', {}).items()) + ']'
theme, scene, first, last = sys.argv[1], *map(int, sys.argv[2:5])
data = open(ref / f'oracle/live_{theme}.bin', 'rb').read()
at = 0
def read(f):
    global at
    v = struct.unpack_from('>' + f, data, at); at += struct.calcsize('>' + f)
    return v if len(v) > 1 else v[0]
def draws(a, b):
    for n in range(500):
        if a == b: return n
        a = (a * 25214903917 + 11) & ((1 << 48) - 1)
    return '?'
scenes, ticks = read('ii')
for sc in range(scenes):
    head = read('iiiqq')
    old = (head[3] ^ 25214903917) & ((1 << 48) - 1)
    now = {}
    if sc == scene: print('base, seed, time', head)
    for t in range(ticks):
        ops = read('H')
        for n in range(ops + 1):
            op = read('HH') if n < ops else None
            seed = read('q')
            text = []
            while (i := read('H')) != 0xFFFF:
                s = read('H')
                text.append(f'{i}: {now.get(i, "air/stone")} -> {names[s]}'); now[i] = names[s]
            entities = read('H') if op is None else 0
            d, old = draws(old, seed), seed
            if sc == scene and first <= t <= last and (op or text or d):
                print(f't{t}', f'set {op[0]} {names[op[1]]}' if op else 'TICK', f'draws {d}', '|', '; '.join(text))
    if sc == scene:
        if last >= ticks - 1: print({k: v for k, v in now.items() if v != 'air[]'})
        break
