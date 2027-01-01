# Songbook: what each song owns, and what players said

Take none of a recent song's ideas for the next one.

## Songs

- **Sinister Steps** (Hard and Challenge written with this skill, December 2026): creeping, the same arrow twice and then a step away; a down-up-down shuffle on beat 3 where the
  hats double; stomps on one pair of arrows, twice, then a run. Left+right is kept for the landings and the slam. One long hold on both arrows starts and ends it.
- **Expert+ 11 to 13** (December 2026, written with this skill; nobody has played them, the numbers are the game's rating):
  - **Trial by Arrow 13** (12.7): one foot nails its arrow while the other walks round it (`LDLU LRLD`), the gallop `X.XX`, and volleys of jumps that walk round the pad with one arrow staying.
  - **Beowulf's Last Fight 12** (11.7): the break rhythm `XX.X X.X.`, sweeps across the pad (`LDUR UDLD`) for the sword and the dragon, shield stomps to one side and the other, jumps half a beat late in the beer hall. The parts without a beat are the ones of its Expert+ 10.
  - **Boots of the Damned 11** (10.5): marching triplets of steps, `XXX.`, that start again on the same foot, stomp and stomp, a slow gallop `X..X`, two hands at the slam.
  - **Fast Dark Socks 11** (10.9): rolls of three arrows against the beat (`LDU RDU`), later with a jump on every third step.
  - **Useful Engine 11** (10.7): the only one that is mostly plain streams: two arrows go round like a wheel, then one foot shifts. Jump hits in 3-3-2.

- **The Water's Fine** (all six levels written with this skill, December 2026; nobody has played them): slow drum and bass at 125, a diver and the thing that talks to him.
  Down is the water, so there is no Down in the verses on land, and the first one is where he sinks. Down+up jumps belong to the creature's voice; three in a row are its three eyes.
  Each depth he calls out is a hold on Down, one beat longer every ten metres. The drums leave out the third beat, and the step comes half a beat later.
  "I breathe" is a wave that rolls out and back (`LDUR UDLD`), on Expert+ in the choruses too. "Come on in" is `R.U.D`, "a row of old shoes" is left-right pairs, "you were six" is six steps.
- **StepStream Workout** (all fifteen songs, four levels each, December 2026, written by hand with `cues.py`; nobody has played them). One idea a song: Sinister Steps, one foot stays home and the other creeps;
  Trial by Arrow, a nailed arrow and volleys of four; Fast Dark Socks, rolls of three; Boots of the Damned, a left-right march; A Slow Descent, running first and walking at the end;
  Soft Shoes, the dotted-8th stutter; Objects Underfoot, a square and its mirror, 3-3-2 in the "Threes"; Useful Engine, pistons, then wheels; Backyard Zoomies, sprints and trots; Sir, an escalator, one step up a phrase;
  Erich Zann, the bow going back and forth; The Last Watch, oars; Beowulf, sword sweeps, the harp parts to recover; Nothing Happened (its folder is The Man Who Didn't Press It), a clock;
  The Water's Fine, a kick in the deep and a wave that comes back.
  They share 30 to 80% of their phrases with each other. That is expected here and only here.

The thirteen older songs of the StepStream Song Pack were made by a script before this skill existed. They share 5 to 20% of their phrases with each other; official charts share 0 to 2%. Write them anew when you touch them.

## What players said

| Said | What was there | What we do now |
|---|---|---|
| Doubles inside fast streams are super hard, I fail all of them | 108 jumps in runs with 0.154 s between steps; 43% missed, none where there was room | No jump inside a run faster than 0.225 s a step below rating 11 |
| Doubles tight against bursts are very hard | Jumps straight off an 8th or a burst | A quarter note of room before a jump, bursts right after one are fine |
| Gallops between doubles are tough for that level | A 16th pair with a jump within a beat on both sides, on Hard | One jump of the two goes |
| Midrange songs often have longer streams too, not just technical combinations | Hard levels with short tricky figures only | Give a chorus on Hard a stream of 20 to 60 even 8ths |
| A couple of spots I got pinched bad | A step right after a jump on one of its arrows | Not under 0.2 s |
| The nine footer has a huge difficulty spike | One long run of 16ths in an otherwise even chart | On Challenge, 16th runs stay around 9 notes from 130 BPM up, unless the whole song is about streams |
| Workout version starts out way too slow for a workout (Beowulf's Last Fight, 10) | One step a bar for 24 seconds, full speed after 28 | Quarters from the first drum, full speed after 5 seconds, on all four levels |
| I don't want them all with the same patterns | Charts made by one script | Ideas drawn per song, and `repeats.py` before a song is done |

## What we learned while writing

- **Streams make charts alike.** With the feet taking turns there are only a few hundred different eight-step phrases in an unbroken 16th stream. The first version of the five charts above shared 15 to 30% of their phrases; official charts rated 11 and up share 0.4% in the middle and 5% at most in 97 of 100 pairs. Give every song its own rhythm and its own way through a stream, keep plain streams for one song, and look at the pairs with `repeats.py` before a song is done.
- Taking notes out to make charts different cost up to a whole rating point. What brings a chart to 12 or 13 is how full its busiest tenth is, so put the runs back in the song's own patterns.
- Fast steps are half of a rating. At 125 BPM a level full of 8ths with bursts of nine 16ths ends near 8.1, and one with bars of 16ths near 9.1. Don't stuff a slow song to reach the usual 8.5 and 10.
- A wave of six (`LDURUD`, over and over) is comfortable and turns over by itself at every bar, but it's still a plain stream: The Water's Fine's Expert+ shares 14% of its phrases with Beowulf's.
- The tempo sets the ceiling: full 16th streams end near 11 at 130 to 140 BPM and near 12.7 at 175.
- **Rhythm before arrows** (December 2026, a test with cheaper models on Sinister Steps, not played yet). Asked for rhythm and arrows together, they wrote rows of even 8ths with under 2% jumps, and the steps hardly
  followed the sound. With the strongest places of each bar marked, the rhythm written first and a set number of jumps and holds, the same model sat on the music like our own levels do.
  Rewriting a whole level after a list of faults made it worse as often as better; writing one section three or four times and keeping the best worked.
