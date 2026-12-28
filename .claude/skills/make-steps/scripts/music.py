"""What the music does on every 16th, and five passes that bring a written rhythm closer to it.

hear()       attacks in each band, how long notes ring and how loud it is, on every 16th
echo()       bars that sound alike get the same rhythm (official charts do this in half of the cases, unlike bars in one of ten)
sixteenths() moves the middle note of a short burst to the spot in the bar where the music has a 16th
accents()    puts the jumps on the claps and big beats of a section, in a pattern that comes back every two bars, with room before them
fill()       adds steps on the strongest 8ths that have none, to win back the density the others took
holds()      turns steps on ringing notes into holds, some of them with steps for the other foot
Sections named in `keep` are left alone: the places where you wrote the steps to the words or to a special moment.
"""
import numpy as np
import listen as L
from steps import Row

BANDS = dict(bass=(30, 110, 3), snare=(1500, 5000, 2), hat=(6500, 11000, 2), mid=(300, 1800, 2), all=(60, 9000, 3))


def hear(audio, sec, slots):
    x = L.load(audio); S = np.vstack(list(L.spectra(x, 512, L.HOP2))); f = np.fft.rfftfreq(512, 1 / L.SR); t = np.array([sec(s) for s in range(slots + 5)]); n = len(S); M = {}
    at = lambda t, o: np.clip(np.round(t / L.DT2).astype(int) + o, 0, n - 1)
    for k, (a, b, lag) in BANDS.items():
        E = np.log1p(S[:, (f >= a) & (f < b)] * 2); d = np.zeros(n); d[lag:] = np.maximum(0, E[lag:] - E[:-lag]).mean(1); d /= np.percentile(d, 98) + 1e-9
        M[k] = np.max([d[at(t[:slots], z)] for z in range(-4, 6)], 0)
    mid = np.log(np.sqrt((S[:, (f >= 300) & (f < 1800)] ** 2).mean(1)) + 1e-3); loud = np.log(np.sqrt((S ** 2).mean(1)) + 1e-3); a, b = at(t[:slots], 6), at(t[4:slots + 4], 0)
    M['ring'] = np.array([mid[i:max(i + 2, j)].mean() - mid[i] for i, j in zip(a, b)]); M['loud'] = loud[at(t[:slots], 8)]; return M


