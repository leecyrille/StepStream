# Official charts in numbers

Measured with `scripts/measure.py` on 1,330 single charts of 294 songs from In The Groove 1 and 2 and Dance Dance Revolution, sorted by the game's own
rating (`rate_dump`, column `overall`), not by the number on the chart. Each cell is the middle chart; brackets hold the middle half. Totals only: no
chart or part of one is in this repository. `official.json` has more rows and is what `review.py` reads.

| Rating | 1 to 3 | 3 to 4.5 | 4.5 to 6 | 6 to 7 | 7 to 8 | 8 to 9 | 9 to 10 | 10 to 11 | 11 to 12 | 12 to 14 |
|---|---|---|---|---|---|---|---|---|---|---|
| Charts | 332 | 187 | 212 | 161 | 126 | 114 | 76 | 68 | 36 | 18 |
| Notes a second | 0.8 (0.6-1.1) | 1.6 (1.5-1.8) | 2.3 (2.1-2.5) | 3 (2.8-3.1) | 3.5 (3.4-3.8) | 4.2 (3.9-4.4) | 4.8 (4.4-5) | 5.5 (5.3-5.9) | 6.4 (5.9-6.6) | 7.2 (6.7-7.4) |
| Busiest 4 seconds | 1.5 | 2.5 | 3.2 | 4.2 | 5 | 6 | 7 | 8.2 | 9.8 | 11 |
| Calm seconds (lowest 10%) | 0.5 | 1 | 1.5 | 2 | 2.5 | 2.8 | 3.2 | 3.5 | 3.8 | 4.5 |
| Steps on beats, % | 100 | 100 | 83 | 68 | 56 | 51 | 44 | 40 | 40 | 39 |
| on 8ths, % | 0 | 0 | 17 | 29 | 35 | 36 | 35 | 33 | 32 | 32 |
| on 16ths, % | 0 | 0 | 0 | 0.2 | 5.1 | 7.1 | 18 | 23 | 21 | 22 |
| Longest run under 0.225 s a step | 1 (1-1) | 1 (1-1) | 3 (1-5) | 6 (4-9) | 15 (8-26) | 29 (16-41) | 44 (27-79) | 71 (52-129) | 96 (61-148) | 114 (99-182) |
| Longest run under 0.135 s a step | 1 | 1 | 1 | 1 | 2 | 5 | 8 | 17 | 21 | 49 |
| Jumps, % of rows | 4.3 (1.7-7.8) | 5.8 (3.2-9.9) | 7.8 (4.5-12) | 7.5 (5-12) | 7 (4.7-10) | 6.8 (4.6-10) | 7.3 (4.1-11) | 6.9 (5.2-10) | 8.9 (4.1-11) | 9.3 (5.9-11) |
| Jumps inside fast runs | 0 | 0 | 0 | 0 | 0 | 0 | 1 | 6 | 10 | 26 |
| Jumps on beat 1, % | 100 | 50 | 30 | 23 | 24 | 21 | 18 | 20 | 21 | 20 |
| Jumps on beats 2 and 4, % | 0 | 11 | 34 | 40 | 36 | 35 | 33 | 30 | 30 | 32 |
| Jumps between beats, % | 0 | 0 | 0 | 6.1 | 12 | 18 | 29 | 29 | 26 | 26 |
| Jumps left+right, % | 100 | 64 | 41 | 29 | 27 | 25 | 27 | 26 | 25 | 24 |
| Jumps up+down, % | 0 | 20 | 22 | 22 | 21 | 20 | 20 | 20 | 20 | 20 |
| Holds per 100 rows | 0 (0-5.1) | 5.5 (2.2-9.4) | 5.9 (3.1-8.9) | 5 (2.5-8.5) | 5 (2.5-8.1) | 4.1 (2.2-6) | 4.6 (2.3-7.4) | 3.6 (1.9-6.8) | 5.2 (2.4-8.3) | 4 (3.4-6.3) |
| Hold length, beats | 3 | 2 | 2 | 2 | 1.5 | 1.5 | 1 | 1 | 1 | 0.8 |
| Holds with steps during, % | 0 | 0 | 14 | 20 | 24 | 20 | 28 | 28 | 19 | 24 |
| Same arrow twice, per 100 | 28 | 19 | 11 | 7 | 5.6 | 5.5 | 5.4 | 4.5 | 3.9 | 3.2 |
| Crossovers per 100 | 0 | 1.2 | 1.4 | 2.3 | 2.7 | 3.3 | 2.7 | 3.3 | 2.1 | 3.1 |
| Groups of 4 on all four arrows, % | 0 | 12 | 19 | 20 | 21 | 21 | 21 | 24 | 25 | 28 |
| Groups of 4 back and forth, % | 0 | 6.8 | 7.1 | 8.1 | 7.2 | 7.7 | 8.9 | 9.1 | 8.4 | 8.5 |
| Bars with the rhythm of 4 bars before, % | 57 | 38 | 33 | 26 | 20 | 22 | 22 | 19 | 18 | 21 |
| Different bar rhythms, % of bars | 7.3 | 12 | 22 | 29 | 34 | 35 | 39 | 41 | 44 | 39 |

