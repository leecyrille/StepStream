#!/bin/bash
# StepStream launcher for Batocera (EmulationStation > Ports).
# Lives in /userdata/roms/ports; the game is in .data/STEPcraft next to it.
# Settings, scores and presets:  /userdata/system/configs/stepcraft
# Songs:                         /userdata/roms/stepcraft  (plus /userdata/roms/stepmania if present)
# Log:                           /userdata/system/configs/stepcraft/logs/stepcraft.log
DIR="$(dirname "$(readlink -f "$0")")"
GAME="$DIR/.data/STEPcraft"

export STEPCRAFT_HOME="${STEPCRAFT_HOME:-/userdata/system/configs/stepcraft}"
SONGS="/userdata/roms/stepcraft"
mkdir -p "$STEPCRAFT_HOME" "$SONGS"

# Files copied over the network share can lose their execute bit.
chmod +x "$GAME/stepcraft" "$GAME/stepcraft-pack-optimizer" "$GAME/stepcraft-visualizer" 2>/dev/null

# A Raspberry Pi with 1 GB has no room for MilkDrop beside Batocera's menu, which takes a third of it. Batocera can
# suspend its menu. That only works when the menu isn't waiting for a game, so there a copy of this script plays
# in the background: it lets this one end, suspends the menu, and brings it back after the game.
ES=/etc/init.d/S31emulationstation
menu() { pidof emulationstation >/dev/null; }
# wait_until SECONDS COMMAND: whether it came true in time.
wait_until() { local n=$(($1 * 5)); shift; until "$@"; do [ $((n--)) -gt 0 ] || return 1; sleep .2; done; }
if [ -z "${STEPCRAFT_ALONE:-}" ] && menu && [ -p /tmp/es-resume.fifo ] && grep -qs 'suspend)' "$ES" \
    && [ "$(awk '/^MemTotal:/ { print int($2 / 1024) }' /proc/meminfo)" -lt 1536 ]; then
    STEPCRAFT_ALONE=1 STEPCRAFT_MODE="$(batocera-resolution currentMode 2>/dev/null)" \
        setsid bash "$DIR/StepStream.sh" </dev/null >/dev/null 2>&1 &
    exit 0
fi
if [ -n "${STEPCRAFT_ALONE:-}" ]; then
    launching() { pgrep -f emulatorlauncher >/dev/null; }
    wait_until 20 eval '! launching'
    back() { menu || timeout 10 "$ES" resume; }
    trap back EXIT
    "$ES" suspend
    wait_until 20 eval '! menu'
    # The display keeps the mode Batocera chose for the game.
    now="$(batocera-resolution currentMode 2>/dev/null)"
    [ -n "$STEPCRAFT_MODE" ] && [ "$STEPCRAFT_MODE" != "$now" ] && batocera-resolution setMode "$STEPCRAFT_MODE"
fi

# Started from SSH there is no display set; under Wayland (LabWC images)
# WAYLAND_DISPLAY is already there and SDL uses it.
if [ -z "$DISPLAY" ] && [ -z "$WAYLAND_DISPLAY" ]; then
    export DISPLAY=:0.0
fi

# Arguments from EmulationStation are not passed on (it may add its own);
# the other launchers set STEPCRAFT_UNLOCKED=1, STEPCRAFT_KIOSK=1 and
# STEPCRAFT_PADS=1, 2 or all.
ARGS=(--songs "$SONGS")
[ "${STEPCRAFT_UNLOCKED:-}" = 1 ] && ARGS+=(--unlocked)
[ "${STEPCRAFT_KIOSK:-}" = 1 ] && ARGS+=(--kiosk)
[ -n "${STEPCRAFT_PADS:-}" ] && ARGS+=("--pads=$STEPCRAFT_PADS")
[ -d /userdata/roms/stepmania ] && ARGS+=(--songs /userdata/roms/stepmania)

cd "$GAME" || exit 1
[ -n "${STEPCRAFT_ALONE:-}" ] || exec ./stepcraft "${ARGS[@]}"
./stepcraft "${ARGS[@]}"
[ -n "$now" ] && [ "$STEPCRAFT_MODE" != "$now" ] && batocera-resolution setMode "$now"
true
