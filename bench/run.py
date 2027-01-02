"""Compares Voxspire with Mojang's server, Fabric with performance mods, and Paper under the same load.

    python bench/run.py [--servers vc,vanilla,fabric,paper] [--scenes all] [--quick] [--repeat 1] [--java-memory 6G]

Every scene starts a fresh server with a new world on 6 cores (12 threads), the size of an i7-8700. The players run on
the other cores. Needs target/bench/jars and target/bench/mods (see README.md). Results go to target/bench/results.jsonl.
"""
import argparse, ctypes, ctypes.wintypes as wt, json, os, pathlib, queue, re, shutil, statistics, subprocess, threading, time, traceback, winreg
ROOT = pathlib.Path(__file__).resolve().parent.parent
B = ROOT / 'target/bench'
SERVER_CPUS, PLAYER_CPUS = 0xFFF, 0xFFF000
K = ctypes.windll.kernel32
K.GetCurrentProcess.restype = wt.HANDLE
K.SetProcessAffinityMask.argtypes = [wt.HANDLE, ctypes.c_size_t]
K.QueryProcessCycleTime.argtypes = [wt.HANDLE, ctypes.POINTER(ctypes.c_uint64)]
with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r'HARDWARE\DESCRIPTION\System\CentralProcessor\0') as k:
    HZ = winreg.QueryValueEx(k, '~MHz')[0] * 1e6
JAVA = str(next((ROOT / 'reference/tools/jdk25').iterdir()) / 'bin/java.exe')
# What Paper recommends for every Java server.
FLAGS = ('-XX:+UseG1GC -XX:+ParallelRefProcEnabled -XX:MaxGCPauseMillis=200 -XX:+UnlockExperimentalVMOptions -XX:+DisableExplicitGC -XX:+AlwaysPreTouch '
         '-XX:G1NewSizePercent=30 -XX:G1MaxNewSizePercent=40 -XX:G1HeapRegionSize=8M -XX:G1ReservePercent=20 -XX:G1HeapWastePercent=5 -XX:G1MixedGCCountTarget=4 '
         '-XX:InitiatingHeapOccupancyPercent=15 -XX:G1MixedGCLiveThresholdPercent=90 -XX:G1RSetUpdatingPauseTimePercent=5 -XX:SurvivorRatio=32 -XX:+PerfDisableSharedMem '
         '-XX:MaxTenuringThreshold=1 --enable-native-access=ALL-UNNAMED').split()

def start(args, cwd, cpus):
    """Children inherit the cores, so a server counts them right from its first moment."""
    K.SetProcessAffinityMask(K.GetCurrentProcess(), cpus)
    try:
        return subprocess.Popen(list(map(str, args)), cwd=cwd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding='utf8', errors='replace')
    finally:
        K.SetProcessAffinityMask(K.GetCurrentProcess(), PLAYER_CPUS)

