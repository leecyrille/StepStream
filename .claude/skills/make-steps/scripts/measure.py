"""Measures a chart the way the official In The Groove and DDR charts were measured for this skill.

python3 measure.py SONG.ssc [SONG2.ssc ...]      numbers of every level (compare with reference/patterns.md)
"""
import sys
from collections import Counter
from simfile import read, feet


def pct(v, p): v = sorted(v); return v[min(len(v) - 1, int(p * len(v)))] if v else 0.


def runs(T, gap):
    """(first row, number of rows) of every run of 2 or more rows with no gap above `gap` seconds"""
    o = []; i = 0
    while i < len(T):
        k = i
        while k + 1 < len(T) and T[k + 1] - T[k] <= gap: k += 1
        if k > i: o.append((i, k - i + 1))
        i = k + 1
    return o


def measure(rows):
    n = len(rows); T = [r[0] for r in rows]; B = [r[1] for r in rows]; P = [r[2] for r in rows]; J = [len(p) == 2 for p in P]; m = {}
    if n < 20: return None
    dur = T[-1] - T[0]; m['notes'] = n; m['per second'] = n / dur
    w = [sum(a <= t < a + 4 for t in T) / 4 for a in range(int(T[0]), max(int(T[0]) + 1, int(T[-1]) - 3))]; m['busiest 4 s'] = max(w); m['busy (90%)'] = pct(w, .9); m['calm (10%)'] = pct(w, .1)
    def sub(b): return 4 if abs(b - round(b)) < .01 else 8 if abs(b * 2 - round(b * 2)) < .02 else 16 if abs(b * 4 - round(b * 4)) < .04 else 0
    s = Counter(sub(b) for b in B); m['% on beats'], m['% on 8ths'], m['% on 16ths'], m['% other'] = (100 * s[k] / n for k in (4, 8, 16, 0))
    gaps = sorted(b - a for a, b in zip(T, T[1:])); m['fast gap (5%)'] = pct(gaps, .05)
    # runs: rows closer than 0.225 s ("fast"), and closer than 0.135 s ("16ths at 111 BPM and up")
    for k, g in (('fast', .225), ('very fast', .135)):
        r = runs(T, g); L = [x for _, x in r]; m[f'longest {k} run'] = max(L, default=1); m[f'% in {k} runs of 5+'] = 100 * sum(x for x in L if x >= 5) / n
        m[f'% in {k} bursts of 3-4'] = 100 * sum(x for x in L if x in (3, 4)) / n
    m['longest 8th stream'] = max([1] + [k for k in _streams(B)])
    # jumps
    j = [i for i in range(n) if J[i]]; m['% jumps'] = 100 * len(j) / n; m['hands'] = sum(len(p) > 2 for p in P)
    if j:
        bb = [T[i] - T[i - 1] if i else 9 for i in j]; aa = [T[i + 1] - T[i] if i + 1 < n else 9 for i in j]
        m['jumps inside fast runs'] = sum(a <= .225 and b <= .225 for a, b in zip(bb, aa)); m['jumps right after a fast step'] = sum(a <= .225 < b for a, b in zip(bb, aa))
        m['room before a jump, beats'] = pct([B[i] - B[i - 1] if i else 4 for i in j], .5); m['% jumps on beat 1'] = 100 * sum(abs(B[i] % 4) < .01 for i in j) / len(j)
        m['% jumps on beats 2 and 4'] = 100 * sum(abs(B[i] % 2 - 1) < .01 for i in j) / len(j); m['% jumps off the beat'] = 100 * sum(sub(B[i]) != 4 for i in j) / len(j)
        m['% jumps left+right'] = 100 * sum(P[i] == 'LR' for i in j) / len(j); m['% jumps up+down'] = 100 * sum(P[i] == 'DU' for i in j) / len(j)
        m['% jumps after a jump'] = 100 * sum(i > 0 and J[i - 1] for i in j) / len(j)
        k = [set(P[i]) & set(P[i - 1]) for i in j if J[i - 1] and i]; m['% of those with one shared arrow'] = 100 * sum(len(x) == 1 for x in k) / len(k) if k else 0
    # holds
    h = [(i, q, e) for i, r in enumerate(rows) for q, e in r[3].items()]; m['holds per 100 notes'] = 100 * len(h) / n
    if h: m['hold length, beats'] = pct([e[0] - B[i] for i, _, e in h], .5); m['% holds with steps during'] = 100 * sum(i + 1 < n and T[i + 1] < e[1] - .02 for i, _, e in h) / len(h)
    # movement
    F = feet(rows); c = Counter(e for _, e in F); one = max(1, sum(len(p) == 1 for p in P))
    for k, name in (('crossover', 'crossovers'), ('jack', 'same arrow, same foot'), ('double', 'same foot twice, fast'), ('switch', 'foot switches')): m[f'{name} per 100'] = 100 * c[k] / one
    q = [P[i:i + 4] for i in range(n - 3) if all(len(x) == 1 for x in P[i:i + 4]) and T[i + 3] - T[i] < 1.8]
    if q:
        m['% of 4 that use all 4 arrows'] = 100 * sum(len(set(x)) == 4 for x in q) / len(q); m['% of 4 that go back and forth'] = 100 * sum(x[0] == x[2] != x[1] == x[3] for x in q) / len(q)
    # repetition: this bar against the bars before it
    bars = {}
    for r in rows: bars.setdefault(int(r[1] // 4), []).append((round(r[1] % 4 * 48), r[2]))
    R = {b: tuple(x for x, _ in v) for b, v in bars.items()}; A = {b: tuple(v) for b, v in bars.items()}; mir = str.maketrans('LDUR', 'RUDL')
    for d in (1, 2, 4, 8): k = [b for b in R if b - d in R]; m[f'% bars with the rhythm of {d} back'] = 100 * sum(R[b] == R[b - d] for b in k) / max(1, len(k))
    k = [b for b in R if any(R.get(b - d) == R[b] for d in range(1, 17)) and len(R[b]) > 3]; m['% of repeated rhythms with the same arrows'] = 100 * sum(any(A.get(b - d) == A[b] for d in range(1, 17)) for b in k) / max(1, len(k))
    nb = range(min(R), max(R) + 1); cnt = [len(R.get(b, ())) for b in nb]; m['different bar rhythms, % of bars'] = 100 * len(set(R.values())) / len(R)
    m['% empty bars'] = 100 * sum(x == 0 for x in cnt) / len(cnt); mean = sum(cnt) / len(cnt); m['spread of notes per bar'] = (sum((x - mean) ** 2 for x in cnt) / len(cnt)) ** .5 / mean
    z = len(cnt) // 4 or 1; m['last quarter against the first'] = (sum(cnt[-z:]) + .1) / (sum(cnt[:z]) + .1)
    return m


def _streams(B):
    k = 1
    for a, b in zip(B, B[1:]):
        if abs(b - a - .5) < .01: k += 1
        else: yield k; k = 1
    yield k


if __name__ == '__main__':
    for p in sys.argv[1:]:
        C = [c for c in read(p) if len(c.rows) >= 20]; M = [measure(c.rows) for c in C]; print('\n' + p); print('%-42s' % '' + ''.join('%11s' % c.name[:10] for c in C))
        keys = []
        for m in M: keys += [k for k in m if k not in keys]
        for k in keys: print('%-42s' % k + ''.join('%11s' % ('%.1f' % m[k] if k in m else '-') for m in M))
