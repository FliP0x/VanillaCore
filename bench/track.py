"""Whether a version has become slower: python bench/track.py SCENE --new EXE --old EXE [--port 30200] [--cpus 3C0] [--player-cpus C00]

The new version, an older one and Mojang's server take the same load in turns, twice each for ours. The computer may have
other work, so what counts is the time of the processor for each tick, and of two runs the better one."""
import argparse, os, pathlib, sys, traceback
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import run as bench
p = argparse.ArgumentParser()
p.add_argument('scene', choices=bench.SCENES)
p.add_argument('--new', required=True)
p.add_argument('--old', required=True)
p.add_argument('--port', type=int, default=30200)
p.add_argument('--cpus', type=lambda t: int(t, 16), default=bench.SERVER_CPUS)
p.add_argument('--player-cpus', type=lambda t: int(t, 16), default=bench.PLAYER_CPUS)
p.add_argument('--java-memory', default='3G')
p.add_argument('--no-vanilla', action='store_true')
a = p.parse_args()
bench.SERVER_CPUS, bench.PLAYER_CPUS = a.cpus, a.player_cpus
if os.environ.get('VOXSPIRE_WORK'):
    bench.B = pathlib.Path(os.environ['VOXSPIRE_WORK']) / 'bench'
bench.B.mkdir(parents=True, exist_ok=True)
a.quick, a.profile, a.threads = True, False, ''
best, port = {}, a.port
def measure(who):
    a.exe = a.old if who == 'old' else a.new
    try:
        r = bench.scene('vanilla' if who == 'vanilla' else 'vc', a.scene, port, a)
    except (Exception, SystemExit) as e:
        # Mojang's server may be too slow for a scene here. That says nothing about ours.
        print(f'{"note:" if who == "vanilla" else "WRONG"} {who} did not get through {a.scene}: {ascii(str(e)[:400])}', flush=True)
        return
    r['cpu'] = r['cores'] * 1000 / max(r['tps'], .1)
    print(f'ok {who}: {r["ms"]} ms a tick, P99 {r["p99"]}, {r["tps"]} TPS, {r["cpu"]:.1f} ms of processor a tick, {r["memory_mb"]} MB, {r["players"]["failed"]} lost', flush=True)
    if r['players']['failed'] and who != 'vanilla':
        print(f'WRONG {who}: {r["players"]["failed"]} players lost: {r["players"]["failure"][:200]}')
    # A passing peak in one run says nothing, so the smaller memory counts too.
    least = min(r['memory_mb'], best[who]['memory_mb']) if who in best else r['memory_mb']
    if who not in best or r['cpu'] < best[who]['cpu']:
        best[who] = r
    best[who]['memory_mb'] = least
def worse(what, share, more):
    return 'new' in best and 'old' in best and best['new'][what] > best['old'][what] * share + more
# Small numbers jump about, so they need more than a share.
CPU, MEMORY = ('cpu', 1.25, 1), ('memory_mb', 1.3, 60)
for who in ('new', 'old', *([] if a.no_vanilla else ['vanilla']), 'old', 'new'):
    measure(who)
# Whoever looks worse gets two more chances, and so does the other.
for who in ('old', 'new', 'new', 'old'):
    if worse(*CPU) or worse(*MEMORY):
        measure(who)
print('SPEED ' + a.scene + ': ' + ' | '.join(f'{w} {r["ms"]} ms, {r["cpu"]:.1f} cpu, {r["tps"]:.0f} TPS, {r["memory_mb"]} MB' for w, r in best.items()))
if 'new' in best and 'old' in best:
    n, o = best['new'], best['old']
    if worse(*CPU):
        print(f'WRONG slower: {a.scene} takes {n["cpu"]:.1f} ms of processor a tick, before {o["cpu"]:.1f}')
    if worse(*MEMORY):
        print(f'WRONG larger: {a.scene} takes {n["memory_mb"]} MB, before {o["memory_mb"]}')