class Server:
    def __init__(self, name, port, flat, memory, exe):
        self.name, self.dir = name, B / 'run' / name
        self.dir.mkdir(parents=True, exist_ok=True)
        for w in ('world', 'world_nether', 'world_the_end'):
            shutil.rmtree(self.dir / w, ignore_errors=True)
        if name == 'vc':
            (self.dir / 'settings.json').write_text('{"view_distance":10,"simulation_distance":10}')
            args = [exe, '--listen', f'127.0.0.1:{port}', '--data', ROOT / 'reference/26.4.1', '--world', self.dir / 'world', '--settings-file', self.dir / 'settings.json',
                    '--flat', str(flat).lower(), '--seed', 4711, '--accounts', 'false']
        else:
            (self.dir / 'eula.txt').write_text('eula=true\n')
            (self.dir / 'server.properties').write_text('\n'.join([
                'online-mode=false', 'server-ip=127.0.0.1', f'server-port={port}', 'view-distance=10', 'simulation-distance=10', 'max-players=400', 'spawn-protection=0', 'allow-flight=true',
                'level-type=minecraft\\:' + ('flat' if flat else 'normal'), f'generate-structures={str(not flat).lower()}', 'level-seed=4711', 'difficulty=normal', 'gamemode=creative', 'pause-when-empty-seconds=-1', 'enforce-secure-profile=false',
                'max-tick-time=-1', 'white-list=false', 'enforce-whitelist=false', '']))
            if name == 'paper':
                (self.dir / 'bukkit.yml').write_text('settings:\n  connection-throttle: -1\n')
            if name == 'fabric':
                shutil.rmtree(self.dir / 'mods', ignore_errors=True)
                shutil.copytree(B / 'mods', self.dir / 'mods')
            jar = ROOT / 'reference/26.4.1/server.jar' if name == 'vanilla' else B / f'jars/{name}.jar'
            args = [JAVA, f'-Xms{memory}', f'-Xmx{memory}', *FLAGS, '-jar', jar, 'nogui']
        self.log = []
        self.p = start(args, self.dir, SERVER_CPUS)
        ready = threading.Event()
        def read():
            for l in self.p.stdout:
                self.log.append(l.rstrip())
                if 'listening on' in l or 'Done (' in l:
                    ready.set()
        threading.Thread(target=read, daemon=True).start()
        end = time.time() + 240
        while not ready.wait(.2):
            if self.p.poll() is not None or time.time() > end:
                self.stop()
                raise SystemExit(f'{name} did not start:\n' + '\n'.join(self.log[-15:]))

    def say(self, *lines):
        self.p.stdin.write(''.join(l + '\n' for l in lines))
        self.p.stdin.flush()

    def ask(self, line, pattern, seconds=30):
        k, end = len(self.log), time.time() + seconds
        self.say(line)
        while time.time() < end:
            m = re.search(pattern, '\n'.join(self.log[k:]), re.S)
            if m:
                return m
            time.sleep(.05)

    def cpu(self):
        """Seconds of processor so far. The usual times grow in steps of 15 ms, too coarse for a server that has little to do."""
        n = ctypes.c_uint64()
        K.QueryProcessCycleTime(int(self.p._handle), ctypes.byref(n))
        return n.value / HZ

    def memory(self):
        out = subprocess.run(['powershell', '-NoProfile', '-Command', f'(Get-Process -Id {self.p.pid}).PrivateMemorySize64'], capture_output=True, text=True).stdout
        return int(out or 0) >> 20

    def stop(self):
        if self.p.poll() is None:
            try:
                self.say('stop')
                self.p.wait(60)
            except (OSError, subprocess.TimeoutExpired):
                self.p.kill()
                self.p.wait()

class Swarm:
    def __init__(self, port):
        self.p = start([ROOT / 'target/release/vs-swarm.exe', f'127.0.0.1:{port}', 10], ROOT, PLAYER_CPUS)
        self.p.stdout.readline()
        self.groups = []

    def __call__(self, order):
        self.p.stdin.write(order + '\n')
        self.p.stdin.flush()
        return self.p.stdout.readline().strip()

    def add(self, count, job, x, z, radius=10, y=-60, extra=()):
        name = f'g{len(self.groups)}_'
        self.groups.append((name, count, x, y, z, job, extra))
        self(f'add {count} {name} {job} {x} {z} {radius}')

    def stats(self):
        return json.loads(self('stats'))

    def place(self, server):
        """Brings everybody to work, with what the job needs."""
        for name, count, x, y, z, job, extra in self.groups:
            for i in range(count):
                who = name + str(i)
                server.say(f'gamemode {"survival" if job in ("fight", "drop", "walk") else "creative"} {who}', f'tp {who} {x + i % 5 * 1.5 - 3} {y} {z + i // 5 % 5 * 1.5 - 3}')
                if job in ('fight', 'drop', 'walk'):
                    server.say(f'effect give {who} resistance infinite 4 true' if server.name != 'vc' else f'effect give {who} resistance infinite 4')
                if job in ('build', 'drop'):
                    server.say(f'give {who} cobblestone {2304 if job == "drop" else 64}')

    def stop(self):
        try:
            self.p.stdin.close()
            self.p.wait(20)
        except (OSError, subprocess.TimeoutExpired):
            self.p.kill()
            self.p.wait()

ITEMS = 'stone granite diorite andesite dirt cobblestone sand gravel coal charcoal raw_iron raw_gold diamond emerald iron_ingot gold_ingot stick string feather gunpowder wheat bread flint leather brick clay_ball paper book slime_ball bone sugar pumpkin_seeds'.split()

def pens(s, x):
    """Four pens of 11 by 11 blocks with 300 mobs each."""
    for i, kinds in enumerate([['cow'], ['villager'], ['zombie'], ['sheep', 'chicken', 'pig']]):
        a, b = x + i * 16, x + i * 16 + 12
        s.say(f'fill {a} -60 0 {b} -58 12 glass', f'fill {a + 1} -60 1 {b - 1} -58 11 air')
        s.say(*(f'summon {kinds[k % len(kinds)]} {a + 1.5 + k % 11} -60 {1.5 + k // 11 % 11} {{PersistenceRequired:1b}}' for k in range(300)))

