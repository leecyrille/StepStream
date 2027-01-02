#!/usr/bin/env bash
# Installs the disk image and starts the game on a build machine, with pictures and logs.
#   packaging/macos/test/start.sh <dmg> <out dir>
# Fails when the game doesn't start, play a song or draw MilkDrop. What only informs (sound, the
# made-up pad, what macOS says about a downloaded copy) never fails it.
set -uo pipefail
dmg=$1
out=$2
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
failed=0
fail() { echo "::error::$1"; failed=1; }

# Nothing may hang: a dialog would wait for somebody forever. $1: seconds, the rest: a program.
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }
step() { echo "$(date -u +%T) $*"; }

echo "::group::This Mac"
sw_vers; uname -m; sysctl -n machdep.cpu.brand_string hw.memsize
limit 60 system_profiler SPDisplaysDataType SPAudioDataType
echo "::endgroup::"

echo "::group::Install"
mnt=$(mktemp -d)
hdiutil attach -nobrowse -readonly -mountpoint "$mnt" "$dmg" || exit 1
ls -la "$mnt"
ditto "$mnt/StepStream.app" /Applications/StepStream.app
hdiutil detach "$mnt" -quiet
app=/Applications/StepStream.app
du -sh "$app"
codesign -dv --verbose=2 "$app"
codesign --verify --deep --strict "$app" || fail "the signature is broken"
echo "What Gatekeeper thinks of it:"
limit 30 spctl --assess --type execute -vv "$app"
echo "::endgroup::"

game=$app/Contents/MacOS/stepcraft
limit 30 "$game" --version || fail "the program doesn't run"

# A start with its own settings folder. $1: name, the rest: options.
play() {
  local name=$1; shift
  echo "::group::$name"
  step "$*"
  RUST_LOG=info,symphonia=warn,stepcraft=debug STEPCRAFT_HOME="$RUNNER_TEMP/home-$name" limit 90 \
    "$game" "$@" > "$out/$name.out.txt" 2>&1
  step "ended with $?"
  cp "$RUNNER_TEMP/home-$name/logs/stepcraft.log" "$out/$name.log"
  cat "$out/$name.log"
  echo "::endgroup::"
}

play menu --unlocked --windowed --screenshot-after 6 --screenshot-path "$out/menu.png" --quit-after 8
[[ -s "$out/menu.png" ]] || fail "no picture of the menu"

limit 30 "$game" gen-test-song "$RUNNER_TEMP/test-songs"
guest=(--autoplay --show-all --from-sample --profile Guest)
play song --windowed "${guest[@]}" --screenshot-after 25 --screenshot-path "$out/song.png" \
  --frame-log "$out/song-frames.txt" --quit-after 35
[[ -s "$out/song.png" ]] || fail "no picture of a song"
grep -q "song opened" "$out/song.log" || fail "no song played"

play full "${guest[@]}" --screenshot-after 25 --screenshot-path "$out/full.png" --quit-after 30 &
sleep 20
limit 15 screencapture -x "$out/full-screen.png"
wait

echo "::group::MilkDrop"
pm="$RUNNER_TEMP/pm"
mkdir -p "$pm/Visualizer"
cp packaging/projectm/test/smoke.milk "$pm/Visualizer/"
limit 90 "$game" visualizer-bench --config-dir "$pm" --warmup 2 --frames 30 \
  --out "$out/milkdrop.csv" 2>&1 | tee "$out/milkdrop.txt"
grep -q "visualizer bench: projectM 4" "$out/milkdrop.txt" && grep smoke.milk "$out/milkdrop.csv" ||
  fail "MilkDrop doesn't draw"
echo "::endgroup::"

echo "::group::A song with MilkDrop behind it"
STEPCRAFT_HOME="$RUNNER_TEMP/home-milkdrop" limit 120 "$game" get-presets | tail -3
echo "::endgroup::"
play milkdrop --windowed "${guest[@]}" --screenshot-after 30 --screenshot-path "$out/milkdrop-song.png" --quit-after 33

echo "::group::A made-up dance pad"
tools=parts/macos-programs-$(uname -m)
chmod +x "$tools"/*
if clang -framework IOKit -framework CoreFoundation "$here/fake-pad.c" -o "$RUNNER_TEMP/fake-pad"; then
  # Newer systems want this entitlement, and believe it only with their protection off.
  csrutil status
  codesign --force --sign - --entitlements "$here/fake-pad.entitlements" "$RUNNER_TEMP/fake-pad"
  sudo perl -e 'alarm 30; exec @ARGV' "$RUNNER_TEMP/fake-pad" 8 > "$out/pad-probe.txt" 2>&1 &
  sleep 2
  limit 4 "$tools/stepcraft-input-probe" --raw > "$out/probe.txt" 2>&1
  wait
  head -5 "$out/pad-probe.txt"; head -30 "$out/probe.txt"
  grep -q connected "$out/pad-probe.txt" && for how in frame own-thread; do
    sudo perl -e 'alarm 30; exec @ARGV' "$RUNNER_TEMP/fake-pad" 24 > "$out/pad-$how.txt" 2>&1 &
    sleep 2
    limit 30 "$tools/press_times" 20 ${how#frame} > "$out/presses-$how.txt" 2>&1
    wait
    python3 "$here/lateness.py" "$how" "$out/pad-$how.txt" "$out/presses-$how.txt"
  done
fi
echo "::endgroup::"

echo "::group::A downloaded copy, double-clicked"
xattr -w com.apple.quarantine "0081;$(printf %x "$(date +%s)");Safari;" "$app"
limit 15 open "$app"
sleep 12
limit 15 screencapture -x "$out/downloaded.png"
pgrep -fl stepcraft || echo "the game isn't running"
pkill stepcraft
# As if the player had allowed it.
xattr -dr com.apple.quarantine "$app"
limit 15 open "$app"
sleep 12
# A real key press: Return is Start.
limit 15 osascript -e 'tell application "System Events" to key code 36' || echo "no key presses here"
sleep 4
limit 15 screencapture -x "$out/allowed.png"
pgrep -fl stepcraft || fail "a double-click doesn't start it"
pkill stepcraft
echo "::endgroup::"
ls -l "$out"
exit $failed
