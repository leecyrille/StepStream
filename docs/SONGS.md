# Where to find songs

StepStream comes with songs of its own, and it plays dance song packs made for StepMania, ITGmania,
Project OutFox and Dance With Intensity: step files in `.ssc`, `.sm`, `.sma` and `.dwi`, with music in
OGG, MP3, Opus, WAV, FLAC, M4A, AAC or AIFF. Steps for other games (Pump It Up, beatmania, taiko, osu!,
Clone Hero) don't fit four arrows, so those don't show up.

## Places with song packs

| Place | What you find there |
|---|---|
| [StepMania Online](https://stepmaniaonline.net/) | A big searchable collection of StepMania packs. Search by song, artist or pack, and download whole packs. |
| [StepMania forums: Songs](https://www.stepmania.com/forums/songs/) | Songs and packs shared on StepMania's own site. Many posts are years old, so some links no longer work. |
| [OutFox Serenity](https://projectoutfox.com/outfox-serenity) | Project OutFox's free pack, made to be safe to stream. It has songs for many kinds of games. StepStream plays the ones with dance steps. |
| [Club Fantastic](https://wiki.clubfantastic.dance/) | Free original songs, with steps from beginner to expert. The packs can be downloaded on their own. |
| [ITG Packs](https://itgpacks.com/) | A long list of packs for ITG players, mostly hard ones. |

These sites have nothing to do with StepStream, and we don't check their packs. Some packs use
music without the artist's permission. If you stream or post videos, check the songs first.

The first StepStream release also has the
[Starter Songs](https://github.com/leecyrille/StepStream/releases/download/v0.1.0/STEPcraft-Starter-Songs.zip):
16 songs from OutFox Serenity under free licences.

## Make your own

- [Make a song with Suno](MAKE-A-SONG.md)
- [Make steps with an AI agent](MAKE-STEPS.md), and how to test them before you share them

## Add a pack

1. Download the pack and unzip it. You should have one folder with a folder for each song inside.
2. Move that folder into your songs folder:
   - Windows: `%APPDATA%\STEPcraft\config\Songs`
   - Linux: `~/.config/stepcraft/Songs`
   - Batocera: `/userdata/roms/stepcraft`
3. Start StepStream. If it is already open, choose Settings > Songs > Rescan now in StepStream Unlocked.

## Keep songs with words out of the menus

StepStream never picks a song marked as having lyrics for its menu music. To mark one, open its `.ssc`
or `.sm` file in a text editor and add this line near the top, under `#TITLE`:

`#STEPSTREAMLYRICS:YES;`

Write `NO` instead for a song without words: the menus prefer those. StepMania and ITGmania skip the line.

## Pick the visuals for a song

A song can call up visualizer presets at certain beats. Add a line like this in the same place:

`#STEPSTREAMPRESETS:128=Train,160=;`

It shows the preset named Train from beat 128, then goes back to the usual ones at beat 160. Use the
file name of any preset you have, or one of the four that come with the game: `Train`, `Train tunnel`,
`Black ship` and `Cthulhu`.
StepMania and ITGmania skip this line too.

A song can also bring presets of its own: put the `.milk` files in the song's folder, and the pictures they use in a
folder named `textures` beside them. Call them up by name with the line above. Beowulf's Last Fight does this for its dragon. Without that line they show for the whole song.

## Use songs you already have

Do you already have StepMania, ITGmania or OutFox? In StepStream Unlocked, open Settings > Songs and
add its `Songs` folder. Nothing is copied.
