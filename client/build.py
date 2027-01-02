"""Builds the client mods into target/. Names on the command line pick some of them. Needs the game and Java from reference/."""
import hashlib, os, pathlib, shutil, subprocess, sys, urllib.parse, urllib.request
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
CACHE = ROOT / 'reference/tools/fabric'
MAVEN = 'https://maven.fabricmc.net/net/fabricmc/'
JARS = {
    'fabric-loader/0.20.1/fabric-loader-0.20.1.jar': 'd0c5a082e07410aaff9de7ab196aa6b4236002870f9ba3ad5c1260fcce5110ad',
    'sponge-mixin/0.17.5+mixin.0.8.7/sponge-mixin-0.17.5+mixin.0.8.7.jar': '03f0065023bfc3045d71bfb99872451d9ad5a0800a5a0dac34ab8c7d5c134f5d',
    'fabric-api/fabric-api-base/2.2.0+d014d2f6ed/fabric-api-base-2.2.0+d014d2f6ed.jar': '2a3fad00ca623efd9637cf37a4aceb08d4d73b45c460993f1530e97529fad1cb',
    'fabric-api/fabric-networking-api-v1/6.4.11+d014d2f6ed/fabric-networking-api-v1-6.4.11+d014d2f6ed.jar': '61ca6a1345f05b2b02844882a3b42b1523ded72b18ed0322824529fcb98bc85b',
    'fabric-api/fabric-key-mapping-api-v1/2.1.5+d014d2f6ed/fabric-key-mapping-api-v1-2.1.5+d014d2f6ed.jar': '77a0a300070c5d84693160cba53fa29b5fc64cbec6d8656889c3d753f0f78209',
    'fabric-api/fabric-lifecycle-events-v1/4.1.16+d014d2f6ed/fabric-lifecycle-events-v1-4.1.16+d014d2f6ed.jar': 'ad64709ca8139daa49b439fafdd76a54486588d2b221d9d1cf42641b7b1dd05b',
    'fabric-api/fabric-rendering-v1/30.0.4+d014d2f6ed/fabric-rendering-v1-30.0.4+d014d2f6ed.jar': '4f3b949c4efc030122a732f5cce6cbeaeb1d0dee0e6bc3f65dc762191e2c16cd',
}

def fetch(path, digest):
    file = CACHE / path.rsplit('/', 1)[1]
    if not file.exists():
        CACHE.mkdir(parents=True, exist_ok=True)
        data = urllib.request.urlopen(MAVEN + urllib.parse.quote(path, safe='/'), timeout=60).read()
        if hashlib.sha256(data).hexdigest() != digest:
            sys.exit(f'{path} is not the expected file')
        file.write_bytes(data)
    return file

java = next((ROOT / 'reference/tools/jdk25').iterdir()) / 'bin'
libs = [fetch(*j) for j in JARS.items()]
game = [ROOT / 'reference/26.4.1/client.jar', *(ROOT / 'reference/26.4.1/unpacked/META-INF/libraries').rglob('*.jar')]
for mod in sys.argv[1:] or [p.parent.name for p in HERE.glob('*/resources')]:
    out = ROOT / f'target/{mod}-classes'
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    # Mixin's annotation processor only matters for games with garbled names.
    done = subprocess.run([java / 'javac.exe', '--release', '25', '-Xlint:deprecation', '-proc:none', '-d', out, '-cp', os.pathsep.join(map(str, libs + game)),
                    *(HERE / mod / 'src').rglob('*.java')])
    if done.returncode:
        sys.exit('not built')
    jar = ROOT / f'target/{"voxspire-suite" if mod == "suite" else "voxspire-" + mod}.jar'
    subprocess.run([java / 'jar.exe', '--create', '--file', jar, '-C', out, '.', '-C', HERE / mod / 'resources', '.'], check=True)
    print('built', jar)
