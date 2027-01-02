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

echo "::group::This Mac"
sw_vers; uname -m; sysctl -n machdep.cpu.brand_string hw.memsize
system_profiler SPDisplaysDataType SPAudioDataType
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
spctl --assess --type execute -vv "$app"
echo "::endgroup::"

game=$app/Contents/MacOS/stepcraft
"$game" --version || fail "the program doesn't run"

# A start with its own settings folder. $1: name, the rest: options.
play() {
  local name=$1; shift
  echo "::group::$name"
  STEPCRAFT_HOME="$RUNNER_TEMP/home-$name" perl -e 'alarm 150; exec @ARGV' \
    "$game" "$@" > "$out/$name.out.txt" 2>&1
  echo "ended with $?"
  cp "$RUNNER_TEMP/home-$name/logs/stepcraft.log" "$out/$name.log"
  cat "$out/$name.log"
  echo "::endgroup::"
}

play menu --unlocked --windowed --screenshot-after 6 --screenshot-path "$out/menu.png" --quit-after 8
[[ -s "$out/menu.png" ]] || fail "no picture of the menu"

"$game" gen-test-song "$RUNNER_TEMP/test-songs"
play song --windowed --autoplay --screenshot-after 25 --screenshot-path "$out/song.png" \
  --frame-log "$out/song-frames.txt" --quit-after 35
[[ -s "$out/song.png" ]] || fail "no picture of a song"

play full --autoplay --screenshot-after 25 --screenshot-path "$out/full.png" --quit-after 30 &
sleep 20
screencapture -x "$out/full-screen.png"
wait

echo "::group::MilkDrop"
pm="$RUNNER_TEMP/pm"
mkdir -p "$pm/Visualizer"
cp packaging/projectm/test/smoke.milk "$pm/Visualizer/"
perl -e 'alarm 120; exec @ARGV' "$game" visualizer-bench --config-dir "$pm" --warmup 2 --frames 30 \
  --out "$out/milkdrop.csv" 2>&1 | tee "$out/milkdrop.txt"
grep -q "visualizer bench: projectM 4" "$out/milkdrop.txt" && grep smoke.milk "$out/milkdrop.csv" ||
  fail "MilkDrop doesn't draw"
echo "::endgroup::"

echo "::group::A song with MilkDrop behind it"
STEPCRAFT_HOME="$RUNNER_TEMP/home-milkdrop" "$game" get-presets | tail -3
echo "::endgroup::"
play milkdrop --windowed --autoplay --screenshot-after 30 --screenshot-path "$out/milkdrop-song.png" --quit-after 33

echo "::group::A made-up dance pad"
probe=parts/macos-programs-$(uname -m)/stepcraft-input-probe
chmod +x "$probe"
if clang -framework IOKit -framework CoreFoundation "$here/fake-pad.c" -o "$RUNNER_TEMP/fake-pad"; then
  sudo "$RUNNER_TEMP/fake-pad" 14 &
  sleep 3
  perl -e 'alarm 8; exec @ARGV' "$probe" --no-window --raw > "$out/pad.txt" 2>&1
  cat "$out/pad.txt"
  wait
fi
echo "::endgroup::"

echo "::group::A downloaded copy, double-clicked"
xattr -w com.apple.quarantine "0081;$(printf %x "$(date +%s)");Safari;" "$app"
open "$app"
sleep 12
screencapture -x "$out/downloaded.png"
pgrep -fl stepcraft || echo "the game isn't running"
pkill stepcraft
echo "::endgroup::"
ls -l "$out"
exit $failed
