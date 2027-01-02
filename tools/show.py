"""Prints chosen classes from the condensed block logic."""
import re, sys
t = open('reference/26.4.1/blocks.txt', encoding='utf8').read()
parts = {p.split(' ')[0]: p for p in re.split(r'(?m)^## ', t)[1:]}
for n in sys.argv[1:]:
    p = parts[n]
    p = re.sub(r'if \(state\.get\(WATERLOGGED\)\) \{\n\s*SCHED_WATER; \}', 'WETTICK;', p)
    print('## ' + p.rstrip())