class Grid:
    """Bars counted from the start of each section, so a short bar in the middle of a song does no harm. sections: [(first slot, name)]"""
    def __init__(self, sections, slots, keep=()):
        self.sec = sorted(sections); self.end = [a for a, _ in self.sec[1:]] + [slots]; self.keep = set(keep); self.bars = []
        for k, ((a, name), z) in enumerate(zip(self.sec, self.end)): self.bars += [(b, k, (b - a) // 16) for b in range(a, z, 16) if b + 16 <= z]
    def free(self, k): return self.sec[k][1] not in self.keep


def rhythm(rows, b, n=16): return tuple((r.slot - b, r.jump, r.hold) for r in rows if b <= r.slot < b + n)


def alike(M, G):
    """How much two bars of the song sound alike, -1 to 1"""
    n = len(M['all']); V = np.array([np.concatenate([M[k][b:b + 16] for k in ('bass', 'snare', 'mid')]) for b, _, _ in G.bars if b + 16 <= n]); V = V - V.mean(0); V /= np.linalg.norm(V, axis=1, keepdims=True) + 1e-9; return V @ V.T


def echo(rows, M, G, over=.55):
    A = alike(M, G); R = {b: rhythm(rows, b) for b, _, _ in G.bars}; fixed = {b for b, _, _ in G.bars if any(r.fixed for r in rows if b <= r.slot < b + 16)}
    for i, (b, k, m) in enumerate(G.bars[:len(A)]):
        if not G.free(k) or b in fixed or not R[b]: continue
        for d in sorted((d for d in (1, 2, 4, 8) if m >= d and A[i, i - d] > over), key=lambda d: -A[i, i - d] - .1 * (d in (2, 4))):
            a = G.bars[i - d][0]; one, two = R[a], R[b]
            if a in fixed or not one or abs(len(one) - len(two)) > .3 * len(two) or (d < 4 and m % 4 == 3): continue
            nxt = R.get(b + 16)
            if one[-1][0] + one[-1][2] > 14 and nxt and nxt[0][0] == 0 and one[-1][2]: continue
            R[b] = ((0, True, 0),) + one[1:] if m == 0 and one[0][0] == 0 and two[0][1] else one; break
    done = {b for b, _, _ in G.bars}; out = [r for r in rows if not any(b <= r.slot < b + 16 for b in done) or any(b <= r.slot < b + 16 for b in fixed)]
    return sorted(out + [Row(b + p, j, h) for b in done - fixed for p, j, h in R[b]], key=lambda r: r.slot)


def _groups(rows, G, bars=1):
    g = {}
    for b, k, m in G.bars:
        if G.free(k) and m % bars == 0: g.setdefault((k, tuple(p for p, _, _ in rhythm(rows, b, 16 * bars))), []).append(b)
    return g


def sixteenths(rows, M, G, gain=.12):
    at = {r.slot: r for r in rows}
    for (k, pat), bars in _groups(rows, G).items():
        on = set(pat); level = {p: float(np.mean([M['all'][b + p] + .5 * M['snare'][b + p] for b in bars if b + p < len(M['all'])] or [0])) for p in range(16)}
        run = lambda s, p: next(i for i in range(1, 17) if p + i not in s) + next(i for i in range(1, 17) if p - i not in s) - 1
        clear = lambda p: all(b + q in at and not at[b + q].jump and not at[b + q].hold and not at[b + q].fixed for b in bars for q in (p - 1, p + 1))
        for p in [p for p in pat if p % 2 and run(on, p) == 3]:
            if any(at[b + p].fixed or at[b + p].hold for b in bars): continue
            free = on - {p}; best = max((q for q in range(1, 15, 2) if q not in on and q - 1 in free and q + 1 in free and run(free | {q}, q) <= 5 and clear(q)), key=lambda q: level[q], default=None)
            if best is None or level[best] < level[p] + gain: continue
            on = free | {best}
            for b in bars: r = at.pop(b + p); r = r.copy(); r.slot = b + best; at[b + best] = r
    return [at[s] for s in sorted(at)]


def accents(rows, M, G, sec, share, room=.3, offbeat=False):
    """share: jumps wanted, per 100 rows. offbeat: a pattern may have a jump between the beats, where the music has a hit there"""
    at = {r.slot: r.copy() for r in rows}; n = len(M['all']); mean = len(rows) / max(1, sec(rows[-1].slot) - sec(rows[0].slot)); cl = {q: M[q] / (M[q].mean() + 1e-9) for q in ('snare', 'all', 'mid')}
    for k, ((a, name), z) in enumerate(zip(G.sec, G.end)):
        S = [r for r in at.values() if a <= r.slot < z]
        if not G.free(k) or z - a < 64 or not S or len(S) / (sec(z) - sec(a)) < .6 * mean or any(r.fixed for r in S): continue
        long = 32 if share / 100 * len(S) / ((z - a) / 32) >= .8 else 64; ph = [b for b in range(a, z - 15, long)]; score = {}
        def lead(s): return next((s - i for i in range(1, 9) if s - i in at), None)
        for p in [p for p in range(0, long, 2) if p % 4 == 0 or offbeat]:
            ok = []; v = []
            for b in ph:
                s = b + p; r = at.get(s)
                if s >= min(z, n) or r is None: ok.append(s >= z); continue
                q = lead(s); far = q is None or sec(s) - sec(q) >= room
                lone = q is not None and s - q == 2 and q % 4 and q - 1 not in at and not at[q].jump and not at[q].hold and (lead(q) is None or sec(s) - sec(lead(q)) >= room)
                ok.append(s + 1 not in at and (far or lone) and not r.hold); v.append(.5 * cl['snare'][s] + .3 * cl['all'][s] + .2 * cl['mid'][s])
            if v and np.mean(ok) > .6: score[p] = np.mean(ok) * float(np.mean(v)) + (.25 if p % 8 == 4 else -.1 if p % 4 else 0) + .3 * np.mean([b + p in at and at[b + p].jump for b in ph])
        n0 = a in at and at[a].jump; want = max(int(share > 4), round((share / 100 * len(S) - n0) / max(1, (z - a) / long))); pick = sorted(score, key=lambda p: -score[p])[:want]
        for r in S:
            p = (r.slot - a) % long
            if r.jump and r.slot != a and p % 4 == 0 and p not in pick and not (r.slot + 16 >= z): r.jump = False
        for b in ph:
            for p in pick:
                s = b + p
                if s not in at or s >= z or at[s].hold or s + 1 in at: continue
                q = lead(s)
                if q is not None and sec(s) - sec(q) < room:
                    if s - q == 2 and (q - a) % 4 and q - 1 not in at and not at[q].jump and not at[q].hold and (lead(q) is None or sec(s) - sec(lead(q)) >= room): del at[q]
                    else: continue
                at[s].jump = True
    return [at[s] for s in sorted(at)]


def fill(rows, M, G, sec, count, room=.3, longest=33):
    """Adds steps on the strongest 8ths that have none, until there are `count` rows. Keeps the room before jumps and long streams in check."""
    at = {r.slot: r for r in rows}; c = []
    for (k, pat), bars in _groups(rows, G).items():
        for p in range(2, 16, 2):
            if p in pat or len(pat) < 4: continue
            ok = [b for b in bars if b + p < len(M['all'])]
            if ok: c.append((float(np.mean([M['all'][b + p] + .5 * M['snare'][b + p] for b in ok])) + (.3 if p % 4 == 0 else 0), p, ok))
    for v, p, bars in sorted(c, key=lambda q: -q[0]):
        if len(at) >= count: break
        for b in bars:
            s = b + p; near = [at.get(s + q) for q in (-2, -1, 1, 2)]; n = sum(next(i for i in range(1, 99) if s + 2 * i * d not in at) - 1 for d in (-1, 1)) + 1
            if any(r and r.jump for r in near) or n > longest or any(r.slot <= s <= r.slot + r.hold for r in (at[q] for q in range(s - 48, s) if q in at) if r.hold): continue
            at[s] = Row(s)
    return [at[s] for s in sorted(at)]


def roomy(rows, G, sec, fast=.225):
    """The last word on jumps: none inside a fast run, and one reached straight from a fast step only where a section starts or ends."""
    out = [r.copy() for r in rows]; edge = {a for a, _ in G.sec}
    for i, r in enumerate(out):
        if not r.jump or r.fixed: continue
        b = sec(r.slot) - sec(out[i - 1].slot) if i else 9; a = sec(out[i + 1].slot) - sec(r.slot) if i + 1 < len(out) else 9
        if b <= fast and (a <= fast or not (r.slot in edge or any(0 < e - r.slot <= 4 for e in edge))): r.jump = False
    return out


def holds(rows, M, G, sec, share, during=.36):
    """share: holds wanted, per 100 rows. A held note is one that rings on. during: a hold may have steps for the other foot if they are this far apart."""
    rows = [r.copy() for r in rows]; n = len(M['all']); want = share / 100 * len(rows) - sum(r.hold > 0 for r in rows); idx = {r.slot: i for i, r in enumerate(rows)}; c = []
    ring = (M['ring'] - M['ring'].mean()) / (M['ring'].std() + 1e-9); mid = (M['mid'] - M['mid'].mean()) / (M['mid'].std() + 1e-9)
    def length(i):
        r = rows[i]
        if r.hold or r.fixed or i + 1 >= len(rows) or r.slot >= n: return 0
        gap = rows[i + 1].slot - r.slot
        if gap >= 4: long = 3 if gap == 4 else min(gap - 2, 8)
        else: long = 0
        k = i + 1; inner = []
        while k < len(rows) and rows[k].slot - r.slot <= 7 and not rows[k].jump and not rows[k].hold and not rows[k].fixed and sec(rows[k].slot) - sec(rows[k - 1].slot) >= during: inner.append(k); k += 1
        if inner and not r.jump and k < len(rows) and sec(rows[k].slot) - sec(rows[k - 1].slot) >= during * .5 and rows[k].slot - r.slot >= 7: return -min(7, rows[k].slot - r.slot - 1)
        return long
    for (k, pat), bars in _groups(rows, G).items():
        for p in pat:
            if p % 2: continue
            w = [length(idx[b + p]) for b in bars]
            if not all(w) or (max(w) > 0) != (min(w) > 0): continue
            v = float(np.mean([ring[b + p] + .4 * mid[b + p] for b in bars])); c.append((v + (.3 if w[0] < 0 else 0) + .15 * (p % 8 == 0), [(b + p, abs(q)) for b, q in zip(bars, w)]))
    for v, spots in sorted(c, key=lambda q: -q[0]):
        if want <= 0: break
        if len(spots) > max(4, want * 1.3): spots = spots[1::2]                  # every second time is enough
        for s, w in spots:
            i = idx[s]; near = [r for r in rows[max(0, i - 6):i + 7] if r.hold and r.slot != s]
            if any(r.slot < s + w + 2 and s < r.slot + r.hold + 2 for r in near): continue
            rows[i].hold = w; want -= 1
    return rows
