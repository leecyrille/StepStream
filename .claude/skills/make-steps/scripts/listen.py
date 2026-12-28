"""Finds the beats of a song and prints what happens on every 16th of every bar, so steps can be written to it.

python3 listen.py AUDIO [--bpm 135] [--beats-later N] [--bars FROM TO] [--attacks FROM TO]

--bpm           start from this tempo (needed when the guess is half, double or two thirds of what you want to step to)
--beats-later N the first downbeat is N beats after the first beat found (see the "bar starts" line it prints)
--bars          print only these bars        --attacks  list every attack between two times in seconds, for parts without a beat

Needs ffmpeg and numpy. Follows a tempo that moves by up to about 1% from beat to beat. Read the "fit" line: where a part of the
song is off by more than about 5 ms, or the tracker is guessing (score near 0), look at the attacks there and pin the beats by hand.
"""
import argparse, subprocess
import numpy as np

SR = 22050; HOP = 22; DT = HOP / SR; HOP2 = 110; DT2 = HOP2 / SR


def load(path):
    r = subprocess.run(['ffmpeg', '-v', 'error', '-i', path, '-ac', '1', '-ar', str(SR), '-f', 'f32le', '-'], stdout=subprocess.PIPE, check=True)
    return np.frombuffer(r.stdout, '<f4')


