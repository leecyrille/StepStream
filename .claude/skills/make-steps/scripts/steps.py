"""Turns written rhythms into charts: picks the arrows, checks how they feel to step, writes the .ssc file.

A bar is 16 characters, one for each 16th note:   . nothing   x step   X jump   h held step   H held jump
A hold written as h or H lasts until just before the next step. Rows can also carry an exact hold length or exact arrows (class Row).

The arrows come from reference/arrows.json: how often official charts of that difficulty go from one arrow to the next at that speed.
On top of that sit rules about feet: no foot twice in a row when it is fast, no foot switches, never both feet crossed, and so on.
"""
import json, math, os, random
from functools import lru_cache
from learn import BANDS, GAPS, canon, cls, flip

HERE = os.path.dirname(os.path.abspath(__file__)); ON = 'xXhH'; SINGLES = tuple('LDUR'); JUMPS = ('LR', 'DU', 'LD', 'LU', 'DR', 'UR'); PAN = 'LDUR'
_T = None


class Row:
    """slot: 16ths from the start. jump: two arrows. hold: length in 16ths or 0. fixed: exact arrows such as 'L' or 'LR', kept as they are."""
    __slots__ = ('slot', 'jump', 'hold', 'fixed', 'arrows', 'feet')
    def __init__(self, slot, jump=False, hold=0, fixed=None): self.slot, self.jump, self.hold, self.fixed, self.arrows, self.feet = slot, jump, hold, fixed, fixed, None
    def copy(self): r = Row(self.slot, self.jump, self.hold, self.fixed); r.arrows, r.feet = self.arrows, self.feet; return r


def parse(bars, longest=12):
    s = ''.join(bars); assert len(s) % 16 == 0 and all(len(b) == 16 for b in bars), [b for b in bars if len(b) != 16]; at = [i for i, c in enumerate(s) if c in ON]; out = []
    for i, k in enumerate(at):
        n = at[i + 1] if i + 1 < len(at) else k + 14; out.append(Row(k, s[k] in 'XH', max(1, min(n - k - 2, longest)) if s[k] in 'hH' else 0))
    return out


def tidy(rows, sec, during=.32):
    """Shortens holds that would run into something: a jump, another hold, or steps too fast for one foot."""
    out = [r.copy() for r in rows]
    for i, r in enumerate(out):
        k = i + 1
        while r.hold and k < len(out) and out[k].slot <= r.slot + r.hold:
            if r.jump or len(out[k].arrows or '') > 1 or out[k].jump or out[k].hold or sec(out[k].slot) - sec(out[k - 1].slot) < during: r.hold = out[k].slot - r.slot - 1; break
            k += 1
        if r.hold < 2 or (k < len(out) and k > i + 1 and sec(out[k].slot) - sec(out[k - 1].slot) < .16): r.hold = 0
    return out


def table():
    global _T
    if _T is None: _T = json.load(open(os.path.join(HERE, '..', 'reference', 'arrows.json')))['counts']
    return _T


@lru_cache(None)
def _n(key, words): return table().get(f'{key} ' + canon(words), 0) / len({flip(' '.join(words), a, b) for a in (0, 1) for b in (0, 1)})


@lru_cache(None)
def surprise(key, before, w):
    """-log of how likely official charts make `w` the next arrow after the arrows `before`"""
    kind = SINGLES if len(w) == 1 else JUMPS; p = {k: 1 / len(kind) for k in kind}
    for n, trust in ((1, 4), (2, 12), (3, 25)):
        c = before[-n:]
        if len(c) < n or (n == 3 and any(len(x) != 1 for x in c + (w,))): break
        q = {k: _n(key, c + (k,)) for k in kind}; tot = sum(q.values()); p = {k: (q[k] + trust * p[k]) / (tot + trust) for k in kind}
    return -math.log(max(p[w], 1e-4))


def gumbel(rng): return -math.log(-math.log(rng.random() * .998 + .001))


def crossed(f, p): return p == ('R' if f == 0 else 'L')


