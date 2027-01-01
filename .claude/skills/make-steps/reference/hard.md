# What 11 to 13 does differently

Official In The Groove and Dance Dance Revolution single charts, sorted by the game's own rating: 76 charts from 9 to 10, 68 from 10 to 11, 36 from 11 to 12 and 18 from 12 to 14
(January 2027, `scripts/study_hard.py`). Each cell is the middle chart, brackets hold the middle half. Totals only, no chart is in this repository.

| Rating | 9 to 10 | 10 to 11 | 11 to 12 | 12 to 14 |
|---|---|---|---|---|
| Steps a second, whole song | 4.8 | 5.5 | 6.4 | 7.2 |
| Busiest 12 seconds | 6.2 (6.0-6.7) | 7.4 (7.1-8.1) | 8.7 (8.0-9.2) | 9.8 (9.2-10.7) |
| Busiest 4 seconds | 7.0 | 8.2 | 10.0 | 11.5 |
| Time with fewer than 4 steps a second, % | 23 (13-35) | 14 (8-20) | 11 (5-16) | 4 (2-10) |
| Time with more than 8 steps a second, % | 0 | 5 | 18 | 31 |
| Gaps of 0.06 to 0.085 s, % of all | 0 | 0 (0-11) | 19 (0-39) | 31 (10-47) |
| Groups of three under 0.135 s a step, a minute | 13 | 16 | 27 | 19 |
| Groups of 5 to 8, a minute | 2.6 | 6.9 | 6.5 | 11 |
| Runs of 9 to 16, a minute | 0 | 1.1 | 1.6 | 4.0 |
| Runs of 17 and more, a minute | 0 | 0 (0-1) | 0.6 (0-2) | 2.4 (1-4) |
| Jumps a minute | 21 (12-29) | 23 (18-35) | 34 (17-45) | 43 (24-48) |
| Jumps right after a jump, a minute | 6 | 10 | 12 | 18 |
| of those, less than 0.3 s apart, % | 33 | 35 | 63 | 75 |
| Jumps with a step under 0.14 s before **and** after, a minute | 0 | 0 | 0 | 0 (0-1) |
| Jumps in runs of 0.14 to 0.225 s a step, a minute | 0.5 | 3.3 | 5.9 | 15 |
| Holds a minute | 14 | 13 | 22 | 17 |
| Same arrow again within 0.225 s, a minute | 7 | 9 | 10 | 15 |
| Crossovers under 0.14 s, a minute | 0.5 | 1.2 | 0.6 | 5.8 |
| Groups of four in a run: back and forth / all four arrows, % | 11 / 22 | 10 / 25 | 10 / 27 | 9 / 29 |
| Where the busiest 12 seconds are, % of the song | 56 | 67 | 70 | 82 |
| Stops of 0.45 to 1 s, a minute | 6.5 | 5.6 | 4.7 | 3.5 |

## In plain words

1. **Quicker bursts, not endless streams.** Most fast steps come in short groups of three to eight, and they come faster. The middle 11 has no run of more than 32 such steps, the middle 12 about one a minute.
2. **The easy stretches go, the stops stay.** Verses that idle at 9 keep moving at 12. The half-second stops survive, and a hit after one still lands.
3. **Twice the jumps, in chains.** Two to four jumps an 8th apart, and from one to the next an arrow usually stays (46 to 76% of cases, by tempo) (`A.Q.`, `V.Z.`: left+right, left+down; up+down, left+up).
   Jumps sit among 8ths. Practically no official chart puts one between two 16ths, so the rule about jumps in fast runs holds at every level.
4. **The same arrow twice on 8ths** comes back as a spice, never on 16ths.
5. **The rhythm of a song's 11 or 12 is its 9 or 10, filled in.** In 33 pairs of charts of the same song the harder one keeps 94% of the steps' places and adds 40% more, mostly 16ths and 8ths, and about 23 jumps.
   Only one arrow in five is the same, so the arrows are written anew.
6. **The peak comes late**, after about three quarters of the song.

## By tempo

- **115 to 150 BPM:** 16ths alone end near 11 (11.4 in a test at 138 BPM). Official 11s here have a quarter of their gaps quicker than a 16th, 12s up to half: groups of three to seven 24ths or 32nds that start on a beat or on the 8th and mostly land on the next beat.
  Only 7 of the 54 charts above 11 are this slow, so an 11 to 12 at 130 BPM is unusual and has to be earned with the music: drum rolls, trills, runs in the lead.
- **150 to 175 BPM:** groups of three and five 16ths and jump chains make an 11; whole bars of 16ths and a few 24ths a 12.
- **175 BPM and up:** groups of three 16ths, 27 a minute, in a floor of 8ths make an 11; groups of five and nine, and more jumps, a 12.
- Busiest tenth of the bars at 115 to 150 BPM: 11 steps at 9 to 10, 13 at 10 to 11, 16 at 11 to 12, 17 at 12 to 14.
- Groups of three turn over: at 9 more than half go there and back (`LUL`), from 11 on most go on to a third arrow (`LUR`).

## Writing it

- Start from the song's 9 or 10. Keep its rhythm, fill the gaps the music fills, then write new arrows.
- A bar without a hole is for the climax. Everywhere else leave an 8th open behind a quick group, or the level turns into the one stream all hard charts share.
- In a long even run a simple check keeps the feet right. If the left foot starts a bar, every odd place may be L, D or U and every even place R, D or U. Groups of four, six and eight keep the order; a group of three or five turns it over.
- Groups finer than 16ths are written by the beat: a beat of six places (`LRUDLR`) is 24ths, of eight is 32nds, of three is triplets. See `compose.py`. `fixfeet.py`, `strong.py` and parts of `review.py` still think in 16ths, so check the finer groups by eye.
- Our first 12 at 138 BPM was mostly full bars of 16ths: 12.3, and 26% of its phrases were repeats. With holes and groups of six 24ths in their place it had fewer steps, 12.5, and 13% repeats.
- **Don't let every quick group be a trill.** In our first draft of 36 levels nearly every beat of 24ths was `LRLRLR` or `DUDUDU`: two songs shared 5% of their phrases on average and up to 26%, and a quarter of the groups of four
  went back and forth (official 9%). Giving each song two or three figures of its own for those beats, another pair in every section, with a plain trill every third time, brought that to 1.7% and 15%, at the same rating.
- Official charts go to a third and fourth arrow more than ours still do. When in doubt, turn instead of trilling.