def piles(s, x):
    """3000 full stacks, a third of them carried around by water."""
    s.say(f'fill {x} -61 0 {x + 40} -61 40 stone', f'fill {x} -60 0 {x + 40} -60 0 stone', f'fill {x} -60 40 {x + 40} -60 40 stone', f'fill {x} -60 0 {x} -60 40 stone', f'fill {x + 40} -60 0 {x + 40} -60 40 stone')
    s.say(*(f'setblock {x + 2 + k % 6 * 7} -60 {2 + k // 6 * 9} water' for k in range(12)))
    s.say(*(f'summon item {x + 1.5 + k % 38} -59 {1.5 + k // 38 % 38} {{Item:{{id:"minecraft:{ITEMS[k % len(ITEMS)]}",count:64}}}}' for k in range(3000)))

def machines(s, x):
    """600 pairs of hoppers that pass items to and fro, and 200 clocks with wire, lamps and sticky pistons."""
    for k in range(600):
        a, z = x + k % 20 * 3, k // 20 * 2
        s.say(f'setblock {a} -60 {z} hopper[facing=east]', f'setblock {a + 1} -60 {z} hopper[facing=west]')
    s.say(*(f'summon item {x + k % 20 * 3 + .5} -58.9 {k // 20 * 2 + .5} {{Item:{{id:"minecraft:{ITEMS[k % len(ITEMS)]}",count:64}}}}' for k in range(600)))
    for k in range(200):
        a, z = x + 70 + k % 5 * 14, k // 5 * 2
        s.say(f'setblock {a} -60 {z} redstone_lamp', f'fill {a + 1} -60 {z} {a + 3} -60 {z} redstone_wire', f'fill {a + 6} -60 {z} {a + 8} -60 {z} redstone_wire', f'setblock {a + 9} -60 {z} sticky_piston[facing=up]', f'setblock {a + 9} -59 {z} stone',
              f'setblock {a + 4} -60 {z} observer[facing=east]', f'setblock {a + 5} -60 {z} observer[facing=west]')

