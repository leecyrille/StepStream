# A card for the Raspberry Pi 4 that is StepStream

Flash one file onto an SD card, put it into a Raspberry Pi 4, switch on, play. No desktop, no Batocera, no
commands. Lee, Jan 2, 2027: "a dedicated image you flash right onto the pi4... Boom, full ready to go cab?"

**State: a test image. It is not released, and it has not run on a real Raspberry Pi yet.**

## Using it
**On Windows, with one program:** start `StepStream Card Maker.exe`, pick the SD card, type in your Wi-Fi (or press "Use this
computer's Wi-Fi"), press **Make the card**. Everything on the card is erased. Then put it in the Pi and switch on. The first start
takes a little longer, because it gets the card ready. The whole system is in that program, so it needs no internet.
Windows warns about an unknown publisher, because the program isn't signed.

**On any computer:**
1. In [Raspberry Pi Imager](https://www.raspberrypi.com/software/): choose the Raspberry Pi 4, then **Use custom** and
   `StepStream-pi4.img.xz`, then the card. Everything on the card is erased. Imager's own settings (Wi-Fi, users)
   don't count here.
2. The card now shows up as a drive called **STEPSTREAM**. Open `stepstream.txt` on it, put in your Wi-Fi and pick
   what you want. With a network cable, or without a network, you can leave it as it is.
3. Put the card in the Pi and switch on.

The card's settings can be changed at any time in `stepstream.txt`, on any computer:

| In `stepstream.txt` | |
|---|---|
| `wifi_name`, `wifi_password`, `wifi_country` | your Wi-Fi |
| `start` | `kiosk` (an arcade cabinet, everyone is a Guest) or `home` (profiles and Settings) |
| `pads` | `1`, `2` or `all` |
| `sound` | `auto`, `hdmi`, `headphones`, `usb` |
| `display` | `auto`, or a size such as `1920x1080` or `1280x720@120` |
| `bluetooth` | `on`, or `off` for no Bluetooth |
| `xbox_dongle` | `yes` if you have Microsoft's wireless adapter for Xbox One and Series |
| `share_password` | shares the song folder as `\\stepstream\songs`, user name `stepstream` |
| `ssh_password` | for testing |

- **Settings of the game in a kiosk:** Alt+F4 on a keyboard opens the game with its Settings. Quit that, and the kiosk is back.
- **Songs:** plug in a USB stick with song packs; it may stay in or come and go. Or set `share_password` and copy them
  over the network. Or add a shared folder of another computer or a NAS in Settings > Songs (see "Network folders" in the spec).
- **Switching off:** press the power button (below), or just cut the power, ten seconds or more after the last score or copied song: new files reach the card within a few seconds.
- **Updates:** the game keeps itself up to date when the Pi is online.
- **MilkDrop animations** aren't on the card, because their licences are unclear. The game downloads them once, when it is online.

### A power button
The usual way, which needs nothing but a push button and two wires: connect it to **pins 5 and 6**. A press switches the Pi off
properly, the next press switches it on.

```
 end with the SD card
   pin 1  3.3 V  [ ] [ ]  5 V    pin 2
   pin 3         [ ] [ ]  5 V    pin 4
   pin 5  GPIO 3 [o] [o]  ground pin 6     <- the button goes here
   pin 7         [ ] [ ]         pin 8
   pin 9  ground [ ] [ ]         pin 10
 end with the USB sockets
```

- It has to be a button that springs back, such as an arcade button, not a switch that stays in.
- Count the pins twice: the two above pin 6 carry 5 V and can destroy the Pi. Nothing that carries a voltage may go to pin 5, so
  the lamp of a lit button needs wires of its own.
- A fan is often on pin 6 already. Pin 9 is ground too.
- While it is off the Pi still gets power and waits for the button, so lights on USB devices may stay on.
- If it switches off but not on again, the Pi 4 has an early start program (from 2019): update it once with Raspberry Pi Imager (Misc
  utility images > Bootloader).
- Is there a board on the pins that uses pin 5, such as one for joysticks? Put a `#` before `dtoverlay=gpio-shutdown` in `config.txt` on the card.

### Controllers
| By cable | |
|---|---|
| XInput | Xbox 360, One and Series controllers, arcade encoders in XInput mode |
| DirectInput and plain USB | dance pads such as the L-TEK, encoders, gamepads and their own little receivers, keyboards, mice, trackballs |
| PlayStation, Nintendo | PS3, PS4, PS5 and Switch Pro |

| Wireless | |
|---|---|
| Bluetooth | Xbox One (the newer ones with Bluetooth) and Series, PS4, PS5, Switch Pro, 8BitDo and others that say they are game controllers |
| Microsoft's wireless adapter for Xbox One and Series | say so in the card maker or `stepstream.txt` (below), plug it in with the Pi online, press the button on the adapter, then the small button on the controller |
| The wireless receiver of the Xbox 360 | plug it in |

- **Pairing a Bluetooth controller:** put it into pairing mode in the first three minutes after the Pi is switched on. It pairs by itself,
  also in a kiosk, and the Pi remembers it. Or any time: Settings > Controllers & mice > Bluetooth controller > Add, where it can be removed too
  (in versions of the game after January 2, 2027). Xbox: hold the small button beside the cable socket until the logo blinks fast. PlayStation: hold Share
  (or Create) and the PS button. Switch: hold the small button on top.
- Where strangers could pair theirs: `bluetooth=off` in `stepstream.txt`.
- **Microsoft's adapter** needs a file from Microsoft that we may not pass on. With `xbox_dongle=yes` in `stepstream.txt`, or its box ticked under
  "More options" in the card maker, the Pi fetches it from Microsoft's Windows Update the first time the adapter is in and the Pi is online, and
  keeps it. It is off until you say so because Microsoft's [terms of use](https://www.microsoft.com/legal/terms-of-use) count for that file.
- A cable is still the best for timing. A PS3 controller works by cable only.

The drivers are in the image; no controller has been tried on a real Pi with it yet.

## How it is made
`packaging/pi-image/build.sh`, run by `.github/workflows/pi-image.yml`. Packages of Raspberry Pi OS and Debian 13,
unchanged except that graphics drivers for other computers are left out, and our released .deb.

Why not something else:
- **Buildroot**: about a quarter of the size and a faster start. But every security fix, Wi-Fi driver and graphics
  driver would be ours to follow and build. Worth another look if size or memory turns out to matter that much.
- **DietPi**: the same Debian underneath with its own tools on top, which a card with one program doesn't need.
- **Batocera with our game in it**: its menu and helpers take the memory we want to save.
- **rpi-image-gen**, Raspberry Pi's own builder: its layout with two systems keeps several partitions, which show up as extra
  drives on a PC, and needs a recent start program on the Pi. Ours needs one file per system.

### The card
| Partition | |
|---|---|
| 1, FAT, `STEPSTREAM` | start files, `config.txt`, `stepstream.txt`, `systems/<version>/` |
| 2, ext4, `STEPDATA` | `/data`: settings, scores and songs in `/data/stepstream`. Made on the first start, over the rest of the card |

- `systems/<version>/` has the kernel, its helpers and `system.img`, one squashfs file with the whole system. The initramfs
  (`initramfs/scripts/stepstream`) puts an empty layer in memory over it. So **nothing writes to the system**, and a power cut can't
  break it. The log lives in memory too.
- `/data` is a journaled ext4, checked at every start. If it can't be used at all, the game starts anyway and keeps scores in
  memory. A partition is only formatted while it is still blank, never because it looks damaged.
- **System updates (planned, not built):** a new `systems/<version>/` folder beside the old one and a `tryboot.txt` that
  names it. The Pi tries that once; if the game comes up it becomes `config.txt`, otherwise the next start is the old
  system again. There is room for two systems.

### The running system
- `stepstream-setup` turns `stepstream.txt` into settings, then `stepstream.service` starts `cage`, a window
  manager for one window, with `play`, which starts the game again whenever it ends.
- As root, as on Batocera: the computer does nothing else, and the game mounts network folders and reads mice and pads itself.
- The screen is switched to the size set in the game (1280x720 at first) at the rate nearest 60 Hz, so the chip doesn't
  stretch the picture and a 4K TV doesn't end up at 30 Hz.
- **Power button:** `dtoverlay=gpio-shutdown` in `config.txt` makes it a power key, and systemd's `logind` switches off on that key. GPIO 3 is the
  only pin that also wakes a Pi 4 that is off; the Pi's own start program does that (`WAKE_ON_GPIO`, on by default).
- **Controllers:** Raspberry Pi's kernel has nearly every driver. `build.sh` builds two more from Debian's source packages: `xpadneo`
  (Xbox over Bluetooth) and `xone`, of which only the part for Microsoft's adapter is used: with all of it, `xpad` would have to go, and with it
  the Xbox 360 controllers and arcade encoders. `usr/lib/stepstream/bluetooth` does the pairing with `bluetoothctl`, for the system and for the
  game's Settings (`crates/stepcraft/src/bluetooth.rs`), and takes only what calls itself a game controller, never a keyboard.
- Sound goes straight to ALSA's `default`, which `setup` points at the right socket.
- **Memory:** 128 MB set aside for the display instead of half of a 1 GB Pi, 16 MB for the firmware instead of 76, packed
  swap in memory (zram), no desktop, no sound server. MilkDrop fits into 1 GB that way:
  a Pi 4 limited to 1 GB, with Batocera but without its menu and with the same 128 MB, played all songs at 1080p with 290 MB
  left at the lowest (January 2, 2027). The game checks the free memory as it
  starts (`memory::fits_milkdrop`, since release 20270102_1109).

### The card maker
Lee, Jan 2, 2027: "Can we make the entire flashing tool in browser? Like Rufus", then "A packaged installer one step tool for
flashing". A web page can't do it: no browser lets a page write to a raw disk, and WebUSB leaves out card readers on purpose. So
it is a Windows program, `crates/stepcraft-card`, with the image packed behind it (`packaging/pi-image/pack-card-maker.py`).

- **Which disks it offers:** SD cards and removable USB disks of 3.5 GB to 2 TB. Never the disk Windows runs from, never a fixed disk.
  It asks once more with the size, letter and name before it erases.
- **Writing:** it checks the packed image against its checksum first, takes the card's drives away from Windows, writes, reads
  everything back and compares it. The first 4 MB go on last, so a card that was pulled out half way never looks finished.
- **Settings:** `stepstream.txt` is filled up with empty lines to 4096 bytes in the image, so the program can write the settings
  into it without knowing FAT. The Wi-Fi password goes onto the card and nowhere else.
- It needs an administrator, as every program that writes to raw disks does. Windows asks for that at the start.

### Licences
`licences/` on the card lists every package with its version and source. Before this is published, the sources of the
GPL packages have to be on offer for as long as the image is: links to Debian's and Raspberry Pi's archives are there, a copy of our own isn't yet.

## Trying it without a Pi
`packaging/pi-image/test/boot.sh` starts the finished image in QEMU, twice:
- `pi`: the Pi's own kernel on QEMU's Raspberry Pi 4, which has no graphics, USB or network. Shows that the card starts, makes its second
  partition and gets as far as the game's service.
- `game`: the same card with Debian's kernel on a made-up computer with 1 GB, up to the game's picture, with a USB stick. Then
  the power is cut, it starts again, and its power button switches it off.

`packaging/pi-image/test/card-maker.ps1` lets the card maker write to a virtual disk in Windows, on GitHub. What it wrote is the card
that `game` starts. On Linux the card maker writes to the file named in `STEPSTREAM_CARD_FILE`, for looking at its window.

**Only a real Pi can show:** the firmware's part of the start, the picture over HDMI, sound, Wi-Fi, pads, the power button's wires, speed, memory and how long a start takes.
