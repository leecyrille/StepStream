"""Draws random ideas for a new chart, a different set each time:   python3 ideas.py [how many of each kind, default 2]"""
import os, random, sys

text = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'reference', 'ideas.md'), encoding='utf-8').read(); deal = random.SystemRandom()
for part in text.split('\n## ')[1:]:
    name, *lines = part.split('\n'); cards = [x[2:] for x in lines if x.startswith('- ')]
    for c in deal.sample(cards, min(len(cards), int(sys.argv[1]) if len(sys.argv) > 1 else 2)): print(f'{name:7} {c}')
