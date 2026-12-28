"""A short way to write long, simple step sequences by hand, for workout versions: one word is one bar.

A song has cells, four steps each that begin with the left foot and end with the right one: cells = dict(a='LDUR', b='LUDR').
The steps of a word are spread evenly over its bar:
  a      4 steps: quarters          ab     8 steps: 8ths          abab   16 steps: 16ths
  LR,a   a comma splits the bar in equal parts: two quarters, then four 8ths      ab,c...  and so on
  aLR;b  three beats, then one: six 8ths and a beat of 16ths                      b!aLR    the same with the burst first
  [LR]U,a   capitals are arrows, brackets a jump, . a rest
A line is "first bar, name: words". ( ... )*4 repeats. ~ in front of a word swaps left and right in it, ^ up and down; in front of a bracket, in all of it.
The first bar is checked against the count, so a missing bar shows at once.
"""
import re
from compose import m, v
from steps import Row

ITEM = re.compile(r'\[[LDUR]{2}\]|[a-zLDUR.]')


def words(text):
    """Takes the repeats and the swaps of whole brackets apart -> list of words"""
    t = re.findall(r'[~^]*\(|\)(?:\*\d+)?|[^\s()]+', text); stack = [('', [])]
    for x in t:
        if x.endswith('('): stack.append((x[:-1], []))
        elif x[0] == ')':
            how, w = stack.pop(); stack[-1][1].extend([how + y for y in w] * int(x[2:] or 1))
        else: stack[-1][1].append(x)
    assert len(stack) == 1, 'brackets: ' + text
    return stack[0][1]


def bar(word, cells):
    """One word -> [(16th, arrows)]"""
    how = re.match(r'[~^]*', word)[0]; w = word[len(how):]; out = []
    if ';' in w: x, y = w.split(';'); parts = [(0, 12, x), (12, 4, y)]
    elif '!' in w: x, y = w.split('!'); parts = [(0, 4, x), (4, 12, y)]
    else: p = w.split(','); n = 16 // len(p); parts = [(i * n, n, x) for i, x in enumerate(p)]
    for at, size, p in parts:
        s = ''.join(cells[c] if c.islower() else c for c in p); q = ITEM.findall(s); assert ''.join(q) == s and q and size % len(q) == 0, f'{word}: {len(q)} steps do not fit {size} 16ths'
        for i, a in enumerate(q):
            a = a.strip('[]')
            if a == '.': continue
            if how.count('~') % 2: a = m(a)
            if how.count('^') % 2: a = v(a)
            out.append((at + i * size // len(q), ''.join(sorted(a, key='LDUR'.index))))
    return out


def rows(text, cells):
    out = []; n = 0
    for line in text.strip().split('\n'):
        head, _, body = line.split('#')[0].partition(':')
        if not head.strip(): continue
        first = int(re.match(r'\s*(\d+)', head)[1]); assert first == n, f'"{head.strip()}" starts at bar {n}, not {first}'
        for w in words(body): out += [Row(16 * n + k, a) for k, a in bar(w, cells)]; n += 1
    return out
