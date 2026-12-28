"""Runs the real game with our client mods for tests: hidden window, no sound, own folder, no account.

Uses the files that the Modrinth app has downloaded for Fabric 26.3 and only reads them."""
import json, os, pathlib, shutil, socket, subprocess, time
ROOT = pathlib.Path(__file__).resolve().parent.parent
META = pathlib.Path(os.environ['APPDATA']) / 'ModrinthApp/meta'
MODS = META.parent / 'profiles/Fabric 26.3/mods'

class Client:
    def __init__(self, folder, port, name='Tester', mods=(), more=()):
        """`mods` are files of our own, `more` words in the names of mods from the player's profile."""
        self.folder = folder = pathlib.Path(folder)
        (folder / 'mods').mkdir(parents=True, exist_ok=True)
        for old in (folder / 'mods').iterdir():
            old.unlink()
        for m in (ROOT / 'target/voxspire-driver.jar', *mods):
            shutil.copy(m, folder / 'mods')
        for m in MODS.glob('*.jar'):
            if any(w in m.name for w in ('fabric-api', *more)):
                shutil.copy(m, folder / 'mods')
        if not (folder / 'options.txt').exists():
            (folder / 'options.txt').write_text('soundCategory_master:0.0\nrenderDistance:4\nmaxFps:20\npauseOnLostFocus:false\nonboardAccessibility:false\ntutorialStep:none\nskipMultiplayerWarning:true\njoinedFirstServer:true\n')
        info = json.loads(next((META / 'versions').glob('26.3-*/26.3-*.json')).read_text(encoding='utf8'))
        path = []
        for l in info['libraries']:
            allowed = not l.get('rules')
            for r in l.get('rules') or []:
                if r.get('os', {}).get('name', 'windows') == 'windows' and not r.get('os', {}).get('arch'):
                    allowed = r['action'] == 'allow'
            group, item, version, *kind = l['name'].split(':')
            f = META / 'libraries' / group.replace('.', '/') / item / version / ('-'.join([item, version, *kind]) + '.jar')
            if allowed and f.exists():
                path.append(str(f))
        path.append(str(next((META / 'versions').glob('26.3-*/26.3-*.jar'))))
        java = next((ROOT / 'reference/tools/jdk25').iterdir()) / 'bin/java.exe'
        work = folder / 'natives'
        work.mkdir(exist_ok=True)
        # Without the first of these, which Mojang's launcher sets too, Java overruns its stack and the game dies now and then.
        args = [java, '-Xmx2G', '-XX:StackShadowPages=32', '-XX:+UnlockDiagnosticVMOptions', '-XX:-UseBASE64Intrinsics', '--enable-native-access=ALL-UNNAMED', '--add-exports', 'java.base/jdk.internal.misc=ALL-UNNAMED', '--sun-misc-unsafe-memory-access=allow',
                f'-Dorg.lwjgl.system.SharedLibraryExtractPath={work}', f'-Djna.tmpdir={work}', f'-Dio.netty.native.workdir={work}', f'-Dvoxspire.driver={port}',
                f'-Dvoxspire.keys={folder / "keys"}', '-cp', os.pathsep.join(path), info['mainClass'], '--username', name, '--version', '26.3', '--gameDir', folder,
                '--assetsDir', META / 'assets', '--assetIndex', info['assetIndex']['id'], '--uuid', '0' * 32, '--accessToken', '0', '--versionType', 'release', '--width', *os.environ.get('VOXSPIRE_SIZE', '854 --height 480').split()]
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
