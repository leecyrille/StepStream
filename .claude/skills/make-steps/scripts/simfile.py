"""Reads .sm and .ssc files: every dance-single chart as rows of steps in seconds, and which foot takes each step."""
import re

PAN = 'LDUR'


def _tag(s, k):
    m = re.search(r'#' + k + r':([^;]*);', s); return m[1].strip() if m else ''


def _pairs(s): return [tuple(float(v) for v in x.split('=')[:2]) for x in s.replace('\n', '').split(',') if '=' in x]


class Chart:
    """rows: (time in the audio file, beat, arrows such as 'LR', {arrow: (beat, time) a hold ends})"""
    def __init__(self, title, name, meter, rows, time): self.title, self.name, self.meter, self.rows, self.time = title, name, meter, rows, time


def read(path):
    t = open(path, encoding='utf-8-sig', errors='replace').read(); t = re.sub(r'//[^\n]*', '', t).replace('\r', ''); out = []
    parts = re.split(r'#NOTEDATA:[^;]*;', t); head = parts[0]; jobs = []
    if len(parts) > 1:
        for s in parts[1:]: jobs.append((_tag(s, 'STEPSTYPE'), _tag(s, 'DIFFICULTY'), _tag(s, 'METER'), _tag(s, 'NOTES'), s))
    else:
        for m in re.finditer(r'#NOTES:([^;]*);', t):
            f = m[1].split(':'); jobs.append((f[0].strip(), f[2].strip(), f[3].strip(), f[5], ''))
    for kind, name, meter, notes, s in jobs:
        if kind != 'dance-single': continue
        get = lambda k: _tag(s, k) or _tag(head, k)
        bpm = sorted(_pairs(get('BPMS'))); stop = sorted(_pairs(get('STOPS'))); off = float(get('OFFSET') or 0)
        if not bpm or any(v <= 0 for _, v in bpm) or any(v < 0 for _, v in stop) or _pairs(get('WARPS')): continue
        seg = []; at = -off
        for i, (b, v) in enumerate(bpm): seg.append((b, v, at)); at += (bpm[i + 1][0] - b) * 60 / v if i + 1 < len(bpm) else 0
        def time(b, seg=seg, stop=stop):
            q = [x for x in seg if x[0] <= b] or seg[:1]; b0, v, t0 = q[-1]; return t0 + (b - b0) * 60 / v + sum(d for a, d in stop if a < b)
        rows = []; held = {}
        for m, bar in enumerate(notes.split(',')):
            r = [x.strip() for x in bar.split('\n') if len(x.strip()) >= 4]
            for k, x in enumerate(r):
                b = m * 4 + 4 * k / len(r)
                for c in range(4):
                    if x[c] == '3' and c in held: held.pop(c)[PAN[c]] = (b, time(b))
                p = ''.join(PAN[c] for c in range(4) if x[c] in '124')
                if p:
                    e = {}; rows.append((time(b), b, p, e))
                    for c in range(4):
                        if x[c] in '24': held[c] = e
        if rows: out.append(Chart(_tag(head, 'TITLE'), name, meter, rows, time))
    return out


def crossed(f, p): return p == ('R' if f == 0 else 'L')


def feet(rows, fast=.3):
    """The easiest way to step the chart. For each row: a list of (foot, arrow), foot 0 is the left one, and a mark:
    'crossover', 'switch' (other foot on the same arrow), 'jack' (same foot, same arrow), 'double' (same foot twice in a row, fast) or ''."""
    st = {('L', 'R', None): (0., None)}; hold = {}; last = None
    for t, b, p, h in rows:
        gap = 9 if last is None else t - last; last = t; hold = {q: e for q, e in hold.items() if e > t + .01}; new = {}
        for (l, r, lf), (c, back) in st.items():
            opts = []
            if len(p) == 1:
                for f in (0, 1):
                    mine, other = (l, r) if f == 0 else (r, l); k = 0.; e = ''
                    if p == other: k += 8; e = 'switch'
                    if mine in hold and mine != p: k += 12
                    if lf == f:
                        if mine == p: k += 3 if gap < fast else .5; e = 'jack'
                        elif gap < fast: k += 6; e = 'double'
                        else: k += 1
                    if crossed(f, p): k += 1; e = e or 'crossover'
                    if crossed(f, p) and crossed(1 - f, other): k += 20
                    opts.append((p if f == 0 else l, p if f == 1 else r, f, k, e, ((f, p),)))
            else:
                a, z = p[0], p[-1]
                for x, y in ((a, z), (z, a)):
                    k = 4. * (crossed(0, x) or crossed(1, y)) + (x != l) * .2 + (y != r) * .2
                    opts.append((x, y, None, k, '', ((0, x), (1, y))))
            for x, y, f, k, e, who in opts:
                key = (x, y, f)
                if key not in new or c + k < new[key][0]: new[key] = (c + k, (back, who, e))
        st = new
        for q, (_, e) in h.items(): hold[q] = e
    back = min(st.values(), key=lambda v: v[0])[1]; out = []
    while back: out.append((list(back[1]), back[2])); back = back[0]
    return out[::-1]
