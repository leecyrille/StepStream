"""Finds steps that come back: the same phrase in two songs (charts should not feel alike) and inside one song (some of that is good).

python3 repeats.py SONG.ssc OTHER.ssc ... [--level Hard] [--show 5]      the first file is compared with all the others, level by level

A phrase is 8 rows with the same rhythm and the same arrows; mirrored left/right or up/down counts as the same.
"""
import argparse
from collections import Counter
from simfile import read

LR = str.maketrans('LR', 'RL'); UD = str.maketrans('UD', 'DU'); PLAIN = 'LDUR'


def phrases(rows, n=8, longest=8):
    """[(first beat, phrase)]"""
    out = []
    for i in range(len(rows) - n + 1):
        q = rows[i:i + n]
        if q[-1][1] - q[0][1] > longest: continue
        a = [r[2] for r in q]; turns = [[p.translate(LR) if f else p for p in a] for f in (0, 1)]; turns += [[p.translate(UD) for p in t] for t in turns]
        out.append((q[0][1], (tuple(round((r[1] - q[0][1]) * 12) for r in q), min(tuple(''.join(sorted(p, key=PLAIN.index)) for p in t) for t in turns))))
    return out


def shared(a, b):
    s = {p for _, p in b}; return sum(p in s for _, p in a) / max(1, len(a))


def within(a): return 1 - len({p for _, p in a}) / max(1, len(a))


if __name__ == '__main__':
    q = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter); q.add_argument('files', nargs='+'); q.add_argument('--level'); q.add_argument('--show', type=int, default=0); a = q.parse_args()
    C = [{c.name: phrases(c.rows) for c in read(f)} for f in a.files]
    for level, P in C[0].items():
        if (a.level and level != a.level) or len(P) < 20: continue
        o = sorted(((shared(P, c[level]), f) for c, f in zip(C[1:], a.files[1:]) if level in c), reverse=True)
        print(f'{level:10} repeated inside the song {100 * within(P):.0f}%', '| shared with:', ', '.join(f'{100 * s:.0f}% {f.split("/")[-1]}' for s, f in o[:4]))
        if a.show:
            all_ = Counter(p for c in C[1:] for p in {x for _, x in c.get(level, [])}); at = {}
            for b, p in P: at.setdefault(p, int(b // 4))
            for p in sorted(at, key=lambda p: -all_[p])[:a.show]:
                if all_[p]: print(f'    bar {at[p]}, also in {all_[p]} other songs:', ' '.join(p[1]))
