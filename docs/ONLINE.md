# Online leaderboard

Lee, Dec 26: song rankings, sharing only a username and scores unless a player chooses to
share a detailed profile, usernames that are unique and clean, as little personal data as
possible, and results that follow a player to another PC. Settings follow too, with nothing
to export or import.

**State:** the server is at https://stepstreamgame.com (the game's new name is StepStream; Lee,
Dec 26), and players can sign in with Google (Dec 28). The game shows nothing online until it is
built with the server's address. Releases are, and so are the Windows builds of `ci.yml`.

| where | what |
|---|---|
| `crates/stepcraft-online` | the rankings' rules: the game's own judge, also compiled to WebAssembly for the server |
| `crates/stepcraft/src/online/` | the game's side: connecting, sending, syncing |
| `screens/leaderboards.rs`, `screens/online.rs`, `screens/gameplay/online.rs` | the leaderboards, the account, and what a finished song sends |

The website and the server aren't in this repository ("The server" below).

## Optional, and a backup
Lee, Dec 26: "make sure it is obvious that online profiles are optional, and full local
functionality is available without." Online adds three things: rankings, the same results and
settings on several PCs, and one way to back them up. The connect screen, Settings > Your data,
the website and the README say so. The words (Lee, Dec 26, who called the first version
confusing): say what the player gets or does, one idea per sentence, everyday words, one word per
thing (leaderboard, sync, sign in), what a switch changes and then when you'd want it.
**It is asked once, when somebody makes a new profile** (Lee, Dec 28), before any of its settings (Lee, Jan 2
2027: "the way you need to create settings for profile BEFORE offer to login to an account makes no sense"):
"Sign in" or "Play without an account", which opens the new profile's settings and is never asked again for that
profile. Profiles that were there before, Guest and kiosks aren't asked. To sign in later: the profile's editor, "Online", or the wheel's menu. All of this is only in a
build with a server.

What connecting on a new PC, or after losing this one, brings back:

| back | not online |
|---|---|
| best scores, per timing | songs |
| totals: plays, sessions, steps | the full history of every play (`plays/`), so also replays |
| the plays the skill rating learns from (the last 150 of each side) | how often each song was played (Most Played) |
| | song ratings (`ratings.jsonl`) |
| training progress and medals | graphics, resolution, sound, offsets, controllers, keys, song folders |
| speed, levels, mods and noteskin of the dance pad and the keyboard side, timing, theme, favorites, collections | names of the PC's profiles: connect each one again |

Results that were removed from the server aren't sent again, so after that they are only on the PCs.

**Without an account:** everything is in the config folder (`%APPDATA%\STEPcraft\config`,
`~/.config/stepcraft`, on Batocera `/userdata/system/configs/stepcraft`). Copying it with the game
closed is a full backup. Settings > Your data shows the folder and opens it. A copy used on a second PC,
or an old copy put back, goes on syncing correctly: each result's id is made from its content
(`results::id`), not from the PC.

## In the game
Wheel, hold Start, "Online leaderboards" (only with a server). They are public: nobody has to sign in to look
at them. Everything works on a dance pad.

### Online leaderboards screen
Laid out like the song wheel, the same as on the website (Lee, Dec 28: "maybe we can have the leaderboard similar in
the game and the site both?", and "I like this layout, but I think we should show 10 people at once, with ability to
scroll. It should always show your own score if you have one. It should also show your friends. We should add ability
to add friends."). Code: `screens/leaderboards.rs`, `online/lists.rs`.
- **Right: songs.** It opens on the wheel's song, followed by the list. Three lists: *Latest scores* (a row per level,
  the last played first), *My Scores* (a row for each level the player has a score on) and *Most played* (300 songs, a
  row each). A row says its level, the score or how many players, and the player's place. Never "the hardest
  level" by default: it might be a bad result (Lee). The next page loads before the end is reached. Known pages stay
  as they are while the screen is open, so the list doesn't move under the player.
