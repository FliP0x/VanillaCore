"""Runs the real game with our client mods for tests: hidden window, no sound, own folder, no account.

The files of the game come from Mojang and Fabric and stay in reference/client. What the Modrinth app already has is
taken from there, and only read."""
import hashlib, json, os, pathlib, shutil, socket, subprocess, time, urllib.parse, urllib.request
ROOT = pathlib.Path(__file__).resolve().parent.parent
META = pathlib.Path(os.environ['APPDATA']) / 'ModrinthApp/meta'
GAME, LOADER, API = '26.4.1', '0.20.1', '0.170.1+26.4.1'
MODS = META.parent / f'profiles/Fabric {GAME}/mods'
FILES = ROOT / 'reference/client'
MAVEN = 'https://maven.fabricmc.net/'

def load(url, to, sha1=None):
    """One file, slowly enough that nobody playing on this connection notices, and checked where a sum is known."""
    if not to.exists():
        to.parent.mkdir(parents=True, exist_ok=True)
        part = to.with_name(to.name + '.part')
        subprocess.run(['curl', '-sfL', '--limit-rate', '1M', '-A', 'Voxspire-setup', '-o', str(part), url], check=True)
        if sha1 and hashlib.sha1(part.read_bytes()).hexdigest() != sha1:
            raise SystemExit(f'{url} is damaged')
        os.replace(part, to)
    return to

def ready():
    """The class path, the main class and the name of the list of pictures. Loads what is missing."""
    manifest = 'https://piston-meta.mojang.com/mc/game/version_manifest_v2.json'
    file = FILES / f'{GAME}.json'
    if not file.exists():
        all_ = json.loads(load(manifest, FILES / f'manifest-{GAME}.json').read_text('utf8'))['versions']
        load(next(v['url'] for v in all_ if v['id'] == GAME), file)
    info = json.loads(file.read_text('utf8'))
    fabric = json.loads(load(f'https://meta.fabricmc.net/v2/versions/loader/{GAME}/{LOADER}', FILES / f'fabric-{GAME}-{LOADER}.json').read_text('utf8'))
    path = []
    for l in info['libraries']:
        a = l.get('downloads', {}).get('artifact')
        allowed = not l.get('rules') or any(r['action'] == 'allow' and r.get('os', {}).get('name', 'windows') == 'windows' for r in l['rules'])
        if a and allowed and not l['name'].endswith(('-arm64', '-x86')):
            there = [f for f in (META / 'libraries' / a['path'], ROOT / f'reference/{GAME}/unpacked/META-INF/libraries' / a['path']) if f.exists()]
            path.append(there[0] if there else load(a['url'], FILES / 'libraries' / a['path'], a['sha1']))
    names = [(l['name'], l['url'], l.get('sha1')) for l in fabric['launcherMeta']['libraries']['common']] + [(fabric['loader']['maven'], MAVEN, None)]
    for name, url, sha1 in names:
        group, item, version = name.split(':')
        f = f'{group.replace(".", "/")}/{item}/{version}/{item}-{version}.jar'
        path.append(load(url + urllib.parse.quote(f), FILES / 'libraries' / f, sha1))
    path.append(ROOT / f'reference/{GAME}/client.jar')
    index = info['assetIndex']
    list_ = load(index['url'], FILES / f'assets/indexes/{index["id"]}.json', index['sha1'])
    for name, o in json.loads(list_.read_text('utf8'))['objects'].items():
        part = f'objects/{o["hash"][:2]}/{o["hash"]}'
        to = FILES / 'assets' / part
        # The tests hear nothing, so sounds stay away.
        if name.endswith('.ogg') or to.exists():
            continue
        if (META / 'assets' / part).exists():
            to.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(META / 'assets' / part, to)
        else:
            load(f'https://resources.download.minecraft.net/{o["hash"][:2]}/{o["hash"]}', to, o['hash'])
    main = fabric['launcherMeta']['mainClass']
    return [str(f) for f in path], main['client'] if isinstance(main, dict) else main, index['id']

def fabric_api():
    f = f'net/fabricmc/fabric-api/fabric-api/{API}/fabric-api-{API}.jar'
    return load(MAVEN + urllib.parse.quote(f), FILES / f'fabric-api-{API}.jar')

