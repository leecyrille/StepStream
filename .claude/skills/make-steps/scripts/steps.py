"""Rows of steps, the text of a song file's notes, and the list of spots a player would curse."""
PAN = 'LDUR'


class Row:
    """slot: 16ths from the start. arrows: such as 'L' or 'LR'. hold: length in 16ths or 0."""
    __slots__ = ('slot', 'arrows', 'hold')
    def __init__(self, slot, arrows, hold=0): self.slot, self.arrows, self.hold = slot, arrows, hold


def check(rows, sec, rating=8):
    """Reads the arrows without knowing which feet were meant. sec: function from slot to seconds. Returns [(slot, what)]"""
    from simfile import crossed, feet
    T = [sec(r.slot) for r in rows]; F = feet([(T[i], r.slot / 4, r.arrows, {a: (0, sec(r.slot + r.hold)) for a in r.arrows} if r.hold else {}) for i, r in enumerate(rows)]); bad = []
    for i, r in enumerate(rows):
        gap = T[i] - T[i - 1] if i else 9; nxt = T[i + 1] - T[i] if i + 1 < len(rows) else 9; e = F[i][1]; pair = len(r.arrows) == 2
        if e == 'switch': bad.append((r.slot, 'both feet on one arrow'))
        if e == 'double': bad.append((r.slot, 'same foot twice, fast'))
        if e == 'jack' and gap < .28 and rating < 11: bad.append((r.slot, 'same arrow again, fast'))
        if e == 'crossover' and rating < 6: bad.append((r.slot, 'crossover on an easy level'))
        if sum(crossed(f, p) for f, p in F[i][0]) and pair: bad.append((r.slot, 'crossed jump'))
        if i and len(rows[i - 1].arrows) == 2 and not pair and gap < .2 and r.arrows in rows[i - 1].arrows: bad.append((r.slot, 'fast step on an arrow of the jump just before'))
        if i and len(rows[i - 1].arrows) == 2 and pair and gap < .3 and rating < 11: bad.append((r.slot, 'two jumps, fast'))
        if pair and gap <= .225 and rating < 11: bad.append((r.slot, 'jump inside a fast run' if nxt <= .225 else 'jump straight off a fast step (fine at the end of a section)'))
    return bad


def notes(rows, last_slot):
    """The text of #NOTES: 16 lines a bar, fewer where a bar needs no more."""
    n = last_slot // 16 + 1; g = [['0'] * 4 for _ in range(16 * n)]
    for r in rows:
        for a in r.arrows:
            c = PAN.index(a); assert g[r.slot][c] == '0', f'bar {r.slot // 16}, 16th {r.slot % 16}: {a} is still held'; g[r.slot][c] = '2' if r.hold else '1'
            for k in range(r.slot + 1, r.slot + r.hold + 1): assert g[k][c] == '0'; g[k][c] = 'h'
            if r.hold: g[r.slot + r.hold][c] = '3'
    out = []
    for m in range(n):
        b = [''.join(x).replace('h', '0') for x in g[16 * m:16 * m + 16]]
        for d in (4, 2):
            if all(x == '0000' for i, x in enumerate(b) if i % d): b = b[::d]; break
        out.append('\n'.join(b))
    return '\n,\n'.join(out)