- **Left: the chosen song**, its levels, and its ranking: 13 lines, so ten players and up to three that stay in view:
  the player ("You", pink), and the nearest friend above and below (blue). Without a score of their own, the
  best two friends. The first 50 players come from the server, and the neighbours of a player further down.
- **Pictures** are the banner or jacket in the player's own song folder, found by the steps hash. No picture is ever
  sent or fetched. The levels come from the simfile too, and from the server for a song that isn't here.
- **Buttons.** Left/Right song, Up/Down level, Start opens the scores, Back the song menu. In the scores: Up/Down
  player, Left/Right ten at a time, Back the songs. Start on a player: add or remove as a friend, see the result on the website
  (not on a kiosk), report the name (Start twice).
- **Scoring:** ITG, DDR and EX over the ranking, for a click, and "Scoring" in the hold-Start menu. Opens on ITG and stays as
  chosen until the game closes. The chosen song stays chosen.
- **Hold Start:** play this song (as a link from the website does, so it also says where to get a song that isn't
  here), which list, only My Collection or only levels where the next place is within reach (2%), everyone or only friends, dance pad or keyboard/controller, arrow speed (any, multipliers only, 1X only), song speed (100%
  and faster, or below), player, search by title or artist, add a friend by name, online account. A filter that isn't as usual shows
  in yellow over the ranking. On a PC keyboard, names and searches can be typed.
- **Friends** are one-sided and private: the other player isn't told, and a friend shows only what the leaderboards
  show everyone. A player can switch off being added, on the website.
- Right after signing in, when something still has to be answered, the account comes first.

### Versions of a level
Every version of a level's steps has its own ranking, so a song with new steps is in the lists twice: same song, same
level, other players. Where the server knows more than one, `/api/songs` and `/api/level` give each a `version`, and the
game and the website show it: "version 20270101" after the artist, and the day with the level in the rows and on the
level tiles, where a long player name can't push it out. Otherwise `version` is empty and nothing is shown.
- The day is the one those steps were added (UTC): for our own packs the day they were published, for all others the
  day of the first play sent in. Two of one day also get the time: "20270101_0527".
- The server stores the day per steps hash, and the import of our packs adds it for new steps.

### Online account screen
From the leaderboards' menu, and from the profile editor's "Online" (Back then goes to the launcher).
Up/Down pick a row, Left/Right change it, Start acts.
- Player: every profile on this PC, those playing now first, so a parent can set a child's.
  "Sign in": see below. Then the profile's switches (next section), what
  others see, "Sync settings", "Send My Collection", "Help song makers", "Tell me when I'm passed", going back to earlier settings, sign out. Names, data
  download and deleting the account are on the website.
