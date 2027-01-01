"""Changes as few arrows as possible so that the feet can take turns. The rhythm stays; a jump inside a fast run loses one arrow.

python3 fixfeet.py SONG.ssc --level Hard --rating 7.5      prints each bar it would change, before and after. Nothing is written.

From a script: smooth(rows, seconds of a slot, rating) -> (new rows, the slots that changed); text(rows, bars) writes them in the notation of compose.py.
It knows feet, not music: where it breaks a figure you meant, write the bar anew yourself.
"""
from itertools import combinations
from steps import Row
PAIRS = [a + b for a, b in combinations('LDUR', 2)]
crossed = lambda f, p: p == ('R' if f == 0 else 'L')


def smooth(rows, sec, rating=8):
    """rows -> (new rows, slots that changed). sec: slot -> seconds"""
    T = [sec(r.slot) for r in rows]; st = {('L', 'R', None, 0., 0., ''): (0., None)}
    for i, r in enumerate(rows):
        gap = T[i] - T[i - 1] if i else 9; want = r.arrows; jump = len(want) == 2; end = sec(r.slot + r.hold) if r.hold else 0.; new = {}
        same = i and rows[i - 1].arrows == want and not jump
        for (l, r_, lf, hl, hr, pj), (c, back) in st.items():
            hl = hl if hl > T[i] - .01 else 0.; hr = hr if hr > T[i] - .01 else 0.; o = []
            tight = jump and rating < 11 and (gap <= .225 or (pj and gap < .3))
            if not jump or tight:
                for p in 'LDUR':
                    k0 = (0. if p in want else (1.0 if {p, want[0]} in ({'U', 'D'}, {'L', 'R'}) else 1.1)) + (.8 if tight else 0)
                    if pj and gap < .2 and p in pj: k0 += 8
                    for f in (0, 1):
                        mine, other, hold, oh = (l, r_, hl, hr) if f == 0 else (r_, l, hr, hl); k = k0
                        if hold: continue
                        if p == other: k += 9
                        if lf == f:
                            if mine == p: k += 9 if gap < .28 else (0 if same else .6)
                            else: k += 9 if gap < .3 else (0 if oh else .3)
                        elif mine == p and other != p and lf is not None: k += 0
                        if same and mine != p: k += .6
                        if crossed(f, p): k += (.7 if rating >= 7 and gap > .15 else 5) + (9 if crossed(1 - f, other) else 0)
                        o.append((p if f == 0 else l, p if f == 1 else r_, f, end if f == 0 else hl, end if f == 1 else hr, '', k, p))
            else:
                for q in PAIRS:
                    for x, y in (q, q[::-1]):
                        if hl or hr: continue
                        k = 1.2 * (q != want) + 9 * (crossed(0, x) or crossed(1, y)) + .05 * ((x != l) + (y != r_)); o.append((x, y, None, end, end, q, k, q))
            for a, b, f, x, y, j, k, p in o:
                key = (a, b, f, x, y, j)
                if key not in new or c + k < new[key][0]: new[key] = (c + k, (back, p))
        if not new:   # a hold in the way of everything: let it go
            st = {(a, b, f, 0., 0., j): v for (a, b, f, x, y, j), v in st.items()}; return smooth([Row(q.slot, q.arrows, 0 if q.slot < r.slot <= q.slot + q.hold else q.hold) for q in rows], sec, rating)
        st = dict(sorted(new.items(), key=lambda v: v[1][0])[:160])
    back = min(st.values(), key=lambda v: v[0])[1]; p = []
    while back: p.append(back[1]); back = back[0]
    p = p[::-1]; return [Row(r.slot, a, r.hold) for r, a in zip(rows, p)], [r.slot for r, a in zip(rows, p) if a != r.arrows]


def text(rows, n):
    """rows -> bars in the notation"""
    g = [['.'] * 16 for _ in range(n)]
    for r in rows:
        a = r.arrows.lower() if r.hold else r.arrows; g[r.slot // 16][r.slot % 16] = (f'[{a}]' if len(a) == 2 else a) + (str(r.hold) if r.hold else '')
    return [' '.join(''.join(b[i:i + 4]) for i in range(0, 16, 4)) for b in g]


if __name__ == '__main__':
    import argparse
    from simfile import read
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter); p.add_argument('song'); p.add_argument('--level', required=True); p.add_argument('--rating', type=float, default=8); a = p.parse_args()
    for c in read(a.song):
        if c.name != a.level: continue
        rows = [Row(round(b * 4), q, round(4 * max(e[0] - b for e in h.values())) if h else 0) for _, b, q, h in c.rows]; n = max(r.slot + r.hold for r in rows) // 16 + 1
        new, changed = smooth(rows, lambda s: c.time(s / 4), a.rating); x, y = text(rows, n), text(new, n); print(f'{c.name}: {len(changed)} of {len(rows)} steps would change')
        for i in sorted({s // 16 for s in changed}): print(f'  {i}: {x[i]}\n  {" " * len(str(i))}  {y[i]}')
