"""Reads steps written by hand and puts them into a song file.

One bar is 16 places, one for each 16th note. Spaces are only for the eye; write four groups of four.
  .  nothing     L D U R  an arrow     [LR]  a jump     l d u r  a hold until just before the next step     l6  a hold of six 16ths
     [lr]4  both held for four 16ths    A line with # is a remark. Bars are separated by | or a new line.
  A bar written as four groups, one for each beat, may have beats of 3 (triplets), 6 (24ths) or 8 places (32nds):  L.D. LRUDLR [LR]... D...
  L.D. U.R. [LR]... l6.U.      m('...') swaps left and right, v('...') swaps up and down, for a phrase that comes back changed.
"""
import re
from fractions import Fraction
from steps import Row, notes

TOKEN = re.compile(r'\[([LDUR]{2,3}|[ldur]{2})\](\d*)|([ldur])(\d*)|([LDUR.])')


def m(t): return t.translate(str.maketrans('LRlr', 'RLrl'))
def v(t): return t.translate(str.maketrans('UDud', 'DUdu'))


def _places(w): return len(re.sub(r'\[[^\]]*\]', 'x', re.sub(r'\d', '', w)))
def bars(text): return [b.strip() for line in text.split('\n') for b in line.split('#')[0].split('|') if b.strip()]


def rows(text, first=0):
    """Written steps -> rows with arrows. first: the slot (16th) of the first bar."""
    out = []; open_ = []; wrong = []
    for n, bar in enumerate(bars(text)):
        beats = bar.split(); wide = [_places(w) for w in beats]
        if len(beats) != 4 or sum(wide) == 16: beats = [bar.replace(' ', '')]; wide = [16]   # the usual bar of 16ths
        for g, (w, places) in enumerate(zip(beats, wide)):
            i = k = 0; size = Fraction(16 // len(beats), places if places in (3, 4, 6, 8, 16) else 4)
            while i < len(w):
                t = TOKEN.match(w, i)
                if not t: wrong.append(f'bar {n}: cannot read "{w[i:]}"'); break
                i = t.end(); a = t[1] or t[3] or t[5]
                if a != '.':
                    at = first + 16 * n + 4 * g + k * size; r = Row(int(at) if at.denominator == 1 else at, ''.join(sorted(a.upper(), key='LDUR'.index)))
                    if a.islower():
                        if t[2] or t[4]: r.hold = int(t[2] or t[4])
                        else: open_.append(len(out))
                    out.append(r)
                k += 1
            if k not in ((16,) if len(beats) == 1 else (3, 4, 6, 8)): wrong.append(f'bar {n} has {k} places: {bar}')
    assert not wrong, '\n'.join(wrong)
    for i in open_: out[i].hold = max(1, int((out[i + 1].slot if i + 1 < len(out) else out[i].slot + 10) - out[i].slot) - 2)
    return out


def put(src, dst, levels):
    """Copies a song file and replaces the notes of the levels given: {'Hard': rows}. Every other byte stays."""
    s = open(src, encoding='utf-8', newline='').read(); part = re.split(r'(#NOTES:[^;]*;)', s); done = set()
    for i in range(1, len(part), 2):
        d = re.findall(r'#DIFFICULTY:([^;]*);', part[i - 1])[-1]
        if d in levels: part[i] = '#NOTES:\n' + notes(levels[d], 16 * (part[i].count('\n,') + 1) - 1) + ';'; done.add(d)
    assert done == set(levels), ('not in the file', set(levels) - done); open(dst, 'w', encoding='utf-8', newline='').write(''.join(part))


def add(src, dst, name, title, meter, r, credit=''):
    """Copies a song file and adds one more level at its end; every byte before it stays. For a level above Challenge, or above a level that is already
    in the Edit slot: name 'Edit' and its own title, which is how games tell several Edit levels apart. A level with that title is replaced."""
    s = open(src, encoding='utf-8', newline='').read(); nl = '\r\n' if '\r\n' in s else '\n'; part = re.split(r'(?=#NOTEDATA:)', s); own = f'#DESCRIPTION:{title};'
    part = [p for p in part if own not in p or f'#DIFFICULTY:{name};' not in p]; x = ['#NOTEDATA:;'] + [f'#CHARTNAME:{title.split()[0]};', '#STEPSTYPE:dance-single;', own]
    x += [f'#DIFFICULTY:{name};', f'#METER:{meter};', '#RADARVALUES:;'] + [f'#CREDIT:{credit};'] * bool(credit) + ['#NOTES:', notes(r, max(i.slot + i.hold for i in r) // 16 * 16 + 15) + ';', '']
    open(dst, 'w', encoding='utf-8', newline='').write(''.join(part).rstrip() + nl * 2 + '\n'.join(x).replace('\n', nl))


def new(path, head, pins, sections, levels):
    """Writes a new song file. head: [(tag, value), ...] with MUSIC. pins: [(beat, seconds), ...], the E0 that listen.py prints, from beat 0.
    sections: [(first bar, name), ...]. levels: [(name, meter, rows), ...], names Beginner, Easy, Medium, Hard, Challenge, and Edit for a sixth one."""
    pins = sorted(pins); bpm = [(a, 60 * (c - a) / (d - b)) for (a, b), (c, d) in zip(pins, pins[1:])]; assert pins[0][0] == 0, 'the first pin has to be beat 0'
    last = max(r.slot + r.hold for _, _, x in levels for r in x) // 16 * 16 + 31
    o = ['#VERSION:0.83;'] + [f'#{k}:{v};' for k, v in head] + [f'#OFFSET:{-pins[0][1]:.6f};', '#BPMS:' + ',\n'.join(f'{a:.3f}={v:.3f}' for a, v in bpm) + ';', '#STOPS:;', '#LABELS:' + ',\n'.join(f'{4 * a:.3f}={s}' for a, s in sections) + ';']
    for name, meter, x in levels: o += ['', '#NOTEDATA:;', '#STEPSTYPE:dance-single;', '#DESCRIPTION:;', f'#DIFFICULTY:{name};', f'#METER:{meter};', '#RADARVALUES:;', '#NOTES:', notes(x, last) + ';']
    open(path, 'w', encoding='utf-8', newline='\n').write('\n'.join(o) + '\n')