def everyday(s, w, players=100, x=0):
    jobs = ['walk', 'walk', 'build', 'fight', 'drop']
    for i in range(players // 5):
        for j in jobs:
            w.add(1, j, x + i % 5 * 400, i // 5 * 400, 12)

def animals(s, players=100, x=0):
    for i in range(players // 5):
        s.say(*(f'summon {["cow", "sheep", "pig", "villager"][k % 4]} {x + i % 5 * 400 + k % 5 * 2} -60 {i // 5 * 400 + 5 + k // 5}' for k in range(20)))

def boom(s, x):
    """800 blocks of TNT in stone."""
    s.say(f'fill {x} -60 0 {x + 30} -49 30 stone', f'fill {x + 10} -56 10 {x + 19} -49 19 tnt', f'setblock {x + 15} -48 15 redstone_block')

# name: (flat, spawning, players, building, during the measurement)
SCENES = {
    'everyday': (True, True, everyday, animals, None),
    'crowd': (True, False, lambda s, w: [w.add(n, j, 0, 0, 15) for j, n in (('walk', 40), ('build', 20), ('fight', 30), ('drop', 10))], None, None),
    'mobs': (True, False, lambda s, w: [w.add(5, 'walk', x, -12, 8) for x in (6, 54)], lambda s: pens(s, 0), None),
    'items': (True, False, lambda s, w: w.add(5, 'walk', 20, 60, 8), lambda s: piles(s, 0), None),
    'machines': (True, False, lambda s, w: w.add(5, 'walk', 60, -20, 8), lambda s: machines(s, 0), None),
    'explosions': (True, False, lambda s, w: w.add(5, 'idle', 50, -30, 1), None, lambda s, k: boom(s, k * 40)),
    'flying': (False, True, lambda s, w: w.add(20, 'fly', 0, 0, 1, 150), None, None),
    'together': (True, False, lambda s, w: (everyday(s, w, 50, 3000), w.add(5, 'walk', 6, -12, 8), w.add(5, 'walk', 1020, 60, 8), w.add(5, 'walk', 2060, -20, 8)),
                 lambda s: (animals(s, 50, 3000), pens(s, 0), piles(s, 1000), machines(s, 2000)), None),
}

def scene(name, which, port, a):
    flat, spawning, players, build, during = SCENES[which]
    s = w = None
    try:
        s = Server(name, port, flat, a.java_memory, a.exe)
        s.say(f'gamerule spawn_mobs {str(spawning).lower()}', 'gamerule advance_time false', 'gamerule advance_weather false', 'time set midnight', 'weather clear')
        s.say('gamerule max_entity_cramming 0')
        w = Swarm(port)
        players(s, w)
        total, end = sum(g[1] for g in w.groups), time.time() + 60
        while w.stats()['online'] < total:
            if time.time() > end:
                raise SystemExit(f'{name}: not everybody could join: {w.stats()}\n' + '\n'.join(s.log[-8:]))
            time.sleep(.5)
        w.place(s)
        time.sleep(6 if a.quick else 12)
        if build:
            build(s)
        time.sleep(3)
        w('go')
        time.sleep(12 if a.quick else 45)
        if a.profile and name == 'vc':
            out = subprocess.run(['python', ROOT / 'tools/profile.py', str(s.p.pid), '10', *a.threads.split()], capture_output=True, text=True, encoding='utf8')
            (B / f'profile-{which}.txt').write_text(out.stdout + out.stderr, encoding='utf8')
        errors = [l for l in s.log if re.search(r'Unknown|Incorrect|Expected|cannot|not loaded|Too many', l)]
        w.stats()
        means, high = [], []
        c, t = s.cpu(), time.time()
        for k in range(3 if a.quick else 9):
            if during:
                during(s, k)
            time.sleep(5)
            m = s.ask('tick query', r'per tick: ([\d.]+) ?ms.*?P50: ([\d.]+) ?ms.*?P95: ([\d.]+) ?ms.*?P99: ([\d.]+) ?ms')
            if m:
                means.append(float(m[1]))
                high.append(float(m[4]))
        cpu, seen = (s.cpu() - c) / (time.time() - t), w.stats()
        r = {'server': name, 'scene': which, 'quick': a.quick, 'ms': round(statistics.mean(means), 2) if means else None, 'p99': max(high, default=None), 'tps': seen['tps'], 'longest_20_ticks': seen['longest_20_ticks'],
             'cores': round(cpu, 3), 'memory_mb': s.memory(), 'players': seen, 'errors': errors[:3], 'when': time.strftime('%Y-%m-%d %H:%M')}
        with open(B / 'results.jsonl', 'a') as f:
            f.write(json.dumps(r) + '\n')
        return r
    finally:
        if w:
            w.stop()
        if s:
            s.stop()
            (B / f'last-{name}-{which}.log').write_text('\n'.join(s.log), encoding='utf8')

if __name__ == '__main__':
    p = argparse.ArgumentParser()
    p.add_argument('--servers', default='vc,vanilla,fabric,paper')
    p.add_argument('--scenes', default='all')
    p.add_argument('--quick', action='store_true')
    p.add_argument('--repeat', type=int, default=1)
    p.add_argument('--java-memory', default='6G')
    p.add_argument('--profile', action='store_true', help='also write target/bench/profile-SCENE.txt for Voxspire')
    p.add_argument('--threads', default='', help='"workers" to profile those instead of the ticks')
    p.add_argument('--exe', default=ROOT / 'target/release/voxspire.exe', help='another build of Voxspire')
    p.add_argument('--port', type=int, default=30200)
    a = p.parse_args()
    names, port = a.servers.split(','), a.port
    print(f'{"scene":<11}{"server":<9}{"ms/tick":>9}{"P99":>9}{"TPS":>7}{"20 ticks":>10}{"cores":>7}{"MB":>7}  notes', flush=True)
    for n in range(a.repeat):
        for which in SCENES if a.scenes == 'all' else a.scenes.split(','):
            # Another one begins each time, so that none always gets the warmest computer.
            for name in names[n % len(names):] + names[:n % len(names)]:
                port += 1
                try:
                    r = scene(name, which, port, a)
                    note = f'{r["players"]["failed"]} lost: {r["players"]["failure"][:80]}' if r['players']['failed'] else ''
                    print(f'{which:<11}{name:<9}{r["ms"] or -1:>9.2f}{r["p99"] or -1:>9.1f}{r["tps"]:>7.1f}{r["longest_20_ticks"]:>9.2f}s{r["cores"]:>7.2f}{r["memory_mb"]:>7}  {note} {r["errors"][:1] or ""}', flush=True)
                except (Exception, SystemExit) as e:
                    (B / f'failed-{name}-{which}.txt').write_text(traceback.format_exc(), encoding='utf8')
                    print(f'{which:<11}{name:<9} FAILED {ascii(str(e)[:600])}', flush=True)
