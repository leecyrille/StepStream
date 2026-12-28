"""From rhythms to a finished song file with up to six levels. See SKILL.md for the whole way from an audio file to a chart.

In a song's own script:   from levels import Song;  Song(...).make('song.ssc', H, C, S)
H, C and S are the Hard, Challenge and Stampede rhythms, a list of 16-character bars each (see steps.py). Beginner, Easy and Medium
are thinned out from Hard. Song.draft() prints a first rhythm to start from.
"""
import re
import music
from steps import ON, Row, check, choose, notes, parse, tidy

LEVELS = ('Beginner', 'Easy', 'Medium', 'Hard', 'Challenge', 'Edit')            # Edit is the slot of the sixth level, Stampede
RATING = dict(Beginner=1.4, Easy=3.6, Medium=5.4, Hard=7.4, Challenge=8.5, Edit=10)     # what to aim for, on the game's own scale
METER = dict(Beginner=2, Easy=4, Medium=6, Hard=8, Challenge=9, Edit=10)
JUMPS = dict(Beginner=0, Easy=3, Medium=4.5, Hard=6.5, Challenge=6, Edit=5)      # per 100 steps, in the sections that get a jump pattern
HOLDS = dict(Beginner=2, Easy=4, Medium=4, Hard=3.5, Challenge=3.5, Edit=3)      # per 100 steps


def finish(rows, level, M, G, sec, shape=True, rating=None, seeds=6, jumps=1., **kw):
    """The passes of music.py in the right order, then the arrows. shape=False: only holds and arrows, the rhythm and the jumps stay.
    jumps: 0.5 for half as many as usual, for a song that is all about streams."""
    rating = rating or RATING[level]; n = len(rows)
    if shape:
        if rating > 6.5: rows = music.echo(rows, M, G)
        if rating > 8: rows = music.sixteenths(rows, M, G)
        if JUMPS[level]: rows = music.accents(rows, M, G, sec, jumps * JUMPS[level], offbeat=rating > 7)
        if rating > 5: rows = music.fill(rows, M, G, sec, n)
    rows = music.roomy(rows, G, sec); rows = tidy(music.holds(tidy(rows, sec), M, G, sec, HOLDS[level]), sec)
    return choose(rows, sec, rating, seeds, **kw)


def thin(bars, starts, spb, mingap, nps, run8):
    """Keeps the strongest notes of each bar: beats first, then accents, then off-beats. nps: steps a second to end up with."""
    cnt = [sum(c in ON for c in r) for r in bars]; mean = sum(cnt) / max(1, sum(c > 0 for c in cnt)); out = []
    for b, r in enumerate(bars):
        if not cnt[b]: out.append(r); continue
        want = max(1, round(nps * 4 * spb * min(1.3, max(.45, cnt[b] / mean))))
        def worth(p):
            v = {0: 9, 8: 7, 4: 6, 12: 5.9}.get(p, 3 if p % 2 == 0 else 0)
            if p % 4 == 2: v += .5 * (p in (6, 14)) + (b % 2) * .2
            return v + (.4 if r[p] in 'XH' else 0) + (4 if r[p] in 'hH' else 0)
        keep = []
        for p in sorted((p for p in range(16) if r[p] in ON), key=lambda p: -worth(p)):
            if len(keep) >= want or worth(p) < 3: break
            if any(abs(p - q) * spb / 4 < mingap - .003 for q in keep): continue
            if p % 4 and run8 < 9:
                k = sorted(keep + [p]); n = best = 1
                for a, c in zip(k, k[1:]): n = n + 1 if c - a == 2 else 1; best = max(best, n)
                if best > run8: continue
            if keep and 16 - max(max(keep), p) < mingap / (spb / 4) - .01 and cnt[(b + 1) % len(bars)]: continue
            keep.append(p)
        o = ['.'] * 16
        for p in keep: o[p] = 'h' if r[p] in 'hH' else 'x'
        if b in starts and o[0] in 'xh' and nps > 1.2: o[0] = 'H' if o[0] == 'h' else 'X'
        out.append(''.join(o))
    return out


