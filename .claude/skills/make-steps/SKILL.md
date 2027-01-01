---
name: make-steps
description: Write or rework dance steps (.ssc charts) for a song by hand, so they fit the music, are fun and have the right difficulty. Use when asked to make, chart, fix, review or rate steps for StepStream or StepMania songs.
---
# Writing steps

You are the choreographer. You decide every rhythm and every arrow yourself; the scripts only listen, count and point at trouble. Nothing here
generates steps, on purpose: a generator that hits every official average was tried and its charts had no phrases, nothing you could hum with your feet.

What good steps do:
- **They play the song.** A player should know with closed eyes which part of the song they are in. Pick one thing to follow (drums, bass, riff, voice) and
  switch when the song's focus switches.
- **They have ideas.** Two to four small ideas that belong to this song only, stated, repeated, turned around, saved for the end.
- **They breathe.** Busy next to calm. Official charts have calm seconds at half the average speed, at every level.
- **They feel good underfoot.** Feet take turns. Hard because it is dense, never because it is awkward.

## The way from a song to a chart

1. **Listen.** `python3 scripts/listen.py song.ogg` (needs ffmpeg and numpy) finds the beats (`E0`, the tempo map) and prints for each bar how strong the bass,
   snare/hats and voices/synths attack on each 16th. Check the fit line before anything else: steps on a wrong beat map are worthless. Where the
   music has no beat, use `--attacks` and pin the beats by hand. The lyrics or the story help to find the sections, no more than that.
2. **Map it.** Write down the sections with their first bar, what leads in each, how strong it is from 1 to 5, and the special moments: stops, drops, hits,
   fills. The strongest section gets the most steps, and the strongest one is rarely the first chorus.
3. **Find this song's ideas.** They come from the music, in this order: how much energy a part has, the notes of the riff or
   the voice (their rhythm, up and down, held or short), the tempo. Acting out a line of the words is a garnish: fine where it costs nothing, never where it
   leaves out a strong sound or thins a busy part. Then run `python3 scripts/ideas.py`, which draws a few cards
   at random, and see which of them the song can carry. The draw is there because left alone you will write the same chart every time. Read
   [reference/songbook.md](reference/songbook.md) and don't take an idea that a recent song already owns. Write your choice down in the song's script.
4. **Write the level you know best first** (usually Hard or Expert), section by section, in the notation of `scripts/compose.py`:
   `L.D. U.R. [LR]... l6...` is one bar of sixteen 16ths. Print the matching bars from step 1 next to you while you write.
   Use the numbers in [reference/patterns.md](reference/patterns.md) for the speed and the amount of everything.
   Do each section in two passes: **first the rhythm** (`x` a step, `J` a jump, `h4` a hold), **then the arrows**. Worked out together, the feet win and the music
   loses. `python3 scripts/strong.py song.ssc song.ogg --steps 8` marks the strongest places of every bar in this notation: sit on most of them, leave some out, add
   a few for the shape. Decide beforehand how many steps, jumps and holds the section gets, then count them. First drafts come out half a point to a point too low:
   plan the top of the range for the strongest sections.
5. **Review and rewrite.** `python3 scripts/review.py song.ssc song.ogg --level Hard` lists awkward spots, crossovers, loud beats without a step, the strongest
   8ths you skipped and numbers far from official charts. `python3 scripts/repeats.py song.ssc other1.ssc other2.ssc ...` shows phrases shared with
   other songs. `python3 scripts/strong.py song.ssc song.ogg --level Hard` says how well the steps sit on the sounds inside each bar: our songs have 70 to 87%; well
   below that, look again. `python3 scripts/fixfeet.py song.ssc --level Hard` shows the fewest arrows to change where the feet can't take turns. Expect three or four rounds. Fix every awkward spot; treat the rest as questions.
6. **Rate it.** `cargo run --release -p stepcraft-chart --example rate_dump -- out.csv FOLDER`, column `overall`. Too low: add steps on sounds you skipped, or longer
   streams. Too high: look for the one spot that does it. Never add awkwardness to raise a number.
