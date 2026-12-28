"""The whole way in one small script, on "Boots of the Damned" from the StepStream Song Pack (the audio comes with the game's download).

python3 boots_from_scratch.py boots-of-the-damned.ogg OUT.ssc

The pins come from listen.py: 140 BPM without drift, so the first and one late beat are enough. The rhythms are the draft made from the sound, with
a few bars written by hand to show how. The pack's own chart was written by hand all the way and is better; do that for a song that matters.
"""
import os, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'scripts'))
from levels import Song

SECTIONS = [(0, 'Intro'), (8, 'March'), (16, 'March 2'), (24, 'Stomp'), (32, 'Gallop'), (40, 'Breakdown'), (48, 'Slam'), (56, 'March 3'), (64, 'Stomp 2'), (72, 'Finale')]
HEAD = [('TITLE', 'Boots of the Damned'), ('ARTIST', 'PactoTech'), ('CREDIT', 'PactoTech. Made with Suno.'), ('MUSIC', 'boots-of-the-damned.ogg'), ('SAMPLESTART', '54.860'), ('SAMPLELENGTH', '13.700')]
s = Song(sys.argv[1], [(0, .007), (272, 116.574)], SECTIONS, HEAD, keep=['Breakdown'])
H, C, S = s.draft(76, 3.4, .05), s.draft(76, 4.3, .16), s.draft(76, 5.4, .30)
for R in (H, C, S): R[40:44] = ['H...............', 'x.......x...x...', 'x...x...x...x.x.', 'x...x.x.x.x.x.x.']       # the band drops out here: rest, then come back in
S[39] = 'xxxxxxxxxxxxx...'; S[71] = 'xxxxxxxxxxxxx...'; C[71] = 'xxxxx.x.xxxxx...'                       # fills at the end of a part
s.make(sys.argv[2], H, C, S)