def arrows(rows, sec, rating, seed=0, crossovers=None, loose=.8, again=None, width=70):
    """Gives every row its arrows and feet. sec: function from slot to seconds. rating: the level aimed for. crossovers: price of one (lower: more).
    loose: how far it may stray from the likeliest arrows, so that charts are not all the same. again: price of the same arrow twice
    with the same foot where there is time for it (lower: more). Bars with the same rhythm lean towards the same arrows."""
    rng = random.Random(seed); bars = {}; band = cls(rating, BANDS); cross = crossovers if crossovers is not None else 9 if rating < 4.6 else 3 if rating < 6.5 else 0.
    again = again if again is not None else .8 if rating < 2.5 else .7 if rating < 4.6 else -.4 if rating < 6.5 else -.9
    pinch = 3. if rating > 5 else 1.; beam = [(0., 'L', 'R', None, (), None, None)]; T = [sec(r.slot) for r in rows]     # cost, left, right, last foot, last arrows, held (foot, until), trail
    for r in rows: bars.setdefault(r.slot // 16, []).append((r.slot % 16, r.jump))
    for i, r in enumerate(rows):
        gap = T[i] - T[i - 1] if i else 9.; key = f'{band}{cls(gap, GAPS)}'; best = {}; rel = sec(r.slot + r.hold) if r.hold else 0
        words = (r.fixed,) if r.fixed else JUMPS if r.jump else SINGLES; tune = random.Random(f'{seed} {r.slot // 256} {bars[r.slot // 16]} {r.slot % 16}')
        noise = {w: loose * (.6 * gumbel(rng) + .6 * gumbel(tune)) for w in words}
        for c, l, q, lf, past, held, trail in beam:
            if held and held[1] < T[i] - .02: held = None
            jumped = past and len(past[-1]) > 1
            for w in words:
                if held and (len(w) > 1 or w == (l if held[0] == 0 else q)): continue
                k0 = c - noise[w] + (.25 if len(w) == 1 and len(set(past[-3:] + (w,))) == 4 else (.3 if rating > 6.5 else .9) if len(past) > 2 and w == past[-2] != past[-1] == past[-3] else 0) + (surprise(key, past, w) if len(w) < 3 and past and len(past[-1]) < 3 else 0); opts = []
                if len(w) == 1:
                    for f in (0, 1):
                        mine, other = (l, q) if f == 0 else (q, l); k = 0.
                        if held and held[0] == f: continue
                        if w == other: k += 14
                        if lf == f:
                            if held: k += 0 if gap > .32 else 9
                            elif mine == w: k += again if gap > .3 else 7
                            else: k += 11 if gap < .3 else 5 if gap < .5 else 2.5 if gap < 1 else .5
                        if crossed(f, w): k += cross + (1. if gap < .17 else 0) + (3 if crossed(f, mine) else 0) + (25 if crossed(1 - f, other) or jumped or held else 0) + (6 if other not in 'DU' else 0)
                        elif crossed(1 - f, other) and w not in 'DU': k += 12
                        if jumped and gap < .3 and w in past[-1]: k += pinch
                        opts.append((w if f == 0 else l, w if f == 1 else q, f, k, (f, rel) if r.hold else held))
                else:
                    a, z = {'DU': ('D', 'U')}.get(w, (w[0], w[-1])); pairs = ((a, z), (z, a)) if len(w) == 2 else ((w[0], w[-1]),)
                    for x, y in pairs:
                        if x == 'R' or y == 'L': continue
                        k = .3 * (x != l) + .3 * (y != q) + (6 if crossed(0, l) or crossed(1, q) else 0)
                        if jumped and gap < .38 and len(set(w) & set(past[-1])) == 1: k += pinch * .6
                        opts.append((x, y, None, k, None))
                for x, y, f, k, h in opts:
                    s = (x, y, f, past[-2:] + (w,), h)
                    if s not in best or k0 + k < best[s][0]: best[s] = (k0 + k, x, y, f, past[-2:] + (w,), h, (trail, w, f))
        assert best, ('no way to step row', i, r.slot, r.fixed); beam = sorted(best.values(), key=lambda v: v[0])[:width]
    t = beam[0][-1]; out = []
    while t: out.append(t[1:]); t = t[0]
    res = []
    for r, (w, f) in zip(rows, out[::-1]): n = r.copy(); n.arrows, n.feet = w, f; res.append(n)
    return res


def check(rows, sec):
    """Reads the finished arrows without knowing which feet were meant, and lists the spots a player would curse: (slot, what)."""
    from simfile import feet
    T = [sec(r.slot) for r in rows]; F = feet([(T[i], r.slot / 4, r.arrows, {a: (0, sec(r.slot + r.hold)) for a in r.arrows} if r.hold else {}) for i, r in enumerate(rows)]); bad = []
    for i, r in enumerate(rows):
        gap = T[i] - T[i - 1] if i else 9; e = F[i][1]
        if e == 'switch' or e == 'double' or (e == 'jack' and gap < .28): bad.append((r.slot, e))
        if i and len(rows[i - 1].arrows) == 2 and gap < .2 and len(r.arrows) == 1 and r.arrows in rows[i - 1].arrows: bad.append((r.slot, 'pinch'))
        if len(r.arrows) == 2 and i + 1 < len(rows) and gap <= .225 and T[i + 1] - T[i] <= .225: bad.append((r.slot, 'jump in a fast run'))
    return bad


def choose(rows, sec, rating, seeds=6, **kw):
    """Several tries; the one with the fewest bad spots, then the most even use of the four arrows."""
    best = None
    for s in range(seeds):
        r = arrows(rows, sec, rating, s, **kw); b = check(r, sec); n = [sum(p in x.arrows for x in r) for p in PAN]; k = (len(b), round((max(n) - min(n)) / max(1, sum(n)), 2))
        if best is None or k < best[0]: best = k, r, b
    return best[1], best[2]


def notes(rows, last_slot):
    """The text of #NOTES: 16 lines a bar, fewer where a bar needs no more."""
    n = last_slot // 16 + 1; g = [['0'] * 4 for _ in range(16 * n)]
    for r in rows:
        for a in r.arrows:
            c = PAN.index(a); assert g[r.slot][c] == '0', ('step on a held arrow', r.slot, a); g[r.slot][c] = '2' if r.hold else '1'
            if r.hold: assert all(g[k][c] == '0' for k in range(r.slot + 1, r.slot + r.hold + 1)); g[r.slot + r.hold][c] = '3'
    out = []
    for m in range(n):
        b = [''.join(x) for x in g[16 * m:16 * m + 16]]
        for d in (4, 2):
            if all(x == '0000' for i, x in enumerate(b) if i % d): b = b[::d]; break
        out.append('\n'.join(b))
    return '\n,\n'.join(out)


def show(rows, sec=None):
    """The arrows bar by bar, for reading: (LR) is a jump, L= a hold"""
    by = {r.slot: ('(' + r.arrows + ')' if len(r.arrows) > 1 else r.arrows) + ('=' if r.hold else '') for r in rows}
    return '\n'.join('%3d  ' % m + '  '.join(' '.join(by.get(m * 16 + q * 4 + k, '.') for k in range(4)) for q in range(4)) for m in range(rows[-1].slot // 16 + 1))
