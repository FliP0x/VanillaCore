"""Prints chosen methods of Mojang's classes in a compact form: methods.py <folder> <method,method> [Class ...]"""
import re, sys, pathlib
SRC = pathlib.Path(__file__).resolve().parent.parent / 'reference/26.4.1/source/net/minecraft'
def methods(text):
    """Yields (name, source) for each method or constructor at class level."""
    lines = text.split('\n'); i = 0
    while i < len(lines):
        m = re.match(r'^( {3}| {6})(?!return|if|for|while|switch|else|throw|new|super|this)(?:public |protected |private |static |final |abstract |default |synchronized )*(?:<.*?> )?(?:[\w.<>\[\]@?, ]+ )?(\w+)\(', lines[i])
        if m and not lines[i].rstrip().endswith(';'):
            ind = m.group(1); j = i
            while j < len(lines) and lines[j].rstrip() != ind + '}': j += 1
            yield m.group(2), lines[i:j + 1]; i = j
        i += 1
def compact(src):
    s = '\n'.join(l for l in src if l.strip() and '@Override' not in l)
    for a in ('final ', 'public ', 'protected ', 'this.', 'Direction.', 'BlockState ', 'BlockPos ', 'net.minecraft.'): s = s.replace(a, '')
    s = re.sub(r'\n +', lambda m: '\n' + ' ' * ((len(m.group(0)) - 4) // 3), s)
    return re.sub(r'\n *\}(?=\n|$)', ' }', s)
if __name__ == '__main__':
    folder = SRC / sys.argv[1]; want = sys.argv[2].split(','); only = sys.argv[3:]
    for f in sorted(folder.glob('*.java')):
        if only and f.stem not in only: continue
        got = [compact(s) for n, s in methods(f.read_text('utf8')) if n in want or '*' in want]
        if got:
            ext = re.search(r'class \w+(?:<.*?>)?\s+extends (\w+)', f.read_text('utf8'))
            print(f'## {f.stem} : {ext.group(1) if ext else ""}'); print('\n'.join(got))
