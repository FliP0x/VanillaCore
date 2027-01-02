"""Writes the licences of everything others made that is inside the server: credits.py <out.txt>"""
import json, pathlib, re, subprocess, sys
ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = 'x86_64-pc-windows-msvc'
run = lambda *a: subprocess.run(['cargo', *a], cwd=ROOT, capture_output=True, text=True, encoding='utf8', check=True).stdout
used = {tuple(l.split()[:2]) for l in run('tree', '-p', 'vs-server', '-e', 'normal', '--target', TARGET, '--prefix', 'none').splitlines() if l.strip()}
meta = json.loads(run('metadata', '--format-version', '1', '--filter-platform', TARGET))
libs = sorted((p for p in meta['packages'] if p['source'] and (p['name'], 'v' + p['version']) in used), key=lambda p: p['name'])
texts, missing = {}, []
def add(text, who):
    texts.setdefault(re.sub(r'\s+', ' ', text).strip(), [text.strip(), []])[1].append(who)
head = re.findall(r'^// ?(.*)$', (ROOT / 'crates/vs-math/src/intel_libm.rs').read_text('utf8').split('std::arch', 1)[0], re.M)
add('\n'.join(head[2:]), "Intel's math routines, from Android")
for p in libs:
    folder = pathlib.Path(p['manifest_path']).parent
    files = [f for f in folder.rglob('*') if f.is_file() and f.suffix.lower() in ('', '.md', '.txt', '.apache', '.mit') and re.match(r'(LICEN[SC]E|COPYING|NOTICE|COPYRIGHT|UNLICENSE)', f.name.upper())]
    for f in sorted(files):
        add(f.read_text('utf8', 'replace'), f"{p['name']} {p['version']}")
    if not files:
        missing.append(p['name'])
# Parts of one project often leave the text to its main part.
for p in [p for p in libs if p['name'] in missing]:
    kin = [f"{q['name']} {q['version']}" for q in libs if q['license'] == p['license'] and ('LLVM-exception' in p['license'] or q['repository'] and q['repository'] == p['repository']) and q['name'] not in missing]
    for t in [t for t in texts.values() if kin and kin[0] in t[1]]:
        t[1].append(f"{p['name']} {p['version']}")
        if p['name'] in missing:
            missing.remove(p['name'])
apache = next(v for k, v in texts.items() if 'Apache License' in k and 'TERMS AND CONDITIONS' in k)
apache[1].append('Rust standard library (MIT or Apache-2.0, The Rust Project contributors)')
bar = '=' * 78
body = "Voxspire contains the work of others. Thank you! These are their licences.\n\n" + '\n'.join(f"  {p['name']} {p['version']}: {p['license']}" for p in libs) + '\n'
for t, who in texts.values():
    body += f"\n\n{bar}\n{', '.join(sorted(set(who)))}\n{bar}\n\n{t}\n"
pathlib.Path(sys.argv[1]).write_text(body, 'utf8', newline='\r\n')
print(len(libs), 'libraries,', len(texts), 'texts; without a text:', missing)
