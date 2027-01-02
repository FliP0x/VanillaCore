"""Stops a release that holds anything private or anything of Mojang's: release_check.py <folder>"""
import getpass, io, pathlib, re, subprocess, sys, zipfile
top = pathlib.Path(sys.argv[1]); bad = []
allowed = {'LICENSE.txt', 'LICENSES-OTHERS.txt', 'README.txt', 'restore.bat', 'setup.ps1', 'start.bat', 'voxspire.exe', 'tools/setup.jar', 'client/voxspire-suite.jar', 'client/README.md',
           *(f'paper-support/ours/{n}' for n in ('light.jar', 'small.jar', 'deep.jar', 'make.jar', 'light.txt', 'paper.txt'))}
# Small classes of our own that stand in for some of Mojang's (`java/light/also`).
ours = re.compile(r'(net/minecraft/(SharedConstants(\$Now)?|server/dedicated/DedicatedServer)|com/mojang/logging/LogUtils(\$1)?)\.class|(.*/)?')
found = {f.relative_to(top).as_posix() for f in top.rglob('*') if f.is_file()}
bad += [f'unexpected: {f}' for f in found - allowed] + [f'missing: {f}' for f in allowed - found]
user = re.escape(getpass.getuser().encode())
# Parts of the name in the address that Git signs with.
mail = subprocess.run(['git', 'config', 'user.email'], capture_output=True, text=True).stdout.split('@')[0]
names = [rb'(?i)' + n.encode() for n in re.findall('[A-Za-z]{4,}', mail) if n.lower() != getpass.getuser().lower()]
private = [rb'(?i)[a-z]:[\\/]users[\\/]', rb'(?i)mc-rust', rb'(?i)\\b' + user + rb'\\b', rb'(?i)[\\/]' + user + rb'[\\/]', *names, rb'discord(app)?\.com/api/webhooks/\d', rb'-----BEGIN [A-Z ]*PRIVATE KEY']
def look(name, data):
    for p in private:
        for how, d in (('', data), (' (wide)', data.replace(b'\0', b''))):
            m = re.search(p, d)
            if m:
                bad.append(f'{name}{how}: {d[max(0, m.start() - 40):m.end() + 60]!r}')
                break
    if name.endswith('.jar'):
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            for n in z.namelist():
                if re.match(r'(net/minecraft|com/mojang|assets/minecraft|data/minecraft)', n) and not (name.endswith('small.jar') and ours.fullmatch(n)) or n.endswith(('.nbt', '.ogg')):
                    bad.append(f'{name} holds {n}')
                look(f'{name}!{n}', z.read(n))
for f in sorted(found):
    look(f, (top / f).read_bytes())
print('\n'.join(bad) or f'{len(found)} files checked, nothing private found')
sys.exit(bool(bad))
