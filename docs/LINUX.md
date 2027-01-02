# StepStream on Linux

New to Linux? Pick your system below. Each way takes a minute or two, and none needs
anything else installed first. StepStream comes with its own songs and keeps itself up to date.

| Your system | Easiest way |
|---|---|
| Ubuntu, Linux Mint, Debian, Pop!_OS, Zorin OS | [the .deb](#ubuntu-linux-mint-debian-and-others-like-them) |
| Raspberry Pi OS, on a Raspberry Pi 4 or 5 | [the .deb or the command](#raspberry-pi-os) |
| Batocera, on a PC or a Raspberry Pi | [one command](BATOCERA.md) |
| Steam Deck, Bazzite, Fedora | [the .flatpak](#steam-deck-bazzite-and-fedora) |
| Any other Linux, or not sure | [one command](#one-command-for-all-of-them) |

It needs a 64-bit system from 2022 or newer: Ubuntu 22.04, Linux Mint 21, Debian 12, Raspberry Pi OS
from late 2023 (64-bit), or later ones. RetroPie's own image is 32-bit, so StepStream can't run on it:
use Raspberry Pi OS (64-bit) or Batocera instead.

## Ubuntu, Linux Mint, Debian and others like them

1. Download **[StepStream-linux-x64.deb](https://github.com/leecyrille/StepStream/releases/latest/download/StepStream-linux-x64.deb)**.
2. Open your Downloads folder and double-click the file.
3. Click **Install** and type the password you log in with. Ubuntu calls it "Potentially unsafe" and asks
   you to click Install a second time. It does that with everything that doesn't come from its own store.
4. **StepStream** is now in the applications menu.

If double-clicking doesn't offer to install it, use [the command](#one-command-for-all-of-them).

## Raspberry Pi OS

For a Raspberry Pi 4 or 5 with the 64-bit Raspberry Pi OS. Open the **Terminal** (the black icon at the
top), paste [the command](#one-command-for-all-of-them) and press Enter. Or download
[StepStream-linux-arm64.deb](https://github.com/leecyrille/StepStream/releases/latest/download/StepStream-linux-arm64.deb)
and open it.

## Steam Deck, Bazzite and Fedora

1. On a Steam Deck, switch to the desktop: Steam button > Power > Switch to Desktop.
2. Download **[StepStream-linux-x64.flatpak](https://github.com/leecyrille/StepStream/releases/latest/download/StepStream-linux-x64.flatpak)**
   and open it. The software store (Discover on a Steam Deck) offers to install it.
3. To see it in Gaming Mode: find StepStream in the applications menu, right-click it and pick **Add to Steam**.

It keeps its settings, scores and songs in `~/.var/app/com.stepstreamgame.StepStream/config/stepcraft`.

## One command for all of them

Open a terminal, paste this and press Enter:

```
wget -qO- https://stepstreamgame.com/install.sh | bash
```

If it says `wget` is not found, use this one:

```
curl -fsSL https://stepstreamgame.com/install.sh | bash
```

It works out by itself what it runs on, PC or Raspberry Pi, Batocera or not, and installs the version for
it. If it asks for a password, it's the one you log in with, and nothing shows while you type. Run it again
any time: it only replaces the game, never your songs, scores or settings.

You can [read what it does](../packaging/install.sh) first. `| bash -s -- --zip` installs without a
password, only for you, in `~/.local/share/StepStream`.

## Arcade cabinets

To have the cabinet start StepStream by itself, with everyone as Guest and no button that closes the game:

1. Install StepStream and open it once. Set up the pads or buttons in Settings > Controls.
2. Run the command with `--kiosk` and the number of pads, `1`, `2` or `all`:
   ```
   wget -qO- https://stepstreamgame.com/install.sh | bash -s -- --kiosk 1
   ```
3. Turn on automatic login in the system's settings, under Users, so that nobody has to type a password
   when the cabinet is switched on.

Alt + F4 on a keyboard closes the game. `--kiosk off` stops it from starting by itself.
On Batocera, [do this instead](BATOCERA.md#kiosk-for-a-public-cabinet).

What the kiosks do: [Kiosk for a cabinet](../README.md#kiosk-for-a-cabinet). In the menu, right-click
StepStream to start one by hand, or the everyday version without settings.

## Good to know

- **Songs:** put song packs in `~/.config/stepcraft/Songs`, or add any folder in Settings > Songs.
  [Where to find songs](SONGS.md).
- **Pads and arcade encoders** work without extra setup when Linux sees them as a game controller or a
  keyboard, which nearly all do.
- **Trackball or spinner:** every mouse works as a pointer. To turn the song wheel with a trackball or spinner,
  mark it in Settings > Controllers & mice. The .deb gives the game the permission it needs for that. If you
  installed in another way, or the game updated itself from a version before January 2027, press **Allow** there and type
  your password. The Flatpak can't ask for it: run this once in a terminal instead.
  ```
  wget -qO- https://raw.githubusercontent.com/leecyrille/StepStream/main/packaging/linux/70-stepstream-mice.rules | sudo tee /etc/udev/rules.d/70-stepstream-mice.rules && sudo udevadm control --reload && sudo udevadm trigger --action=change --subsystem-match=input
  ```
  After that, other programs you run can also read how your mice move. Keyboards stay closed to them.
- **Updates:** StepStream downloads new versions by itself and starts them the next time you open it, also
  when it came as a .deb or .flatpak. Your settings, controls and scores stay as they are. It asks about
  this the first time it starts, and Settings > Updates changes it later. For a cabinet that should stay as
  it is, add `--no-updates` to the command. New songs come only with a new download.
- **Song videos** need FFmpeg: `sudo apt install ffmpeg`.
- **Removing it:** remove StepStream in the software store, or run `sudo apt remove stepstream`. Your scores and
  settings stay in `~/.config/stepcraft` until you delete that folder.
- **Something not right?** [Tell us](https://github.com/leecyrille/StepStream/issues/new/choose), with the
  file `~/.config/stepcraft/logs/stepcraft.log` if there is one. [What we have tested](../README.md#what-has-been-tested-on-linux).
