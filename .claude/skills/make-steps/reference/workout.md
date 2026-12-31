# Workout versions

Every song of the StepStream Song Pack also has a version in the "StepStream Workout" pack (Lee, December 2026: "simple streams, maybe four different difficulties", starting at intermediate).
They are for exercise: the legs work, the head doesn't. Here plain streams are the point, so most of the advice about variety in SKILL.md is turned down, not off.

## Rules

- Feet take turns from the first step to the last. No crossovers, no arrow twice in a row, no holds, no bombs.
- One jump at a landing at most, with a beat of room before it, and one as the last hit.
- **Never stop.** Where the music rests, walk: `LR` (half notes) or a step a bar. A gap over 2 seconds only where the music has no beat at all.
- **Start fast.** Quarters from the first beat of the music, and the level's normal speed within about 10 seconds, even when the song itself opens quietly. The warm-up is the quarters.
- Only quarters, 8ths and 16ths. One song may have one rhythm of its own (the dotted 8ths of Soft Shoes, the 3-3-2 of Objects Underfoot).
- Each song has one idea and two to four cells of four steps. A cell stays for at least four bars, so nobody has to read. Change it where the song changes section.
- No foot goes from up to down (or back) in two steps of a 16th run ("candles"). Turn the next figure over (`^`) when one shows up at the seam.
- Effort follows the song: the busy bars in the chorus, walking and quarters in the quiet parts, the longest stretch at the end.

| Level | Slot | Steps | Rating |
|---|---|---|---|
| Medium | Medium | quarters, some half bars of 8ths; 2.3 to 2.9 a second | 5 to 5.9 |
| Hard | Hard | steady 8ths, about 4 a second | 6.6 to 7.5 |
| Expert | Challenge | 8ths with one beat of 16ths every other bar or so | 7.9 to 9.1 |
| Expert+ | Edit, `#CHARTNAME:Expert+` | 8ths with half and whole bars of 16ths, two bars at most in a row | 8.7 to 10.3 |

The Fitness rating should be the same as Technical or higher from Hard up to Expert. At 175 BPM a bar of 16ths is too fast for these levels: bursts of four are the limit there.

## Writing them

`scripts/cues.py` reads a short notation, one word a bar, so a whole level fits on a screen and the order of the song stays visible:

```python
cells = dict(p='UDUD', w='LDUR')          # four steps each, from the left foot to the right one
rows = cues.rows("""
0 Intro: LR LR p p
4 Verse: LR,p LR,p pp pp
8 Chorus: pLR;w p,ww wwww ^pp
""", cells)
```

Give the bar number at the start of each section: the script stops when the count is off. Then `steps.notes`, `steps.check` and `rate_dump` as for any other level.

## The files

- Pack folder `StepStream Workout`, the song's folder name as in the normal pack, the title with " (Workout)" behind it.
- No audio: `#MUSIC:../../StepStream Song Pack/<song>/<file>.ogg;`, and `#BACKGROUND` the same way. The banner is the normal one with a WORKOUT ribbon.
- `#OFFSET`, `#BPMS`, sample and tags are copied from the normal version. When they change there, change them here.
