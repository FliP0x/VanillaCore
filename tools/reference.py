"""Makes everything the tests compare with, on this computer, from Mojang's own server: python tools/reference.py

It downloads the server from Mojang, unpacks it, lets it write its data and lets it work out the answer files. What is
already there stays, so this can be stopped and run again. Playing needs none of this; that is what setup.ps1 is for."""
import hashlib, json, os, pathlib, shutil, subprocess, sys, urllib.request, zipfile
VERSION = '26.4.1'
ROOT = pathlib.Path(__file__).resolve().parent.parent
REF = ROOT / 'reference' / VERSION
JAVA = str(next((ROOT / 'reference/tools/jdk25').glob('*/bin/java.exe')))
BASH = next((b for b in (os.environ.get('BASH_EXE'), r'C:\Program Files\Git\bin\bash.exe') if b and os.path.exists(b)), 'bash')
MANIFEST = 'https://piston-meta.mojang.com/mc/game/version_manifest_v2.json'

def step(name, done, make):
    """`make` gets a new folder. Its content only counts once it is whole."""
    if done.exists():
        return
    print('making', name, flush=True)
    fresh = REF / f'{name}.new'
    shutil.rmtree(fresh, ignore_errors=True)
    fresh.mkdir(parents=True)
    make(fresh)
    shutil.rmtree(REF / name, ignore_errors=True)
    os.replace(fresh, REF / name)

def load(url):
    with urllib.request.urlopen(urllib.request.Request(url, headers={'User-Agent': 'Voxspire-setup'}), timeout=60) as r:
        return r.read()

def server():
    jar = REF / 'server.jar'
    if jar.exists():
        return jar
    print('downloading the server', flush=True)
    url = next(v['url'] for v in json.loads(load(MANIFEST))['versions'] if v['id'] == VERSION)
    what = json.loads(load(url))['downloads']['server']
    data = load(what['url'])
    if hashlib.sha1(data).hexdigest() != what['sha1']:
        sys.exit('the download is damaged')
    REF.mkdir(parents=True, exist_ok=True)
    (REF / 'server.new').write_bytes(data)
    os.replace(REF / 'server.new', jar)
    return jar

def run(*a, cwd):
    subprocess.run([str(x) for x in a], cwd=cwd, stdin=subprocess.DEVNULL, check=True)

def tool(name, *a):
    run(BASH, ROOT / 'tools/oracle/java.sh', name, *a, cwd=ROOT)

def unpack(to):
    with zipfile.ZipFile(REF / 'server.jar') as z:
        z.extractall(to)

def datagen(to):
    run(JAVA, '-DbundlerMainClass=net.minecraft.data.Main', '-jar', REF / 'server.jar', '--reports', '--server', '--output', 'generated', cwd=to)

def source(to):
    """Only what the server reads: names and buildings. The readable code is not needed for any test."""
    with zipfile.ZipFile(REF / f'unpacked/META-INF/versions/{VERSION}/server-{VERSION}.jar') as z:
        z.extractall(to, [n for n in z.namelist() if n == 'assets/minecraft/lang/en_us.json' or n.startswith('data/minecraft/structure/') and n.endswith('.nbt')])

def gamedata(to):
    for name in ('GameData', 'MapColors', 'RecipeBook', 'Advancements'):
        tool(name, to)
    tool('MobOracle', to / 'mobs.json')

def main():
    server()
    step('unpacked', REF / f'unpacked/META-INF/versions/{VERSION}/server-{VERSION}.jar', unpack)
    step('datagen', REF / 'datagen/generated/reports', datagen)
    step('source', REF / 'source/assets/minecraft/lang/en_us.json', source)
    step('gamedata', REF / 'gamedata/mobs.json', gamedata)
    step('oracle', REF / 'oracle/java_math.bin', lambda to: tool('MathOracle', to))
    sets = REF / 'oracle/sets.txt'
    if not sets.exists():
        lines = subprocess.run([BASH, str(ROOT / 'tools/oracle/java.sh'), 'SetOracle'], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, text=True, check=True).stdout
        sets.write_text(lines)
    # With a part of a name, only those answers.
    run(BASH, ROOT / 'tools/oracle/all.sh', *sys.argv[1:], cwd=ROOT)
    wanted = [l.split()[1] for l in (ROOT / 'tools/oracle/all.sh').read_text('utf8').splitlines() if 'Oracle ' in l and len(l.split()) > 1 and l[0].isupper()]
    missing = [n for n in wanted if (len(sys.argv) < 2 or sys.argv[1] in n) and not list((REF / 'oracle').glob(n + '*'))]
    if missing:
        sys.exit(f'not made: {", ".join(missing)}. The reasons are in {REF / "logs"}')
    print('everything is there')

main()
