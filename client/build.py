"""Builds the client mods into target/. Names on the command line pick some of them. Needs the game and Java from reference/."""
import hashlib, os, pathlib, shutil, subprocess, sys, urllib.parse, urllib.request
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
CACHE = ROOT / 'reference/tools/fabric'
MAVEN = 'https://maven.fabricmc.net/net/fabricmc/'
JARS = {
    'fabric-loader/0.19.5/fabric-loader-0.19.5.jar': '93044e4dd46de5d8136701292f05e868da096d2c9fddb4793e4fdbcc63efc695',
    'sponge-mixin/0.17.5+mixin.0.8.7/sponge-mixin-0.17.5+mixin.0.8.7.jar': '03f0065023bfc3045d71bfb99872451d9ad5a0800a5a0dac34ab8c7d5c134f5d',
    'fabric-api/fabric-api-base/2.2.0+f7acb1155d/fabric-api-base-2.2.0+f7acb1155d.jar': 'df44ef37eff4dc0bc01bfa043e45794c8b8940387f407bc79802d1ee924490ce',
    'fabric-api/fabric-networking-api-v1/6.4.6+4db312d15d/fabric-networking-api-v1-6.4.6+4db312d15d.jar': 'f06f74fcd853b9ef63b5e31104859a49690a02328b6efd6ece760745d6ac09e4',
    'fabric-api/fabric-key-mapping-api-v1/2.1.3+eef706a05d/fabric-key-mapping-api-v1-2.1.3+eef706a05d.jar': '7a9cef0cf43f6c3bf7cdcc2bf97c453ed4c2d6527f639abd6c510d637f31de0c',
    'fabric-api/fabric-lifecycle-events-v1/4.1.13+12f409e25d/fabric-lifecycle-events-v1-4.1.13+12f409e25d.jar': '18d9b530c2c15f3fb64e4272112fbc1c428b460be97391d033225a71ecf5ae95',
    'fabric-api/fabric-rendering-v1/27.3.5+12f409e25d/fabric-rendering-v1-27.3.5+12f409e25d.jar': '6acb5f1c4b4960442f10e57266892f08bee1b7a7f52f033ce76e9b973c05aa87',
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
game = [ROOT / 'reference/26.3/client.jar', *(ROOT / 'reference/26.3/unpacked/META-INF/libraries').rglob('*.jar')]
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
