"""Where the strongest sounds of each bar are, in the notation of compose.py, and how well a level sits on them.

python3 strong.py SONG.ssc AUDIO --steps 8 [--bars 12 20]      X marks the strongest places of each bar, as many as you want steps
python3 strong.py SONG.ssc AUDIO --level Hard                  how often a stepped 8th is louder than one left out in the same bar

Write the rhythm of a section with these lines next to you: sit on most of them, leave some out and add a few for the shape of the bar.
"""
import argparse
import numpy as np
from review import hear
from simfile import read

WEIGHT = [1, .7, .95, .7] * 4   # a 16th between the 8ths has to be louder to count


def strong(loud, a, b, steps):
    """loud: attack of every 16th. -> one line for each bar from a to b - 1"""
    out = []
    for i in range(a, b):
        v = np.array(loud[16 * i:16 * i + 16]) * WEIGHT; top = set(np.argsort(-v)[:steps]); s = ''.join('X' if k in top and v[k] > .12 * max(loud) else '.' for k in range(16))
        out.append(f'{i}: ' + ' '.join(s[k:k + 4] for k in range(0, 16, 4)))
    return out


def follows(on, loud, a, b):
    """on: the slots with a step. In every bar by itself: how often a stepped 8th is louder than one without, in percent"""
    o = []
    for i in range(a, b):
        q = range(16 * i, 16 * i + 16, 2); o += [(loud[s] > loud[t]) + .5 * (loud[s] == loud[t]) for s in q if s in on for t in q if t not in on]
    return 100 * float(np.mean(o)) if o else 50.


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter); p.add_argument('song'); p.add_argument('audio')
    p.add_argument('--bars', type=int, nargs=2); p.add_argument('--steps', type=int, default=8); p.add_argument('--level'); a = p.parse_args(); C = read(a.song)
    n = int(max(c.rows[-1][1] for c in C) // 4) + 1; loud = hear(a.audio, lambda s: C[0].time(s / 4), 16 * n)['all']; lo, hi = a.bars or (0, n); hi = min(hi, n)
    if a.level:
        for c in C:
            if c.name == a.level: on = {round(b * 4) for _, b, _, _ in c.rows}; print(f'{c.name}: a stepped 8th is louder than one left out in the same bar {follows(on, loud, lo, hi):.0f}% of the time (chance: 50%)')
    else: print('\n'.join(strong(loud, lo, hi, a.steps)))