7. **The other levels.** Write each one anew from the same ideas. An easier level is not the hard one with holes: it plays the main beats of the same phrase.
8. **Finish.** Run the game's song timing check on the result, play it or have it played, and put what you learned in the songbook.

**Levels from 11 to 13**: read [reference/hard.md](reference/hard.md) first. They are not a 10 with more streams: quicker short bursts, no idle verses, chains of jumps among the 8ths, and the song's 9 or 10 as the skeleton.

A **workout version** (simple streams, the "StepStream Workout" pack) has rules of its own: [reference/workout.md](reference/workout.md).

## Feet: the one rule that saves most rewrites

Feet take turns, L belongs to the left foot, R to the right one, U and D to either. So **count**: inside a run, every R is an odd number of steps after every L,
and an L comes an even number of steps after another L. `L.D. U.R.` works (L 1, R 4). `L.D. R...` does not (L 1, R 3): the left foot would have to cross over to R.
The count starts again after a jump, after a long rest, and shifts by one when an arrow comes twice in a row (the same foot taps again).
- Say the feet while you write: l r l r, next bar starts on ... Note it at the end of each bar.
- A three-note burst (`DUD.`) in place of two 8ths shifts the count by one. Two of them bring it back.
- Break the rule only for a crossover you mean: `L D R` turning the body, from Hard up, never on 16ths under about 0.15 s, and always resolved right after.
- The same arrow twice needs about 0.3 s. Two different arrows with one foot need a rest.

## Rocking, and turning

The level 10s players liked best (see the songbook) spend 30 to 50% of their groups of four **rocking** between two arrows (`LRLR`, `UDUD`) and only about 20% on all four arrows.
Our old ones did it the other way round: 50 to 65% on all four, none rocking. So from Hard up:
- Write whole phrases as rocking strings that change their pair in the middle (`LRLRUDUDLR`), in about every second bar. Rocking is fast, easy to read and lets a run be a run.
- Turn (`LDUR`, `RUDL`) where the music turns: the end of a phrase, a build, a shout. A turn is worth something when the bars around it rock.
- Three-note figures like `URD` or `LUL` between 8ths push the chart back to all four arrows; `LRL` and `UDU` don't.
- Don't fill a level with one string (`LRLRUDUD`): used over and over, it made 45% of one level's phrases repeats. Change the pair, the foot that starts or the place where it changes.

## Jumps

- A jump needs room before it: a quarter note is right, an 8th at 130 BPM or slower is the least. No jump inside a run with steps closer than 0.225 s below rating 11,
  and one straight off such a run only as the last hit of a section. From 11 up jumps may follow each other on 8ths, best with one arrow staying, but still never between two 16ths.
- No room before a jump you want? Take out the step before it, not the jump. The small breath makes the hit land harder. The easiest way: let the bar before end on `x...`.
- Don't step on an arrow of the jump right after it, and don't jump twice within a beat at speed.
- Put them where a dancer would stamp: claps on 2 and 4, the hit after a stop, a shouted word. Beat 1 of every bar is the lazy place. Use all six pairs.

## Things that make charts feel alike or dull

Avoid: only steps that visit all four arrows in turn (L D U R, R U D L); a burst in the same place of every bar; the same bar twice where the
music changed; a new rhythm where the music repeats; jumps only on beat 1; no holds. Watch for your own favourites: if `repeats.py`
shows more than about 2% shared with another song, rewrite those bars. Official charts share almost nothing with each other (middle 0%, nine in ten under 2%)
while 5 to 25% of their phrases come back inside the same song.

## What is not allowed

Never copy steps from another chart, official or not. Official charts, audio and anything taken from them stay off this repository; only totals over many charts are here.

## Keep building on this skill

After every song, and every time a player says something about steps: add one line to the songbook (the song and its ideas, or what the player said, the place, and the
change it led to). When the same lesson shows up twice, move it into this file as a rule, and when a rule here turned out wrong, change it. New ideas go in
[reference/ideas.md](reference/ideas.md). Numbers in `reference/official.json` come from `measure.py` run over official packs; measure again only with more charts.