The levels of the StepStream Song Pack aim for about 1.4 (Beginner), 3.6 (Easy), 5.4 (Medium), 7.4 (Hard), 8.5 (Expert, `Challenge` in the file) and 10 (Expert+, in the `Edit` slot); some songs have a second Expert+ at 11 to 13.

## What a bar holds, by tempo

What the fifteen songs of the StepStream Song Pack needed for those ratings (steps a bar over the whole song, calm parts included, December 2026):

| Tempo | Running steps | Hard | Expert | Expert+ 9 to 10 |
|---|---|---|---|---|
| 98 | 16ths; no jumps inside them, 8 to 16 in a row | 7 | 8.5 | 10 |
| 125 to 130 | 8ths, with groups of three 16ths; runs of 7 to 15 on Expert+ | 5.5 | 7 | 8.5 |
| 135 to 141 | the same; 16th runs up to about 9 on Expert | 5 | 6.5 | 8 |
| 175 to 178 | 8ths are the fast steps: no 16ths on Hard, a rare `xxx.` on Expert, groups of three but hardly any of five on Expert+; a quarter of room before every jump | 4 | 4.6 | 5.5 |

Busy bars hold half as much again. A slow song may end half a point lower: don't stuff it.

## What it says

- Speed is most of the difficulty. Jumps, holds and crossovers stay about the same from 5 to 11; only speed and the length of runs grow.
- 16ths start at 6 to 7 as a rare spice. Below 9 they are short bursts; long 16th runs belong to 10 and up.
- About 7 rows in 100 are jumps at every level, more often on beats 2 and 4 than on beat 1. Jumps inside fast runs start at 9 and are common only from 11.
- The same arrow twice in a row, with the same foot, is normal everywhere there is time for it, most of all on easy levels.
- Only one group of four steps in five touches all four arrows. Most phrases live on two or three.
- A bar has the rhythm of the bar four before it once in four or five times. Official charts repeat phrases but vary them.
- No empty bars in the middle chart, and the last quarter has as many steps as the first.

## How they follow the music

Measured on the same packs with the audio (1,433 charts):

- Nearly every strong beat gets a step (85%). Of the strong 8ths 40% are stepped at rating 6 to 7.5 and 70% at 9 and up; of the strong 16ths 5% and 35%.
- Given an 8th or 16th with a step and one without, the stepped one has the stronger attack 60 to 80% of the time. Charts choose, they don't transcribe.
- What they choose follows the snare, the hats and the melody. The bass alone says almost nothing about where the steps are.
- Jumps are **not** on louder beats than other steps (52 to 56%, chance is 50%). They follow a pattern or a phrase, not the volume.
- Two bars that sound alike get the same rhythm in 40 to 60% of the cases; bars that sound different in 5 to 15%.
- Bars with more going on get more steps, but only loosely.
- The direction of a melody and the direction of the arrows are unrelated (51%), and so are repeated notes and repeated arrows. If you use such a link, it is your
  idea, and players can feel it because most charts don't have it.

What changes from 11 up, and how slow songs get there, is in [hard.md](hard.md).
