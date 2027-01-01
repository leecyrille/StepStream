# Make steps with an AI agent

How to get good steps for your song from an AI agent, and how to test them before anyone else plays them. You need a song first:
your own, one you may use, or [one you made with Suno](MAKE-A-SONG.md).

StepStream comes with a skill called [make-steps](../.claude/skills/make-steps/SKILL.md): instructions that teach an agent to write steps by hand. It
isn't a generator. The agent decides every arrow. Small programs find the beat, point at awkward spots and
compare the numbers with 1,330 official charts.

**The agent can't dance. Playing the steps is your part, and no song is finished without it.**

## 1. Choose the agent and its effort level

You need an agent that can read files and run programs on your computer, such as Claude Code or Codex. A chat window alone isn't enough. Use the strongest
model you have: this is slow, careful work, and every level goes through several rounds of checking and rewriting.

The effort level says how much an agent thinks and checks before it stops.

| Effort | Use it for |
|---|---|
| Low | Not for steps. The agent checks less, and checking is most of this work. |
| Medium | One level, or fixing the spots you found while playing |
| High | A new song with all its levels. **Start here.** |
| Higher than high | We haven't tried it. It costs more. Try it if high keeps skipping the checks. |

In Claude Code, type `/effort high`. In Codex, type `/model` and pick the model and the effort. Check what yours is set to, because some models start at low.

This is what we have used ourselves:

| Steps | Agent | Effort |
|---|---|---|
| Five levels rated 11 to 13 (December 2026) | Claude Code, Claude Opus 5.6 | Medium |
| The other 38 levels rated 11 to 13 (January 2027) | Claude Code, Claude Opus 5.6 | Not noted |
| Workout versions of our songs | Claude Code, Claude Opus 5.6 | High |
| The other levels of our nineteen songs, 114 levels | Claude Code, Claude Opus 5.6 | Not noted |

So the table above is our advice, not a test result: we can't say yet which effort gives better steps. We haven't tried Codex or any other
agent. The skill is a text file and some Python programs, so others should be able to use it. If you try one, tell us how it went.

## 2. Set it up

1. Install [Git](https://git-scm.com/downloads), [Python](https://www.python.org/downloads/) and [FFmpeg](https://ffmpeg.org/download.html). The agent can help with this.
2. Get StepStream's files: `git clone https://github.com/leecyrille/StepStream.git`
3. Beside it, make a folder for your songs, with a folder for the pack and one for the song inside. Put the music there: `My Songs/My Pack/My Song/song.ogg`.
   If you want another format than the one you downloaded, convert it now. Converting later can shift the timing.
4. Start the agent in the `StepStream` folder.

With [Rust](https://rustup.rs) installed too, the agent can work out the game's rating by itself. Without it, you read the rating in the game.

## 3. Ask for the steps

Copy this and change the parts about your song:

```
Read .claude/skills/make-steps/SKILL.md and follow it to write steps for
"../My Songs/My Pack/My Song/song.ogg".

Title: My Song. Artist: My Name. Credit: "My Name. Made with Suno."
It has no lyrics.
What it is about: a chase through an empty mall. It should get more frantic until the end.

Write Hard first, aiming for a rating of 7 to 8. Run the review, fix every awkward spot, then
stop and tell me which ideas you used and where, so I can play it.

Put the .ssc file next to the music. Don't change anything in the StepStream folder.
```

- **Say what you hear**: where the energy peaks, which riff or melody the feet should follow. That matters more than the words. Lyrics help the agent find the sections.
- **Start with one level.** Play it, say what you think, and ask for the others once you like it. Mistakes in the first level end up in all of them.
- **One song per conversation.** It keeps the ideas of one song out of the next.
- **Ask what it checked.** It should tell you that the beat fits the music within about 5 ms, that no awkward spots are left, and which phrases
  the song shares with others. If it can't, tell it to run the review again.

When you like the first level, ask for Beginner, Easy, Medium and Expert, each written new from the same ideas.

### What the agent hears

It doesn't hear the song. A program on your computer measures where the sounds are, and the agent reads the numbers. This matters for two reasons: only you can tell
if the steps fit the feeling of the song, and Suno's terms don't allow using its songs to "power, enable or train" other AI. We think reading measurements is fine, but Suno
hasn't told us so.

## 4. Play it before you share it

Start StepStream Unlocked, open Settings > Songs and add your `My Songs` folder. Choose Rescan now there each time the agent has changed the steps.

**First, the timing.** Open Settings > Song timing and run the check. Your song should say it is on time. If it doesn't, give the agent the result.
No other test means anything until this is right.

**Then play every level at least twice.** The first time shows if you can read it. The second time shows if it feels good. Play on what it is meant for: a
keyboard hides steps that are awkward for feet.

### Does it flow?

- Can you tell with closed eyes which part of the song you are in?
- Do your feet take turns, or do you get stuck on the wrong foot?
- Is there time before each jump?
- Are there calm moments between the busy ones?
- Do the steps repeat when the music repeats, and change when it changes?

### Does it fit its level?

These are typical numbers from official charts. The rating is the game's own number, not the one written in the song file.

| Level | Rating | Steps a second | What belongs there |
|---|---|---|---|
| Beginner | 1 to 2 | about 1 | Steps on the beat, almost no jumps |
| Easy | 3 to 4 | 1 to 2 | Steps on the beat, a few jumps with lots of room |
| Medium | 5 to 6 | 2 to 3 | Some steps between the beats |
| Hard | 7 to 8 | 3 to 4 | Longer runs, very short bursts |
| Expert | 8 to 9 | about 4 | Longer bursts, no jumps inside fast runs |
| Expert+ | 9 and up | 5 or more | Long fast runs |

### Is one spot harder than the rest?

This is the most common problem. A level is as hard as its hardest spot: if you can play all of it except four seconds, those four seconds are wrong for that level.

1. Play the level three times.
2. Hold Start on the song and choose **Practice a section**. The lines over the time bar show how well you did at each moment.
3. Look for a dip in the same place in every play.
4. Loop that part, slower if you need to. Is it hard because it is fast, or because it is awkward? Does the music do anything special there?

A hard spot at the peak of the song can be right. A hard spot where nothing happens in the music is a mistake.

### Tell the agent what you felt

Say the level, the time and what happened. You don't need to know the fix:

- "Hard, 1:12: I miss the jump after the fast part every time."
- "Hard, 0:40 to 0:55: this is much harder than the rest."
- "The chorus is boring. It is the same four steps every time."
- "Medium: I end up on the wrong foot at 0:31."

Then play again. Two or three rounds are normal.

### Levels you can't play

Ask someone who can. If you find nobody, ask for feedback on that level in the notes for your pack. We do that with ours.

## 5. Before you publish

- [ ] The timing check says it is on time.
- [ ] You played every level at least twice, or the notes ask for feedback on the ones you couldn't play.
- [ ] No single spot is much harder than the rest of its level.
- [ ] You may share the music. For Suno, that means [a paid plan](MAKE-A-SONG.md#before-you-start-get-a-paid-plan).
- [ ] The credits say who made it, "Made with Suno" if it was, and that an AI agent wrote the steps.
- [ ] The song has a banner (ours are 1024 x 400) and a background (1920 x 1080).
- [ ] A song with singing is [marked as having lyrics](SONGS.md#keep-songs-with-words-out-of-the-menus).

To share it, zip the pack folder. Read the rules of a site before you post there: some don't accept AI music or AI steps.