class Client:
    def __init__(self, folder, port, name='Tester', mods=(), more=(), sessions=None):
        """`mods` are files of our own, `more` words in the names of mods from the player's profile,
        and `sessions` stands in for Mojang (tools/sessions.py)."""
        self.folder = folder = pathlib.Path(folder)
        (folder / 'mods').mkdir(parents=True, exist_ok=True)
        for old in (folder / 'mods').iterdir():
            old.unlink()
        for m in (ROOT / 'target/voxspire-driver.jar', fabric_api(), *mods):
            shutil.copy(m, folder / 'mods')
        for m in MODS.glob('*.jar'):
            if any(w in m.name for w in more):
                shutil.copy(m, folder / 'mods')
        if not (folder / 'options.txt').exists():
            (folder / 'options.txt').write_text('soundCategory_master:0.0\nrenderDistance:4\nmaxFps:20\npauseOnLostFocus:false\nonboardAccessibility:false\ntutorialStep:none\nskipMultiplayerWarning:true\njoinedFirstServer:true\n')
        path, main, index = ready()
        java = next((ROOT / 'reference/tools/jdk25').iterdir()) / 'bin/java.exe'
        work = folder / 'natives'
        work.mkdir(exist_ok=True)
        # Without the first of these, which Mojang's launcher sets too, Java overruns its stack and the game dies now and then.
        args = [java, '-Xmx2G', '-XX:StackShadowPages=32', '-XX:+UnlockDiagnosticVMOptions', '-XX:-UseBASE64Intrinsics', '--enable-native-access=ALL-UNNAMED', '--add-exports', 'java.base/jdk.internal.misc=ALL-UNNAMED', '--sun-misc-unsafe-memory-access=allow',
                f'-Dorg.lwjgl.system.SharedLibraryExtractPath={work}', f'-Djna.tmpdir={work}', f'-Dio.netty.native.workdir={work}', f'-Dvoxspire.driver={port}',
                f'-Dvoxspire.keys={folder / "keys"}', *([f'-Dminecraft.api.discovery.host={sessions}'] if sessions else []), '-cp', os.pathsep.join(path), main, '--username', name, '--version', GAME, '--gameDir', folder,
                '--assetsDir', FILES / 'assets', '--assetIndex', index, '--uuid', '0' * 32, '--accessToken', name if sessions else '0', '--versionType', 'release', '--width', *os.environ.get('VOXSPIRE_SIZE', '854 --height 480').split()]
        if not self.start(args, port):
            code = self.p.poll()
            self.close()
            raise SystemExit(f'the game did not start (exit code {code}), see {folder / "output.txt"}')
        self.s.settimeout(40)
        self.f = self.s.makefile('rw', encoding='utf8', newline='\n')
        self.wait('Title', 60)

    def start(self, args, port):
        self.out = open(self.folder / 'output.txt', 'w', encoding='utf8')
        # Without a real sound device.
        self.p = subprocess.Popen(list(map(str, args)), cwd=self.folder, env={**os.environ, 'ALSOFT_DRIVERS': 'null'}, stdout=self.out, stderr=subprocess.STDOUT,
                                  creationflags=subprocess.CREATE_NO_WINDOW | subprocess.BELOW_NORMAL_PRIORITY_CLASS)
        end = time.time() + 90
        while self.p.poll() is None and time.time() < end:
            try:
                self.s = socket.create_connection(('127.0.0.1', port), 1)
                return True
            except OSError:
                time.sleep(.5)
        return False

    def __call__(self, order):
        self.f.write(order + '\n'); self.f.flush()
        return self.f.readline().rstrip('\n')

    def wait(self, text, seconds=20):
        """Until what is on the screen contains the text."""
        end = time.time() + seconds
        while text not in (now := self('look')):
            if time.time() > end:
                raise AssertionError(f'waited for {text!r}, but there is {now}')
            time.sleep(.2)
        return now

    def close(self):
        try:
            if self.p.poll() is None:
                self.f.close()
                self.s.close()
                self.p.wait(15)
        except Exception:
            self.p.kill()
            self.p.wait()
        self.out.close()
