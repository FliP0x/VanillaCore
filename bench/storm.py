"""A long run of everything at once on Voxspire, to find leaks, crashes, lost items and slow moments.

    python bench/storm.py [--minutes 30] [--cycle 10] [--kill-every 3] [--world flat|natural] [--port 30500] [--out FOLDER]

The same world is used over and over: after each cycle the server is stopped, or killed in every third one, and has to
come back. Besides the crowd of bench/run.py, a few players trade, shop, craft from chests, die, travel and fell trees.
After every round their things are counted: nothing may get lost or appear.
"""
import argparse, json, pathlib, random, re, shutil, subprocess, sys, threading, time, traceback
ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT / 'tools'), str(ROOT / 'bench')]
import run as bench
from bot import Bot
X = -4000

class Trouble(Exception):
    pass

def items(p):
    """What a player carries, by name. Only sensible while no window is open."""
    out = {}
    for k, n, i in re.findall(r'(\d+)=(\d+)\*([a-z_]+)', p('slots')):
        if int(k) < 46:
            out[i] = out.get(i, 0) + int(n)
    return out

def both(a, b, *what):
    x, y = items(a), items(b)
    return tuple(x.get(i, 0) + y.get(i, 0) for i in what)

class Work(threading.Thread):
    """Two players who repeat one thing until told to stop."""
    def __init__(self, storm, name, x):
        super().__init__(daemon=True)
        self.storm, self.job, self.x, self.done, self.rounds, self.stop = storm, name, x, False, 0, False
        self.rng = random.Random(name)

    def say(self, p, line, wait=.3):
        k = len(str(p('chat')))
        p('cmd ' + line)
        time.sleep(wait)
        return str(p('chat'))[max(0, k - 2):]

    def run(self):
        for _ in range(5):
            if not self.stop:
                self.once()
        self.done = True

    def once(self):
        a = b = None
        try:
            # Many start at once, beside everything else.
            a, b = Bot(view=4, wait=400), Bot(view=4, wait=400)
            for p, n in ((a, 'A'), (b, 'B')):
                p(f'join {self.storm.port} {self.job}{n}')
                # This helper goes to the spawn afterwards.
                p('until_chunks 9')
            x = self.x
            for p, n, dx in ((a, 'A', .5), (b, 'B', 2.5)):
                # Somebody may have left while dead.
                p('respawn'), time.sleep(.3)
                self.say(p, f'clear {self.job}{n}'), self.say(p, 'gamemode survival')
                self.say(p, f'effect give {self.job}{n} resistance infinite 4')
                self.say(p, f'tp {x + dx} -60 0.5')
                self.until(lambda: p(f'block {x} -61 0') != 'unloaded')
            # Creepers in the night would blow up what is tested here, so nothing spawns nearby.
            for z in (-30, 20):
                self.say(a, f'fill {x - 45} -61 {z} {x + 45} -61 {z + 49} glowstone')
            self.say(a, f'kill @e[type=!player,distance=..60]')
            # Things lie around at the spawn.
            self.say(a, f'clear {self.job}A'), self.say(b, f'clear {self.job}B')
            getattr(self, 'begin_' + self.job, lambda *_: None)(a, b)
            while not self.stop:
                getattr(self, self.job)(a, b)
                self.rounds += 1
        except Exception as e:
            if not self.stop:
                self.storm.trouble(f'{self.job} after {self.rounds} rounds: {e!r}'[:1500])
                (self.storm.out / 'trace.txt').open('a', encoding='utf8').write(traceback.format_exc() + '\n')
        finally:
            for p in (a, b):
                try:
                    p.close()
                except Exception:
                    pass

    def until(self, what, seconds=8):
        """Waits for something that takes as long as it takes."""
        end = time.time() + seconds
        while time.time() < end:
            v = what()
            if v:
                return v
            time.sleep(.1)
        return what()

    def same(self, what, now, want):
        if now != want:
            raise Trouble(f'{what}: {now} instead of {want}')

    def begin_trade(self, a, b):
        self.say(a, 'give tradeA diamond 60'), self.say(b, 'give tradeB emerald 60')

    def trade(self, a, b):
        self.say(a, 'trade tradeB', .15), self.say(b, 'trade tradeA', .3)
        for p in (a, b):
            for k in self.rng.sample(range(45, 81), 12):
                p(f'click {k} 0 QUICK_MOVE')
            # Trying to cheat.
            p(f'click {self.rng.randrange(18)} {self.rng.randrange(9)} SWAP'), p(f'click {self.rng.randrange(18)} 1 THROW')
        time.sleep(self.rng.choice([.1, 1.7, 1.7]))
        a('click 22 0')
        time.sleep(self.rng.random() * .1)
        if self.rng.random() < .3:
            b(f'click {self.rng.randrange(27, 45)} 0 QUICK_MOVE')
        b('click 22 0')
        time.sleep(.3)
        a('close'), b('close')
        time.sleep(.3)
        self.same('traded', both(a, b, 'diamond', 'emerald'), (60, 60))

    def begin_shop(self, a, b):
        x = self.x
        for l in (f'setblock {x} -60 2 air', f'setblock {x} -60 2 chest[facing=north]', 'oclaims claim', 'give shopA diamond 64', 'give shopA diamond 3', 'give shopA emerald 64'):
            self.say(a, l)
        self.say(b, 'give shopB emerald 60')
        a(f'use {x} -60 2 up'), self.until(lambda: '9x3' in a('menu') and re.search(r'\b54=64\*diamond', a('slots')))
        a('click 54 0 QUICK_MOVE')
        if not self.until(lambda: re.search(r'\b0=64\*diamond', a('slots'))):
            raise Trouble(f'the chest does not take the diamonds: {a("menu")} {a("slots")[:400]}')
        time.sleep(.2), self.say(a, 'shop')
        t = a('slots')
        d, e = re.findall(r'(\d+)=3\*diamond', t), re.findall(r'(\d+)=64\*emerald', t)
        if not d or not e:
            raise Trouble(f'no window for the shop: {a("menu")} {t[:600]} {a("chat")[-500:]}')
        d, e = [i for i in d if int(i) > 53], [i for i in e if int(i) > 53]
        if not d or not e:
            raise Trouble(f'things are missing: {a("menu")} {t} at {a("me")}, {a(f"block {x} -60 2")}, {str(a("chat"))[-700:]} {a("hints")}')
        a(f'click {d[0]} 0 QUICK_MOVE'), a(f'click {e[0]} 0 QUICK_MOVE')
        for _ in range(59):
            a('click 2 1')
        a('click 49 0'), time.sleep(.3), a('close')
        self.say(a, 'clear shopA')
        time.sleep(1.2)

    def shop(self, a, b):
        """Buys everything, then the owner takes it back out."""
        x = self.x
        b(f'use {x} -60 2 up')
        if not self.until(lambda: 'merchant' in b('menu')):
            raise Trouble(f'no window for customers: {b("menu")} {b("hints")} {b("me")}')
        time.sleep(.1), b('deal 0'), time.sleep(.2)
        b('click 2 0' if self.rng.random() < .5 else 'click 2 0 QUICK_MOVE'), time.sleep(.2), b('close'), time.sleep(.3)
        a(f'use {x} -60 2 up')
        if not self.until(lambda: '9x3' in a('menu')):
            raise Trouble(f'the owner cannot open the chest: {a("menu")} {a("hints")} {a("me")}')
        time.sleep(.1)
        t = {}
        for k, n, i in re.findall(r'(\d+)=(\d+)\*([a-z_]+)', a('slots')):
            if int(k) < 27:
                t[i] = t.get(i, 0) + int(n)
        a('close')
        i = items(b)
        self.same('shop', (t.get('diamond', 0) + i.get('diamond', 0), t.get('emerald', 0) + i.get('emerald', 0)), (64, 60))
        if i.get('emerald', 0) < 5:
            # Start again with a full chest.
            self.say(b, 'clear shopB'), self.say(a, f'setblock {x} -60 2 air'), time.sleep(.2), self.say(a, 'kill @e[type=item,distance=..6]')
            self.begin_shop(a, b)

    def begin_craft(self, a, b):
        x = self.x
        for l in (f'setblock {x} -60 2 air', f'setblock {x + 3} -60 2 air', f'setblock {x} -60 2 barrel', f'setblock {x + 3} -60 2 barrel', 'oclaims claim', 'clear craftA', 'kill @e[type=item,distance=..8]', 'give craftA oak_log 64', 'give craftA oak_log 64'):
            self.say(a, l)
        for dx in (0, 3):
            a(f'use {x + dx} -60 2 up'), time.sleep(.3), a(f'click {54 if dx == 0 else 55} 0 QUICK_MOVE'), time.sleep(.2), a('close'), time.sleep(.2)
        a('map 0005')
        self.logs = 128

    def craft(self, a, b):
        n = self.rng.choice([1, 2, 3, 5, 16])
        a('map 11010a6f616b5f706c616e6b73' + f'{n:02x}'), a('map 11000a6f616b5f706c616e6b7301'), time.sleep(.35)
        d = bytes.fromhex(a('heard 20'))
        k = 1 + d[0]
        k += 2
        k += 1 + d[k]
        most, s = 0, 0
        while True:
            most |= (d[k] & 127) << s
            s, k = s + 7, k + 1
            if d[k - 1] < 128:
                break
        planks = items(a).get('oak_planks', 0)
        self.same('logs and planks', most * 4 + planks, self.logs * 4)
        if most < 20:
            self.begin_craft(a, b)

    def grave(self, a, b):
        x = self.x
        self.say(a, 'clear graveA'), self.say(a, 'give graveA diamond 5'), self.say(a, 'give graveA iron_sword'), self.say(a, 'give graveA prismarine 40')
        mine = lambda p: {k: v for k, v in items(p).items() if k in ('diamond', 'iron_sword', 'prismarine')}
        want = mine(a)
        a('cmd kill graveA'), time.sleep(.4), a('respawn'), time.sleep(.5)
        self.same('after death', mine(a), {})
        self.say(b, f'tp {x + .5} -60 0.5'), time.sleep(.4)
        self.same('of others', mine(b), {})
        self.say(b, f'tp {x + 9.5} -60 0.5')
        self.say(a, f'tp {x + .5} -60 0.5'), self.until(lambda: mine(a) == want)
        if mine(a) != want:
            there = self.say(b, 'kill @e[type=item_display,distance=..30]', 1)
            raise Trouble(f'not back: {mine(a)} instead of {want} at {a("me")}, floating things: {there[-60:]}, seen {a("entities")[:900]}')

    def begin_way(self, a, b):
        x = self.x
        for p, dz in ((a, 2), (b, 42)):
            self.say(p, f'tp {x + .5} -60 {dz - 1.5}'), p('held 8'), time.sleep(.6)
            self.say(p, f'setblock {x} -60 {dz} lodestone'), p(f'use {x} -60 {dz} up'), time.sleep(.3)
            p('custom voxspire:name_stone {name:"Way %d"}' % dz), time.sleep(.5)
            self.say(p, 'sethome one')
        self.go = {}
        for here in (42, 2):
            a(f'cmd tp {x + .5} -60 {here - 1.5}'), time.sleep(1), a(f'use {x} -60 {here} up'), time.sleep(.5)
            self.go.update({'voxspire:stone/' + k.split('/')[-1]: v for v, k in re.findall(r'label=literal\{(Way \d+)[^}]*\}.*?id=(voxspire:stone/\d+)', a('dialog'))})

    def way(self, a, b):
        x = self.x
        for id_, name in self.go.items():
            z = int(name.split()[1])
            self.say(a, f'tp {x + .5} -60 {(42 if z == 2 else 2) - 1.5}'), a('custom ' + id_)
            if not self.until(lambda: abs(float(a('me').split()[2]) - z - .5) < 1):
                raise Trouble(f'travelled to {a("me")} instead of {name}: {a("hints")}')
        self.say(b, 'home one', .5), self.say(a, 'tpa wayB'), self.say(b, 'tpaccept', .5), self.say(a, 'back', .5)

    def begin_fell(self, a, b):
        a('map 0005'), a('map 0f01'), self.say(a, 'give fellA diamond_axe')

    def fell(self, a, b):
        x, h = self.x, self.rng.randrange(4, 8)
        for y in range(h):
            a(f'cmd setblock {x + 3} {y - 60} 0 oak_log')
        a(f'cmd setblock {x + 3} {h - 60} 0 oak_leaves[distance=1]'), time.sleep(.15), a('held 0')
        a(f'dig start_destroy_block {x + 3} -60 0'), time.sleep(.7), a(f'dig stop_destroy_block {x + 3} -60 0')
        self.until(lambda: not any('log' in a(f'block {x + 3} {y - 60} 0') for y in range(h)))
        left = [a(f'block {x + 3} {y - 60} 0') for y in range(h)]
        if any('log' in l for l in left):
            raise Trouble(f'tree stands: {left}')
        self.say(a, 'kill @e[type=item,distance=..9]')
        if self.rounds % 30 == 29:
            self.say(a, 'clear fellA'), self.say(a, 'give fellA diamond_axe')

    def comer(self, a, b):
        """Joins and leaves."""
        a('leave'), time.sleep(self.rng.random())
        a(f'join {self.storm.port} comerA'), time.sleep(.5)
        self.say(a, f'tp {self.x + self.rng.randrange(-200, 200)} -60 {self.rng.randrange(-200, 200)}')

