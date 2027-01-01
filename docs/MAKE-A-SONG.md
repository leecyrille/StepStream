# Make a song with Suno

How to make a song that works in a dance game with [Suno](https://suno.com), an AI music generator. The seventeen songs that
come with StepStream were made with it. The next guide is [Make steps with an AI agent](MAKE-STEPS.md).

Suno's plans and terms below were checked on December 28, 2026. They change, so look them up before you publish.

## Before you start: get a paid plan

- **Free plan:** songs are only for yourself, and can't be used commercially. Don't put them in a pack for other people.
- **Paid plans:** songs you download while you pay come with the right to use them commercially, games included, and you keep that right
  if you cancel. Pro is $10 a month, or $8 if you pay for a year, and has 20 downloads a month.

Subscribe first, then make and download the song. [Suno's page about rights](https://help.suno.com/en/articles/9601665) and
[its terms](https://suno.com/legal/terms) have the details. A few things people miss:

- You can make far more songs than you can download. Listen on Suno, and download only the one you picked.
- Download with Suno's own button. Recording the stream isn't allowed.
- Start from your own idea. A remix of someone else's song can't be used commercially on any plan.
- The right to use a song isn't the same as a copyright. Whether you can stop others from using an AI song depends on your country.
- You may not use the songs to "power, enable or train" other AI. [How that fits with writing steps](MAKE-STEPS.md#what-the-agent-hears).

## 1. Decide what the song is about

Pick one clear idea before you open Suno: a story, a place, a joke, a mood. Then decide:

- **Speed.** Most of our songs are between 125 and 150 BPM. At 175, even two plain steps a beat are fast.
- **Length.** Most dance game songs are between one and a half and a little over two minutes. Our songs that tell a story are 3 to 4:30.
- **Changes.** The steps follow the music. If the music does the same thing for two minutes, so do your feet. Plan a quiet part, a
  build and a finale that is bigger than everything before it.

## 2. Describe the sound

On Suno's Create page, choose the mode with separate fields for lyrics and style (Advanced, also called Custom). These are the real
settings of Sinister Steps, one of our songs:

**Styles**
> Dark synthwave metal, 130 BPM, D minor, steady tempo, crushing distorted synth bass, sinister horror-film lead synth, pounding gated
> drums, heavy, menacing, relentless, cinematic. The second half is much darker and lower than the first

**Exclude styles**
> vocals, vocal chops, choir, spoken word, fade-out, tempo changes, long ambient intro, lo-fi, uplifting, bright, major key, nostalgic 80s pop

What to take from it:

- Name the BPM and write "steady tempo". Suno often lands 2 to 5 BPM off, which is fine as long as the tempo holds.
- Describe drums and bass. They are what people step to.
- Exclude "fade-out", "tempo changes" and "long ambient intro". All three are hard to dance to.
- Describe the sound you want. Don't name an artist or a song.

## 3. Write a map of the song

The lyrics field is also where you say what happens when. Put each section in square brackets. For Sinister Steps, which has no words, this was all of it:

```
[Intro: pounding kick and distorted bass riff]
[Drop: heavy stomp, horror lead]
[Build: tension rises]
[Second Drop: bigger, more layers]
[Breakdown: slow heartbeat kick, low ominous drone]
[Half-time Slam: darkest, lowest section]
[Finale: brutal, full speed]
[Outro: final riff, one last hit]
[End]
```

End with "one last hit" and `[End]`. Our versions of this song without a map ended abruptly, the ones with it on a final hit.

**With singing**, write the words under each section:

- The number of lines decides the length. About 36 short lines gave us 3 minutes, 45 gave 3:30, and 60 gave 4:30. Fast words need more lines.
- Writing "three minutes" in the style does nothing. If your screen has a Duration setting, use it together with the right number of lines.
- Use plain words. If you have to explain a line, change it.
- For a stop before a drop, `[Dead stop. Two seconds of silence]` and then `[Drop: the full beat slams in at once]` worked
  best for us. "Total silence" gave gaps of up to 29 seconds.
- A line that players can act out is a gift for the steps. In "Sir, Are You OK?" the singer calls "Left! Down! Up! Right!", and those are the arrows.

## 4. Make several versions and pick one

Each try gives you two versions. Make at least four before you decide, and change one thing at a time. Listen to each from start to end and ask:

- Can you tap your foot to it all the way through? Listen for places where the beat wobbles or disappears.
- Do the parts sound different from each other? Is the finale the biggest one?
- Does it end properly, or is it cut off?
- Can you understand the words?
- Do you still like it the third time? You will hear it far more often than that.

If one line is wrong, ask Suno to change that line and keep the rest. You don't have to start over.

## 5. Download it

Download the WAV if you can, else the MP3. Keep the original file. Give the song its final name, and check that no well-known song has it already.

## Let an AI agent do it

Suno has a [connector for AI assistants](https://help.suno.com/en/articles/14551425), in beta. We made most of our songs that way: tell the agent
the idea, let it write the style, the map and the words, and pick from what comes back. It uses the same credits. Decide with your own ears: the agent can't
hear the song the way you do.

## Say how it was made

Write "Made with Suno" in the credits. Some players and some websites don't want AI music, and they should be able to tell.

**Next: [make the steps](MAKE-STEPS.md).**
