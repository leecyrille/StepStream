"""Rows of steps, the text of a song file's notes, and the list of spots a player would curse."""
PAN = 'LDUR'


class Row:
    """slot: 16ths from the start, a Fraction for finer steps. arrows: such as 'L' or 'LR'. hold: length in 16ths or 0."""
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
    """The text of #NOTES: 16 lines a bar, fewer where a bar needs no more, more where it has 24ths, 32nds or triplets."""
    from fractions import Fraction
    n = int(last_slot) // 16 + 1; at = [{} for _ in range(n)]; held = {}
    def mark(slot, a, x): b = at[int(slot) // 16].setdefault(Fraction(slot) % 16, {}); assert a not in b, f'bar {int(slot) // 16}, 16th {float(slot % 16):g}: {a} twice'; b[a] = x
    for r in rows:
        for a in r.arrows:
            assert held.get(a, -1) < r.slot, f'bar {int(r.slot) // 16}, 16th {float(r.slot % 16):g}: {a} is still held'; mark(r.slot, a, '2' if r.hold else '1')
            if r.hold: held[a] = r.slot + r.hold; mark(held[a], a, '3')
    out = []
    for b in at:
        d = next(d for d in (4, 8, 16, 12, 24, 32, 48, 96, 192) if all((s * d / 16).denominator == 1 for s in b))
        out.append('\n'.join(''.join(b.get(Fraction(16 * k, d), {}).get(a, '0') for a in PAN) for k in range(d)))
    return '\n,\n'.join(out)