class Storm:
    def __init__(self, a):
        self.a, self.port, self.out = a, a.port, pathlib.Path(a.out).resolve()
        self.flat = a.world == 'flat'
        shutil.rmtree(self.out, ignore_errors=True)
        self.out.mkdir(parents=True)
        self.settings = self.out / 'settings.json'
        self.settings.write_text(json.dumps(dict(view_distance=10, simulation_distance=10, graves=True, travel_wait=0, travel_pause=0, backup_minutes=5, lag_guard=not a.no_guard, home_limit=5)))
        self.troubles, self.samples, self.rounds = [], [], {}

    def note(self, t):
        t = time.strftime('%H:%M:%S ') + t
        print(t, flush=True)
        with open(self.out / 'storm.txt', 'a', encoding='utf8') as f:
            f.write(t + '\n')

    def trouble(self, t):
        self.troubles.append(t)
        self.note('TROUBLE ' + t)

    def server(self):
        s = bench.Server.__new__(bench.Server)
        s.name, s.dir, s.log = 'vc', self.out, []
        args = [self.a.exe, '--listen', f'127.0.0.1:{self.port}', '--data', ROOT / 'reference/26.4.1', '--world', self.out / 'world', '--settings-file', self.settings, '--seed', 4711, '--accounts', 'false', '--flat', str(self.flat).lower()]
        s.p = bench.start(args, self.out, self.a.cpus)
        ready = threading.Event()
        def read():
            with open(self.out / 'server.txt', 'a', encoding='utf8') as f:
                for l in s.p.stdout:
                    s.log.append(l.rstrip())
                    f.write(l)
                    f.flush()
                    if 'listening on' in l:
                        ready.set()
                    if re.search(r'WARN|panick|BROKEN|CANNOT|ERROR', l) and 'forcibly closed' not in l and 'slow tick' not in l:
                        self.trouble('server: ' + l.strip()[:400])
        threading.Thread(target=read, daemon=True).start()
        t = time.time()
        while not ready.wait(.1):
            if s.p.poll() is not None or time.time() - t > 180:
                raise Trouble('the server did not start: ' + '\n'.join(s.log[-9:]))
        self.note(f'server up after {time.time() - t:.1f} s')
        return s

    def cycle(self, n, minutes, kill):
        s = self.server()
        w = bench.Swarm(self.port)
        jobs = []
        try:
            s.say('gamerule advance_weather false', 'gamerule max_entity_cramming 24')
            if n % 2 and minutes < 20:
                # Short rounds would never get to see a night.
                s.say('time set 12000')
            if self.flat:
                bench.everyday(s, w, self.a.players)
                w.add(5, 'walk', 6, -1012, 8)
            else:
                w.add(self.a.players, 'fly', 0, 0, 1, 150)
            total, end = sum(g[1] for g in w.groups), time.time() + 60
            while w.stats()['online'] < total and time.time() < end:
                time.sleep(.5)
            w.place(s)
            time.sleep(5)
            if self.flat and n == 0:
                bench.animals(s, self.a.players)
                bench.machines(s, 2000)
                w.add(5, 'walk', 2060, -20, 8)
            w('go')
            if self.flat:
                jobs = [Work(self, j, X + i * 100) for i, j in enumerate(('trade', 'shop', 'craft', 'grave', 'way', 'fell', 'comer'))]
                [j.start() for j in jobs]
            end, k, c, t = time.time() + minutes * 60, 0, s.cpu(), time.time()
            while time.time() < end and s.p.poll() is None:
                time.sleep(20)
                k += 1
                if self.flat and k % 3 == 0:
                    bench.boom(s, 8000)
                m = s.ask('tick query', r'per tick: ([\d.]+) ?ms.*?P50: ([\d.]+) ?ms.*?P95: ([\d.]+) ?ms.*?P99: ([\d.]+) ?ms', 60)
                seen, c2, t2 = w.stats(), s.cpu(), time.time()
                r = dict(cycle=n, at=round(time.time()), ms=float(m[1]) if m else None, p99=float(m[4]) if m else None, tps=seen['tps'], longest=seen['longest_20_ticks'], cores=round((c2 - c) / (t2 - t), 2), mb=s.memory(), online=seen['online'], failed=seen['failed'], failure=seen['failure'][:200])
                c, t = c2, t2
                self.samples.append(r)
                with open(self.out / 'samples.jsonl', 'a') as f:
                    f.write(json.dumps(r) + '\n')
                if not m:
                    self.trouble('no answer to a question for a minute')
                if k % 6 == 0:
                    self.note(f'{r["ms"]} ms, P99 {r["p99"]}, {r["tps"]} TPS, longest second {r["longest"]}, {r["cores"]} cores, {r["mb"]} MB, {r["online"]} online, {r["failed"]} lost {r["failure"][:100]} | ' + ' '.join(f'{j.job}:{j.rounds}{"!" if j.done else ""}' for j in jobs))
            if s.p.poll() is not None:
                raise Trouble(f'the server ended by itself with {s.p.returncode}: ' + '\n'.join(s.log[-30:]))
        finally:
            for j in jobs:
                j.stop = True
            for j in jobs:
                j.join(20)
                self.rounds[j.job] = self.rounds.get(j.job, 0) + j.rounds
            w.stop()
            t = time.time()
            if s.p.poll() is not None:
                self.trouble(f'the server ended by itself with {s.p.returncode & 0xffffffff:#010x}')
            elif kill:
                s.p.kill()
                s.p.wait()
            else:
                try:
                    s.say('stop')
                    s.p.wait(400)
                except (OSError, subprocess.TimeoutExpired):
                    self.trouble('does not stop')
                    s.stop()
                if s.p.returncode:
                    self.trouble(f'ended with {s.p.returncode}')
            self.note(f'cycle {n}: {"killed" if kill else f"stopped in {time.time() - t:.1f} s"}')

    def run(self):
        end, n = time.time() + self.a.minutes * 60, 0
        while time.time() < end and len([t for t in self.troubles if 'behind and skips' not in t]) < 60:
            try:
                self.cycle(n, min(self.a.cycle, max(1, (end - time.time()) / 60)), self.a.kill_every and n % self.a.kill_every == self.a.kill_every - 1)
            except Exception as e:
                self.trouble(repr(e)[:3000])
                (self.out / 'trace.txt').open('a', encoding='utf8').write(traceback.format_exc() + '\n')
            n += 1
        ms = sorted(r['ms'] for r in self.samples if r['ms'] is not None)
        for j, k in self.rounds.items():
            if not k:
                self.note(f'NOT TESTED: {j} never got through a round')
        self.note(f'Rounds: {self.rounds}')
        self.note(f'DONE after {n} cycles, {len(self.troubles)} troubles, median {ms[len(ms) // 2] if ms else 0} ms, worst P99 {max((r["p99"] or 0 for r in self.samples), default=0)}, longest second {max((r["longest"] for r in self.samples), default=0)}, most memory {max((r["mb"] for r in self.samples), default=0)} MB')

if __name__ == '__main__':
    p = argparse.ArgumentParser()
    p.add_argument('--minutes', type=float, default=30)
    p.add_argument('--cycle', type=float, default=10)
    p.add_argument('--kill-every', type=int, default=3)
    p.add_argument('--players', type=int, default=100)
    p.add_argument('--world', default='flat', choices=['flat', 'natural'])
    p.add_argument('--no-guard', action='store_true')
    p.add_argument('--port', type=int, default=30500)
    p.add_argument('--cpus', type=lambda t: int(t, 16), default=bench.SERVER_CPUS)
    p.add_argument('--player-cpus', type=lambda t: int(t, 16), default=bench.PLAYER_CPUS)
    p.add_argument('--exe', default=str(ROOT / 'target/release/voxspire.exe'))
    p.add_argument('--out', default=str(ROOT / 'target/storm'))
    a = p.parse_args()
    bench.PLAYER_CPUS = a.player_cpus
    Storm(a).run()