def spectra(x, n, hop):
    w = np.hanning(n); p = np.pad(x, (n // 2, n)); k = np.arange(0, len(x), hop)
    for a in range(0, len(k), 4000): yield np.abs(np.fft.rfft(p[k[a:a + 4000][:, None] + np.arange(n)] * w, axis=1)).astype(np.float32)


def onsets(x):
    """How strongly a new sound starts, every millisecond; the strongest 2% are above 0.5."""
    prev = None; out = []
    for S in spectra(x, 512, HOP):
        S = np.log1p(3 * S); S = np.vstack([np.repeat(S[:1], 10, 0) if prev is None else prev, S])
        out.append(np.maximum(0, S[10:] - S[:-10]).mean(1)); prev = S[-10:]
    e = np.concatenate(out); e = e - np.convolve(e, np.ones(400) / 400, 'same'); return e / np.percentile(e, 98) * .5


def smooth(e, n): h = np.hanning(n); return np.convolve(e, h / h.sum(), 'same')


def guess_tempo(e, lo=88, hi=176):
    """The tempo most 12-second windows agree on."""
    d = np.maximum(e, 0)[:len(e) // 5 * 5].reshape(-1, 5).mean(1); step = 5 * DT; n = int(12 / step); B = np.arange(lo, hi, .25); tot = np.zeros(len(B))
    for a in range(0, max(1, len(d) - n), n // 2):
        w = d[a:a + n] - d[a:a + n].mean(); f = np.fft.rfft(w, 4 * n); ac = np.fft.irfft(f * np.conj(f))[:2 * n]; ac = ac / (ac[0] + 1e-9)
        at = lambda T: np.interp(T / step, np.arange(len(ac)), ac)
        tot += np.array([at(60 / b) + .5 * at(120 / b) + .5 * at(240 / b) + .3 * at(30 / b) for b in B])
    return float(B[tot.argmax()])


def track(e, bpm, reach=2.0, move=5, stiff=.004):
    """Best path of beat times near a steady tempo; each beat may come up to `move` ms earlier or later than the last one says."""
    T = 60 / bpm; D = len(e) * DT; off = np.arange(-int(reach * 1000), int(reach * 1000)) / 1000; N = int(D / T); env = smooth(e, 7)
    def score(n):
        s = np.zeros(len(off))
        for h, w in ((0, 1.), (.5, .6), (.25, .25), (.75, .25)):
            t = (n + h) * T + off; i = (t / DT).astype(int); s += np.where((i >= 0) & (i < len(env)), w * env[np.clip(i, 0, len(env) - 1)], 0)
        return np.clip(s, -.1, .5)
    V = np.where(abs(off) <= T / 2 + .001, score(0), -1e6); back = []      # the first beat starts anywhere within one beat
    for n in range(1, N):
        c = np.full((2 * move + 1, len(off)), -1e6)
        for j, d in enumerate(range(-move, move + 1)):
            a, b = max(0, d), min(len(off), len(off) + d); c[j, a:b] = V[a - d:b - d] - stiff * d * d
        k = c.argmax(0); back.append(k); V = c[k, np.arange(len(off))] + score(n)
    i = int(V.argmax()); path = [i]
    for k in back[::-1]: i -= k[i] - move; path.append(i)
    path = np.array(path[::-1]); t = np.arange(N) * T + off[path]
    return t[t >= 0], [float(score(n)[path[n]]) for n in range(N) if n * T + off[path[n]] >= 0]


class Grid:
    """beat number (0 = first downbeat) <-> seconds, straight lines between knots 8 beats apart"""
    def __init__(self, beat, time): self.b, self.t = np.asarray(beat, float), np.asarray(time, float)
    def at(self, n):
        b, t = self.b, self.t; n = np.asarray(n, float); r = np.interp(n, b, t)
        r = np.where(n < b[0], t[0] + (n - b[0]) * (t[1] - t[0]) / (b[1] - b[0]), r)
        return np.where(n > b[-1], t[-1] + (n - b[-1]) * (t[-1] - t[-2]) / (b[-1] - b[-2]), r)
    def beat(self, t): return float(np.interp(t, self.t, self.b)) if self.t[0] <= t <= self.t[-1] else float(self.b[0] + (t - self.t[0]) / ((self.t[-1] - self.t[0]) / (self.b[-1] - self.b[0])))


def refine(grid, e):
    """Moves the knots until the attacks of each 8 beats sit on the grid. Returns the rest error in ms for each 8 beats."""
    env = smooth(e, 9); q = np.arange(-.03, .0301, .001)
    def rest(a):
        g = np.arange(a, a + 8, .25); w = np.where(g % 1 == 0, 1., np.where(g % .5 == 0, .7, .3)); t = grid.at(g)
        s = [(env[np.clip(((t + z) / DT).astype(int), 0, len(env) - 1)] * w).sum() for z in q]; return q[int(np.argmax(s))], max(s) / w.sum()
    for _ in range(5):
        r = np.array([rest(a)[0] if rest(a)[1] > .05 else 0 for a in grid.b[:-1]]); grid.t += .7 * np.concatenate([[r[0]], (r[1:] + r[:-1]) / 2, [r[-1]]])
        t = grid.t.copy(); t[1:-1] = (grid.t[:-2] + 6 * grid.t[1:-1] + grid.t[2:]) / 8; grid.t = t
    return [(int(a), round(1000 * rest(a)[0]), round(rest(a)[1], 2)) for a in grid.b[:-1]]


def bands(x):
    S = np.vstack(list(spectra(x, 512, HOP2))); f = np.fft.rfftfreq(512, 1 / SR); out = {}
    for name, a, b, lag in (('B', 30, 110, 3), ('R', 2000, 11000, 2), ('M', 300, 1800, 2), ('A', 60, 9000, 3)):
        E = np.log1p(S[:, (f >= a) & (f < b)] * 2); d = np.zeros(len(E)); d[lag:] = np.maximum(0, E[lag:] - E[:-lag]).mean(1); out[name] = d / (np.percentile(d, 98) + 1e-9)
    n = len(x) // HOP2; out['rms'] = np.sqrt((x[:n * HOP2].reshape(n, HOP2) ** 2).mean(1)); return out


def dump(grid, B, bars, dur):
    print("bar  time | bass and kick | snare and hats | voices and synths | loudness of each beat in dB.   Digits: how strong the attack is on that 16th")
    for m in range(*bars):
        t = grid.at(m * 4 + np.arange(17) / 4)
        if t[0] >= dur: break
        cols = []
        for k in 'BRM':
            v = [B[k][max(0, int(round(z / DT2)) - 3):int(round(z / DT2)) + 6] for z in t[:16]]; v = [float(w.max()) if len(w) else 0 for w in v]
            s = ''.join(str(min(9, int(6 * z))) if z > .45 else '.' for z in v); cols.append(' '.join(s[a:a + 4] for a in range(0, 16, 4)))
        lev = [B['rms'][max(0, int(t[h * 4] / DT2)):max(0, int(t[h * 4 + 4] / DT2)) + 1] for h in range(4)]
        print('%3d %6.2f | %s | %s' % (m, t[0], ' | '.join(cols), ' '.join('%4d' % (20 * np.log10(np.sqrt((z ** 2).mean()) + 1e-9)) if len(z) else '   -' for z in lev)))


def attacks(grid, B, a, b):
    e = B['A']; i0, i1 = int(a / DT2), min(len(e), int(b / DT2)); m = np.median(e[i0:i1])
    for i in range(i0, i1):
        if e[i] == e[max(0, i - 12):i + 13].max() and e[i] > max(2 * m, .1):
            n = grid.beat(i * DT2); print('%.3f s  bar %d beat %.2f  strength %d' % (i * DT2, n // 4, n % 4, round(9 * min(1, e[i]))))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('audio'); p.add_argument('--bpm', type=float); p.add_argument('--beats-later', type=int, default=0)
    p.add_argument('--bars', type=int, nargs=2); p.add_argument('--attacks', type=float, nargs=2); a = p.parse_args()
    x = load(a.audio); dur = len(x) / SR; e = onsets(x); bpm = a.bpm or guess_tempo(e); t, s = track(e, bpm); B = bands(x)
    k = np.arange(0, len(t), 8); k = k if k[-1] == len(t) - 1 else np.append(k, len(t) - 1)
    if len(k) > 2 and k[-1] - k[-2] < 4: k = np.delete(k, -2)
    grid = Grid(k, t[k]); err = refine(grid, e)
    full = grid.at(np.arange(len(t))); low = np.array([B['B'][max(0, int(z / DT2) - 3):int(z / DT2) + 6].max(initial=0) for z in full])
    lev = np.array([np.sqrt((B['rms'][int(z / DT2):int(z / DT2) + 90] ** 2).mean()) for z in full]); jump = np.abs(np.diff(np.log(lev + 1e-4), prepend=np.log(lev[0] + 1e-4)))
    print('length %.2f s, started from %.2f BPM%s' % (dur, bpm, '' if a.bpm else ' (a guess: check it)'))
    print('bar starts: for the first beat found +0 +1 +2 +3, bass', [round(float(low[i::4].mean()), 2) for i in range(4)], 'loudness changes', [round(float(jump[i::4].mean()), 3) for i in range(4)],
          '\n  a clearly higher number marks the downbeat. Sections that start mid-bar mean it is wrong: use --beats-later')
    grid.b = grid.b - a.beats_later
    print('fit (first beat of 8, ms off, score):', ' '.join('%d:%+d/%.2f' % (b - a.beats_later, z, q) for b, z, q in err))
    n0 = int(np.ceil(grid.beat(0) / 4)) * 4 if grid.beat(0) > 0 else 0; b8 = np.arange(n0, grid.b[-1] + .1, 8); tt = grid.at(b8)
    print('tempo of each 8 beats:', ' '.join('%.2f' % (480 / d) for d in np.diff(tt)))
    print('E0 = [' + ', '.join('(%d, %.3f)' % z for z in zip(b8, tt)) + ']')
    if a.attacks: attacks(grid, B, *a.attacks)
    else: dump(grid, B, a.bars or (0, 10 ** 4), dur)


if __name__ == '__main__': main()
