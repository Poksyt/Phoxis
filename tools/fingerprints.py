"""Makes phoxis/fingerprints.txt from the Discord builds whose addresses are known.

    python tools/fingerprints.py ref=<Discord.exe> new=<Discord.exe> [--check]

tools/addresses.json: {name: {"kind": fn/end/at/rel/to/disp/imm, <build>: rva or [rvas]}} (hex). --check looks each
build up with the fingerprints of the other builds only, and names what doesn't come out right.
"""
import json, os, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)
from phoxis import match

exes = dict(a.split('=', 1) for a in sys.argv[1:] if '=' in a)
table = json.load(open(os.path.join(ROOT, 'tools', 'addresses.json')))
prints = {}
for build, path in exes.items():
    exe = open(path, 'rb').read()
    lines = []
    for name, e in table.items():
        v = e.get(build)
        lines += [f'{name} {e["kind"]} {v}'] if isinstance(v, str) else [f'{name}[{build}{i}] {e["kind"]} {x}' for i, x in enumerate(v or ())]
    prints[build] = [l for l in match.call('phoxis_fingerprint', exe, '\n'.join(lines)).splitlines()]
    for l in prints[build]:
        if l[0] == '!':
            print(build, 'no fingerprint for', l[1:])
    prints[build] = [l for l in prints[build] if l[0] != '!']
open(os.path.join(ROOT, 'phoxis', 'fingerprints.txt'), 'w', newline='\n').write('\n'.join(l for p in prints.values() for l in p) + '\n')

if '--check' in sys.argv:
    for build, path in exes.items():
        exe = open(path, 'rb').read()
        others = '\n'.join(l for b, p in prints.items() if b != build for l in p)
        want = {n: e[build] for n, e in table.items() if build in e and e['kind'] not in ('to', 'disp', 'imm')}  # the others give a value
        lists = {}
        for line in match.call('phoxis_find', exe, others).splitlines():
            name, value = line.split(' ', 1)
            if name.split('[')[0] not in want:
                continue
            if '[' in name:
                lists.setdefault(name.split('[')[0], set()).add(value)
            elif value.split('-')[0] != want[name]:
                print(f'{build}: {name} is {want[name]}, got {value}')
        for name, got in lists.items():
            print(f'{build}: {name} missing {sorted(set(want[name]) - got)} extra {sorted(got - set(want[name]))}')
