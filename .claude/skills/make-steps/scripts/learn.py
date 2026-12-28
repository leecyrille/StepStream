"""Counts how charts move from arrow to arrow, by difficulty and speed, into one small table that steps.py draws from.

python3 learn.py RATED.jsonl OUT.json     each line: {"path": song file, "diff": level name, "r": rating from rate_dump}

Only totals over all charts come out (how often "up" follows "left, down" and so on), never a chart or a piece of one.
Left/right and up/down are counted as mirror images of each other. Run it on official packs you own; keep the packs themselves private.
"""
import json, sys
from collections import Counter
from simfile import read

BANDS = (5, 8); GAPS = (.17, .24, .36)      # rating and seconds that split the table: easy, middle, hard; very fast, fast, medium, slow
LR = str.maketrans('LR', 'RL'); UD = str.maketrans('UD', 'DU'); ORDER = 'LDUR'


def flip(s, a, b):
    if a: s = s.translate(LR)
    if b: s = s.translate(UD)
    return ' '.join(''.join(sorted(x, key=ORDER.index)) for x in s.split(' '))


def canon(words): s = ' '.join(words); return min(flip(s, a, b) for a in (0, 1) for b in (0, 1))


def cls(v, cuts): return sum(v > c for c in cuts)


def count(rows, band, C):
    P = [r[2] for r in rows]
    for i in range(1, len(rows)):
        g = cls(rows[i][0] - rows[i - 1][0], GAPS)
        if any(len(p) > 2 for p in P[max(0, i - 3):i + 1]): continue
        for n in (1, 2, 3):
            if i >= n and (n < 3 or all(len(p) == 1 for p in P[i - 3:i + 1])): C[f'{band}{g} ' + canon(P[i - n:i + 1])] += 1


if __name__ == '__main__':
    C = Counter(); files = {}; n = 0
    for line in open(sys.argv[1], encoding='utf-8'): d = json.loads(line); files.setdefault(d['path'], {})[d['diff']] = d['r']
    for p, want in files.items():
        for c in read(p):
            if c.name in want: count(c.rows, cls(want[c.name], BANDS), C); n += 1
    keep = {k: v for k, v in sorted(C.items()) if v >= 5}
    json.dump(dict(charts=n, songs=len(files), counts=keep), open(sys.argv[2], 'w'), separators=(',', ':')); print(n, 'charts', len(files), 'songs', len(keep), 'numbers')
