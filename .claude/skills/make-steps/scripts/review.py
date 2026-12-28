"""Reads a finished chart like a strict teacher: awkward spots, how it follows the sound, and its numbers next to official charts.

python3 review.py SONG.ssc AUDIO [--level Hard] [--rating 7.4]

--rating  what the level is meant to be on the game's own scale (default: about what the levels of the StepStream Song Pack have)
The ranges come from reference/official.json. They describe charts, they don't grade them: a number outside is a question, not a mistake.
"""
import argparse, json, os
import numpy as np
import listen as L
from measure import measure
from simfile import feet, read
from steps import Row, check

AIM = dict(Beginner=1.4, Easy=3.6, Medium=5.4, Hard=7.4, Challenge=8.5, Edit=10)
BANDS = dict(bass=(30, 110, 3), snare=(1500, 5000, 2), hat=(6500, 11000, 2), mid=(300, 1800, 2), all=(60, 9000, 3))


def hear(audio, sec, slots):
    """How strong the attack is on every 16th, in each band; 1 is a very strong one"""
    x = L.load(audio); S = np.vstack(list(L.spectra(x, 512, L.HOP2))); f = np.fft.rfftfreq(512, 1 / L.SR); t = np.array([sec(s) for s in range(slots)]); n = len(S); M = {}
    for k, (a, b, lag) in BANDS.items():
        E = np.log1p(S[:, (f >= a) & (f < b)] * 2); d = np.zeros(n); d[lag:] = np.maximum(0, E[lag:] - E[:-lag]).mean(1); d /= np.percentile(d, 98) + 1e-9
        i = np.round(t / L.DT2).astype(int); M[k] = np.where(i < n, np.max([d[np.clip(i + z, 0, n - 1)] for z in range(-4, 6)], 0), 0)
    return M


def spots(items): return ', '.join(f'{s // 16}:{s % 16}' for s in items)


def review(c, M, rating):
    rows = [Row(round(b * 4), p, round(4 * max(e[0] - b for e in h.values())) if h else 0) for _, b, p, h in c.rows]; on = {r.slot for r in rows}; n = len(M['all']); by = {}
    print(f'\n== {c.name}, meant to be about {rating}')
    for s, e in check(rows, lambda k: c.time(k / 4), rating): by.setdefault(e, []).append(s)
    for e, v in by.items(): print(f'  {e} at bar:16th {spots(v)}')
    if not by: print('  no awkward spots')
    cross = [r.slot for r, (_, e) in zip(rows, feet(c.rows)) if e == 'crossover']
    print(f'  crossovers (each one meant?): {spots(cross[:30]) or "none"}{" ..." if len(cross) > 30 else ""}')
    first, last = rows[0].slot, rows[-1].slot; a = M['all'] + .5 * M['snare']; fast = c.time(1) - c.time(.75) < .17
    empty = [s for s in range(first, min(last, n), 4) if s not in on and a[s] > 1.1 and not any(r.slot < s <= r.slot + r.hold for r in rows)]; mute = [r.slot for r in rows if r.slot < n and M['all'][r.slot] < .25 and (r.slot % 2 or not fast)]
    print(f'  loud beats without a step: {spots(empty[:24]) or "none"}{" ..." if len(empty) > 24 else ""}\n  steps where nothing sounds: {spots(mute[:24]) or "none"}{" ..." if len(mute) > 24 else ""}')
    quiet = sorted((s for s in on if s % 4 == 2 and s < n), key=lambda s: M['all'][s])[:8]; strong = sorted((s for s in range(first, min(last, n)) if s % 4 == 2 and s not in on and s - 2 in on), key=lambda s: -M['all'][s])[:12]
    print(f'  weakest 8ths with a step: {spots(sorted(quiet))}\n  strongest 8ths without: {spots(sorted(strong))}')
    for name, g in (('8ths', range(2, n, 4)), ('16ths', range(1, n, 2))):
        y, z = np.array([M['all'][s] for s in g if s in on]), np.array([M['all'][s] for s in g if s not in on and first < s < last])
        if len(y) > 8 and len(z) > 8: print(f'  {name}: a stepped one is louder than an empty one {100 * (y[:, None] > z[None]).mean():.0f}% of the time (official charts: 60 to 80%, chance: 50%)')
    R = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'reference', 'official.json'))); band = next((k for k in R if float(k.split('-')[0]) <= rating < float(k.split('-')[1])), '12-14'); m = measure(c.rows)
    print(f'  numbers outside what 8 in 10 of the {R[band]["charts"]} official charts rated {band} have:')
    for k, v in m.items():
        q = R[band].get(k)
        if q and not q[0] - .005 <= v <= q[4] + .005: print(f'    {k}: {v:.1f} (official {q[0]:g} to {q[4]:g}, middle {q[2]:g})')


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter); p.add_argument('song'); p.add_argument('audio'); p.add_argument('--level'); p.add_argument('--rating', type=float); a = p.parse_args()
    C = [c for c in read(a.song) if (not a.level or c.name == a.level) and len(c.rows) >= 20]; M = hear(a.audio, lambda s: C[0].time(s / 4), round(max(c.rows[-1][1] for c in C) * 4) + 20)
    for c in C: review(c, M, a.rating or AIM.get(c.name, 8))