- Song wheel: the player's place on each song's leaderboard (Lee, Dec 28: "we should show your online ranking by
  default"): on the row, for the level it shows (1 player), and "ONLINE 6th of 41" on the RECORD line. Yellow for
  the first three. Nothing without a score, off the leaderboards, on a kiosk or before the answer came. The game
  asks in the background for up to 200 songs around the selection, at most once a second, remembers the answers
  for 10 minutes and asks again after a play (`online/places.rs`). "My place on the song wheel" turns it off.
- Song wheel: "Zoe passed you on Useful Engine" when somebody took a place from the player in a top 3 (Lee, Dec 28).
  The card says which level, the place they had and how far ahead the other one is. It shows for 12 seconds on the
  wheel, never during a song. Several at once are one card. The hold-Start menu then begins with "Go to Useful
  Engine, Hard 9", which opens the song as a link from the website does. Each is shown once; the game asks every
  10 minutes, and the server only sends what is still true. "Tell me when I'm passed" turns it off, for the website
  too. No emails, not on a kiosk.
- Results: a tag with the place, and for 1 and 2 players what is missing to the next one.
- Guests, quick play and the traditional menu have no account. Nothing is sent before a
  profile is connected.

### Signing in
Lee, Dec 28: "This needs to be easier", and "It should be able to trigger the login from the game".
1. In the game, "Sign in" opens the website in this PC's browser, with the code in the address, so
   nobody types it. Only an address on the game's own server is opened. The screen also shows the code to scan
   or type on a phone, for a PC without a browser or keyboard. A kiosk shows only that.
2. On the website: continue with Google, unless this browser is signed in already. Somebody new
   chooses a name, and **"Join the leaderboards" or "Sync only"**, on one page. Somebody known picks who
   is playing, with one button when there is one player. The page shows the code and the PC's name to compare with
   the game: a code sent by a stranger would sign in the stranger's game.
3. The game notices within a few seconds, comes back to the front, and says what now goes online.

The website never fills in a name. It says that others see it and that it doesn't have to be a
real one, and a name can be changed freely until its player has made the choice in step 2.
Somebody who signs in on the website first is told there how to go on in the game.

**From "New profile"** there is no profile yet (`Online::connect_new`, `OnlineScreen::sign_in`). Once the website
said who it is:
- The account's player already has a profile here: that one is signed in, and no second one is made.
- Otherwise a profile is made with the player's name, or with a number after it when a profile or saved results here
  have that name. Its speed, levels, mods and results come in without a question, and it is picked on "Who's playing?".
- What everybody on the PC shares (timing, scoring, theme, favorites) comes along if nobody changed it here. If
  somebody did, the game asks about that part only.
- Somebody new has no saved settings: the profile's settings open, with the name filled in.
- Without an answer about the settings within 8 seconds the game goes on, and they come in later.

## Several people, one PC
Lee, Dec 26: a family shares a PC, and each profile says for itself what goes online ("if you
don't want the kids scores to go online, you can toggle them off").
- **An account holds up to 6 players** (`PLAYERS_MAX`, so names can't be hoarded). A player is a
  name with its scores, results and settings, and belongs to one account. Each profile on a PC
  is connected to one player. Nobody else sees which players share an account.
- **Nothing is sent before a choice.** The website asks while signing in, and the game does when it
  wasn't answered there: "Join the leaderboards" or "Sync only" (results and settings, seen by nobody else). Songs played before that
  are never ranked. Results from before do go to the player's other PCs, if any sync is chosen.
- **Online on this PC** (the profile's switch, on this PC only): off, and nothing of the profile leaves
  this PC. Plays that still wait to be ranked are dropped. When it is turned on again, results
  from in between go to the player's other PCs, never to the rankings.
- **Show on leaderboards** (the player's, the same on every PC and on the website): off, and the
  player is in no ranking for new songs; syncing goes on. What is shared of the skill profile goes.
- **Turning either off** offers to remove what is online: the ranked scores, or with Online
  also the synced results and settings. What is on the PC stays. Without a connection the wish is
  kept and passed on later. Removed results aren't sent again, or other PCs would count them twice.
- **Two profiles under one name** both rank. Only the one connected first syncs results and
  settings, or they would write over each other; the screen says which.
- **Two profiles joined into one** (docs/SPEC.md, pad and keyboard sides): the joined profile keeps the
  connection that was here first, and sends what came with the other. The other player's name and
  scores stay online until somebody removes them on the website.
- **Moving a player** to another account, with everything: the owner makes a code on the website
  (valid for a day, used once), the other account types it. The old account's games are signed
  out of that player. This is also how a child takes their name along later.
- A ban closes the whole account. A name isn't tied to a dance pad or a keyboard: one player
  ranks on both boards.

## Plays
The game sends the presses, never a score: every press and release in units of 10
microseconds of chart time, the steps hash (docs/SPEC.md "What identifies a chart"), pad or
keyboard, arrow speed, song speed, mods and timing. The server judges them itself. It asks
for a chart's text once, the first time anybody plays it, and checks it against the hash.
- **Rules** (`stepcraft_online::rules`): ITG timing windows and the game's life bar. Every play is scored by ITG, DDR
  and EX (docs/SPEC.md "Scoring"). A play on another timing is judged again by ITG's, so its scores can differ from the game's.
- **ITG first** (Lee, Jan 1 2027: "make it so the online leaderboards default show ITG, but make it so you can view any
  of them"): the leaderboards here and on the website show ITG whatever the game's Scoring is, with a switch to DDR or EX. Each
  has its own best plays, places and, for ITG and DDR, grades. Places on the wheel, on Results and in "passed you" are ITG's. The game
  sends `scoring` (`itg`, `ddr`, `ex`) with `/api/level` and `/api/songs`; scores come as the percent × 10,000, or DDR's points. Until then
  they went by StepMania's percent (`RULES` 1); all plays were scored again. EX isn't ranked for a play whose presses are gone.
- **Boards:** pad and keyboard apart; song speeds below 100% apart. Arrow speed is saved with
  each score, and is a filter, not a board. Each player's best counts.
- **Ranked:** songs played to the end, also when life ran out on the way (shown as failed).
  Mirror, Left and Right are turned back and count.
- **Pad or keyboard** is what the song was played on (`pressed.rs`). Lee, Dec 26: Xbox
  controllers and gamepads like that belong on the keyboard board.
- **The board is the side of the profile the play was filed under.** When Results asks and the player
  says it was a keyboard after all, the ranked play moves to the keyboard board
  (`Online::played_on_keyboard`). It never moves the other way. Nothing is synced while the
  question is open, so other PCs get the play on the right side.
- **Not ranked:** paused songs, songs left early, a level or speed changed on the way (also by "Drop level"
  when life runs out), mods that change the chart, Guest, practice, training, autoplay.
  For a player on the leaderboards Results says why ("NOT RANKED · PAUSED"), and the pause card says that paused
  songs don't go there (Lee, Dec 28, looked for a place on the song wheel after a paused song). On the PC a best without
  a pause goes first too (docs/SPEC.md "Scores").
- Without a connection a play waits in `<config>/online/queue/` and is sent later. The same
  presses never count twice. A song never waits for the network.

### Songs that aren't ranked
Lee, Dec 28: feedback for song makers "if people consistently fail at one point where they should be able to pass a
song", and yes to sending failed and unfinished songs for it. Song makers see on the website which steps of their
songs trip players.
- Paused songs, songs left early and songs with a changed or dropped level go to an address of their own
  (`/api/try`), with the presses up to where the song was paused, left or changed (`Gameplay::send_tries`). They never
  reach a ranking.
- The server judges the presses, adds up which steps were missed or hit far off, and throws the presses away. It
  keeps counts per player and level, only for songs whose maker it knows, and only at normal speed. Other songs are
  forgotten at once. Ranked songs are counted the same way.
- Makers never see who it was, and nothing of others before five players have played a level.
- **Nothing is sent before the player was told.** Who joins now reads it beside "Join". Who joined earlier gets a
  card on the song wheel once ("Songs you don't finish now help song makers"), and nothing goes out until it was in
  view for 6 seconds (`Tries::told`). "Help song makers" on the account screen turns it off; what still waits
  to be sent is dropped.
- Only players on the leaderboards. Nothing for a Guest, "Sync only", a kiosk's players or a profile that is offline,
  and nothing for practice, training, autoplay or mods that change the chart.
- These songs never hold up a ranked one: a server that doesn't take them (an older one, say) makes the game
  drop them.

## Packs and their downloads
A song on the leaderboards can say which pack it is from and link to that pack's own page. The
server keeps two lists for it: the packs (name, who made it, page) and their charts. A play
sends no pack or folder name; the chart's steps hash finds the pack, so a renamed folder
changes nothing.
- The link goes to the page of the people who made or host the pack, never straight to a file. A
  pack from a commercial game has its name there and no download.
- To add a pack: add it to the list of packs, then make its chart lines from its folder with
  `cargo run --release -p stepcraft-chart --example pack_catalog -- LIST.tsv OUT.jsonl`. Use the
  whole pack as it is downloaded, not somebody's selection from it. The lines hold no paths.

## Results on every PC
Once connected, a profile's plays, bests, sessions, skill and training go up after each song
as small additions, and come down to the player's other PCs at start, every 10 minutes and
after connecting (never during a song). Each addition has an id, so it counts once. Songs match by
pack and song folder. How often a song was played (Most Played) stays with each PC.

## Settings on every PC
Saved by themselves a few seconds after a change and when the game closes. The first time on
a PC with other settings saved, it asks once: use the saved ones, or keep this PC's. After that the newest change wins.
The last few versions are kept to go back to.
- **Follow:** arrow speed, level range, mods, noteskin and FAST / SLOW of each side, what happens on a fail, background
  brightness, timing, scoring, level numbers, how long buttons are held to exit, where the pace % is, theme,
  favorites and collections. What follows is `ConfigStore::followed`.
- **Stay:** which side is in use (one PC may have the pad, the other only a keyboard), everything about performance and
  the display (resolution, VSync, frame rate, visualizer and its quality, videos, the lower detail on a slow PC), sound
  device and volume, offsets, controllers, key bindings, release debounce, lights, song folders, updates, the launcher.
- **Only what works the same on every PC may follow** (Lee, Jan 2 2027). A new setting stays on the PC unless it is in
  `[gameplay]`, `[theme]` or a profile; the test `only_these_settings_follow` fails for a new one there until somebody has
  decided.
- A noteskin, judgment graphic or font that isn't installed on a PC is shown there as the game's own, and the choice is kept for
  the PCs that have it.
- With several connected profiles on a PC, the first one connected carries what the PC has
  once (theme, timing, favorites); each carries its own preset.

Synced data is private and has nothing to do with what others see.

## Accounts and privacy
- Google, Microsoft or a code by email; no passwords. Only a keyed hash of the provider's
  account id (or of the address) is kept. No email address, real name or IP address is stored.
- Usernames are unique without regard to case, spaces and lookalike characters. Vulgar,
  political and offensive ones are refused by a filter, and
  players can report what gets through. A name can change every 30 days, once it is in use.
- The leaderboards are also on the website, for anyone (Lee, Dec 28). Others see the name, the scores and
  how a ranked play went, step by step (`Judged::detail`). The skill profile only when the player shares it, and it is
  deleted when they stop.
- **"Send My Collection"** (Lee, Dec 28: a leaderboard filter for "Songs in My Collection") comes with joining the
  leaderboards, because nobody would look for a switch (Lee, the same day); the text beside "Join" says so. The
  website gets the first 16 digits of each steps hash on this PC, never a file or folder name, again whenever songs
  are added or removed. Only that player's own filter uses it. The switch turns it off, which deletes the list, and so
  does leaving the leaderboards. "Sync only" sends nothing. With two PCs, the last one that sent counts.
- Songs that aren't ranked are sent for the feedback to song makers, see "Songs that aren't ranked".
- The website has a download of everything, and deleting the account deletes all of it at once.
- `<config>/online/` holds the sign-in tokens and is left out of `.stepcraft` bundles.

## The server
The website and the server are in a private repository (Lee, Dec 26). Only the game's side and
the scoring rules (`crates/stepcraft-online`) are public. The server uses that crate compiled to
WebAssembly, built from a commit of this repository:
```
cargo build --release --target wasm32-unknown-unknown -p stepcraft-online --lib
```
After a change to `stepcraft-online`, `-chart` or `-gameplay` that can move a score, raise `RULES`
and tell the maintainer that the server needs a new build. Changes to what the game sends have to
keep working with the server that is live.

The game talks to the server in `STEPCRAFT_ONLINE_SERVER`, read when it is built and again when it
starts. With the server's own test server running on this PC, this connects two copies of the
game's online part and checks results, settings and a ranking:
```
STEPCRAFT_ONLINE_SERVER=http://127.0.0.1:8787 cargo test -p stepcraft --lib two_pcs -- --ignored
```
