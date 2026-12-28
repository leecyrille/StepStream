"""Gives every level of a finished song file new arrows, jumps and holds, from its own rhythm and its audio.

python3 restep.py IN.ssc AUDIO OUT.ssc [--keep "Section, Another"] [--exact "Section"] [--no-crossovers] [--jumps 0.5] [--levels Hard,Challenge]

--keep   sections (names in #LABELS) whose rhythm and jumps stay as they are; arrows and holds may change
--exact  sections that stay as they are, arrow for arrow. Steps with three arrows always stay.
--jumps  0.5 for half as many jumps as usual
Only the notes change: every other byte of the file is copied. Players' best scores on a changed level start again.
Use it on your own charts only.
"""
import argparse, re
import music
from levels import finish
from simfile import read
from steps import Row, notes


def rows_of(c, exact):
    out = []
    for _, b, p, h in c.rows:
        s = round(b * 4); assert abs(b * 4 - s) < .01, ('only 16th notes and slower', b); out.append(Row(s, len(p) == 2, round(4 * max(e[0] - b for e in h.values())) if h else 0, p if len(p) > 2 or any(a <= s < z for a, z in exact) else None))
    return out


def restep(src, audio, dst, keep=(), exact=(), levels=None, seeds=6, M=None, **kw):
    s = open(src, encoding='utf-8', newline='').read(); C = read(src); lab = sorted((round(float(a) * 4), n.strip()) for a, n in re.findall(r'([\d.]+)=([^,;]*)', re.search(r'#LABELS:([^;]*);', s)[1]))
    parts = re.split(r'(#NOTES:[^;]*;)', s); assert len(parts) == 2 * len(C) + 1, 'some charts in the file could not be read'; slots = max(x.count('\n,') + 1 for x in parts[1::2]) * 16
    sec = lambda k: C[0].time(k / 4); G = music.Grid(lab, slots, [*keep, *exact]); M = M or music.hear(audio, sec, slots); ends = [a for a, _ in lab[1:]] + [slots]; ex = [(a, z) for (a, n), z in zip(lab, ends) if n in exact]
    unknown = {*keep, *exact} - {n for _, n in lab}; assert not unknown, ('no such section', unknown); out = {}
    for c, i in zip(C, range(1, len(parts), 2)):
        if levels and c.name not in levels: continue
        out[c.name] = rows, bad = finish(rows_of(c, ex), c.name, M, G, sec, seeds=seeds, **kw); parts[i] = '#NOTES:\n' + notes(rows, slots - 1) + ';'
    open(dst, 'w', encoding='utf-8', newline='').write(''.join(parts)); return out, sec


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter); p.add_argument('src'); p.add_argument('audio'); p.add_argument('dst')
    p.add_argument('--keep', default=''); p.add_argument('--exact', default=''); p.add_argument('--no-crossovers', action='store_true'); p.add_argument('--jumps', type=float, default=1.); p.add_argument('--levels', default=''); a = p.parse_args(); names = lambda t: [x.strip() for x in t.split(';' if ';' in t else ',') if x.strip()]
    out, _ = restep(a.src, a.audio, a.dst, names(a.keep), names(a.exact), names(a.levels), jumps=a.jumps, **(dict(crossovers=20) if a.no_crossovers else {}))
    for k, (rows, bad) in out.items(): print(f'{k:10} {len(rows)} steps, {sum(len(r.arrows) > 1 for r in rows)} jumps, {sum(r.hold > 0 for r in rows)} holds, bad spots {bad}')