class Song:
    """audio: the file. pins: [(beat, seconds), ...] from listen.py (E0). sections: [(first bar, name), ...]. head: [(tag, value), ...] for the
    song file, MUSIC included. keep: sections whose rhythm and jumps are to stay exactly as written. short: [(slot, n), ...] for bars
    that miss n 16ths: write them as dots, they are taken out again."""
    def __init__(self, audio, pins, sections, head, keep=(), short=()):
        self.pins, self.head, self.short = sorted(pins), head, list(short); self.lines = [(a, 60 * (c - a) / (d - b)) for (a, b), (c, d) in zip(self.pins, self.pins[1:])]
        self.bpm = 60 * (self.pins[-1][0] - self.pins[0][0]) / (self.pins[-1][1] - self.pins[0][1]); self.sections = sections; self.audio = audio; self.keep = keep; self.M = None

    def sec(self, slot):
        b = slot / 4; a, v = [x for x in self.lines if x[0] <= b][-1] if b >= self.lines[0][0] else self.lines[0]; t = dict(self.pins)[a]; return t + (b - a) * 60 / v

    def out(self, slot): return slot - sum(n for q, n in self.short if slot >= q + n)        # written slot -> slot in the song

    def hear(self, bars):
        n = self.out(bars * 16)
        if self.M is None or len(self.M['all']) < n: self.M = music.hear(self.audio, self.sec, n)
        self.G = music.Grid([(self.out(a * 16), s) for a, s in self.sections], n, self.keep); return self.M

    def draft(self, bars, nps, sixteenths=0.):
        """A first rhythm from the sound alone, to print and then edit by ear and by eye: the strongest attacks of each bar, more of them
        where the song is busier. nps: steps a second. sixteenths: how many of the steps may be 16ths, 0 to 1."""
        M = self.hear(bars); spb = 60 / self.bpm; a = [music.np.concatenate([M['all'][b:b + 16] + .5 * M['snare'][b:b + 16], music.np.zeros(16)])[:16] for b in range(0, bars * 16, 16)]
        busy = music.np.array([(x > .5).sum() + 4 * x.mean() for x in a]); busy = busy / busy[busy > 1].mean(); out = []; first = {a for a, _ in self.sections}
        loud = music.np.array([M['loud'][b:b + 16].mean() for b in range(0, bars * 16, 16)]); busy = busy * music.np.clip(1 + .25 * (loud - loud.mean()) / (loud.std() + 1e-9), .5, 1.15)
        for n, (x, k) in enumerate(zip(a, busy)):
            want = round(nps * 4 * spb * min(1.35, k)) if k > .15 else 0; worth = [x[p] + (.9 if p % 4 == 0 else .35 if p % 2 == 0 else -9) + (.3 if p == 0 else 0) for p in range(16)]
            c = [p for p in sorted(range(0, 16, 2), key=lambda p: -worth[p]) if x[p] > .15][:max(0, want - round(want * sixteenths * min(1.2, k)))]
            m = [p for p in sorted(range(1, 15, 2), key=lambda p: -x[p]) if p - 1 in c and p + 1 in c and x[p] > .2][:max(0, want - len(c))]; out.append(''.join('X' if p == 0 in c and n in first else 'x' if p in c or p in m else '.' for p in range(16)))
        return out

    def make(self, path, H, C, S=None, edit=None, exact=None, meters=METER, seeds=6, **kw):
        """edit(levels): change the thinned levels by hand, levels['Easy'][bar] = '...'. exact: {(bar, 16th): arrows}, on every level that steps there"""
        assert len(H) == len(C) == len(S or H), (len(H), len(C), S and len(S)); spb = 60 / self.bpm; starts = {a for a, _ in self.sections}; self.hear(len(H))
        L = dict(Beginner=thin(H, starts, spb, .68, 1., 9), Easy=thin(H, starts, spb, .4, 1.75, 9), Medium=thin(H, starts, spb, .2 if self.bpm < 160 else .34, 2.55, 4), Hard=list(H), Challenge=list(C))
        if S: L['Edit'] = list(S)
        if edit: edit(L)
        charts = []
        for level, bars in L.items():
            rows = parse(bars); assert not any(q <= r.slot < q + n for r in rows for q, n in self.short), 'steps in the missing part of a short bar'
            for r in rows:
                r.fixed = (exact or {}).get((r.slot // 16, r.slot % 16)); r.arrows = r.fixed; r.slot = self.out(r.slot)
            rows, bad = finish(rows, level, self.M, self.G, self.sec, seeds=seeds, **kw); charts.append((level, meters[level], rows)); k = len(rows); print(f"{level:9} {k} steps, {k / (self.sec(rows[-1].slot) - self.sec(rows[0].slot)):.1f} a second, {100 * sum(len(r.arrows) > 1 for r in rows) / k:.0f}% jumps, {sum(r.hold > 0 for r in rows)} holds, bad spots {bad}")
        self.write(path, charts, self.out(len(H) * 16)); return charts

    def write(self, path, charts, slots):
        o = ['#VERSION:0.83;'] + [f'#{k}:{v};' for k, v in self.head]
        o += [f'#OFFSET:{-self.sec(0):.6f};', '#BPMS:' + ',\n'.join(f'{max(0, a):.3f}={v:.3f}' for a, v in self.lines) + ';', '#STOPS:;', '#LABELS:' + ',\n'.join(f'{self.out(a * 16) / 4:.3f}={s}' for a, s in self.sections) + ';']
        for level, meter, rows in charts:
            name = 'Stampede' if level == 'Edit' else ''
            o += ['', '#NOTEDATA:;'] + ([f'#CHARTNAME:{name};'] if name else []) + ['#STEPSTYPE:dance-single;', f'#DESCRIPTION:{name};', f'#DIFFICULTY:{level};', f'#METER:{meter};', '#RADARVALUES:;', '#CREDIT:StepStream;', '#NOTES:', notes(rows, slots - 1) + ';']
        open(path, 'w', newline='\n').write('\n'.join(o) + '\n')
