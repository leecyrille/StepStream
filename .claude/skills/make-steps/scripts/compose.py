"""Reads steps written by hand and puts them into a song file.

One bar is 16 places, one for each 16th note. Spaces are only for the eye; write four groups of four.
  .  nothing     L D U R  an arrow     [LR]  a jump     l d u r  a hold until just before the next step     l6  a hold of six 16ths
     [lr]4  both held for four 16ths    A line with # is a remark. Bars are separated by | or a new line.
  L.D. U.R. [LR]... l6.U.      m('...') swaps left and right, v('...') swaps up and down, for a phrase that comes back changed.
"""
import re
from steps import Row, notes

TOKEN = re.compile(r'\[([LDUR]{2,3}|[ldur]{2})\](\d*)|([ldur])(\d*)|([LDUR.])')


def m(t): return t.translate(str.maketrans('LRlr', 'RLrl'))
def v(t): return t.translate(str.maketrans('UDud', 'DUdu'))


def bars(text): return [b.strip() for line in text.split('\n') for b in line.split('#')[0].split('|') if b.strip()]


def rows(text, first=0):
    """Written steps -> rows with arrows. first: the slot (16th) of the first bar."""
    out = []; open_ = []
    for n, bar in enumerate(bars(text)):
        s = bar.replace(' ', ''); i = k = 0
        while i < len(s):
            t = TOKEN.match(s, i); assert t, f'bar {n}: cannot read "{s[i:]}"'; i = t.end(); a = t[1] or t[3] or t[5]
            if a != '.':
                r = Row(first + 16 * n + k, len(a) > 1, 0); r.arrows = r.fixed = ''.join(sorted(a.upper(), key='LDUR'.index))
                if a.islower():
                    if t[2] or t[4]: r.hold = int(t[2] or t[4])
                    else: open_.append(len(out))
                out.append(r)
            k += 1
        assert k == 16, f'bar {n} has {k} places: {bar}'
    for i in open_: out[i].hold = max(1, (out[i + 1].slot if i + 1 < len(out) else out[i].slot + 10) - out[i].slot - 2)
    return out


def put(src, dst, levels):
    """Copies a song file and replaces the notes of the levels given: {'Hard': rows}. Every other byte stays."""
    s = open(src, encoding='utf-8', newline='').read(); part = re.split(r'(#NOTES:[^;]*;)', s); done = set()
    for i in range(1, len(part), 2):
        d = re.findall(r'#DIFFICULTY:([^;]*);', part[i - 1])[-1]
        if d in levels: part[i] = '#NOTES:\n' + notes(levels[d], 16 * (part[i].count('\n,') + 1) - 1) + ';'; done.add(d)
    assert done == set(levels), ('not in the file', set(levels) - done); open(dst, 'w', encoding='utf-8', newline='').write(''.join(part))
