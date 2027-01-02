#!/usr/bin/env bash
# Builds StepStream.app and a disk image with it (docs/SPEC.md "macOS"). Runs on a Mac.
#
#   packaging/macos/app.sh <bin dir> <projectM dir> [songs dir]   -> dist/StepStream-macos.dmg
#
# bin dir: stepcraft, stepcraft-launcher, stepcraft-pack-optimizer and stepcraft-visualizer.
# projectM dir: what packaging/projectm/build.sh macos made. songs dir: see scripts/songs.sh.
#
# Signed with the identity in $SIGN_IDENTITY (a "Developer ID Application" certificate). Without
# one it gets an ad hoc signature, which Apple silicon needs to run anything at all; macOS then
# stops the first start of a downloaded copy until the player allows it in System Settings.
set -euo pipefail

bin=$(cd "${1:?bin dir}" && pwd)
pm=$(cd "${2:?projectM dir}" && pwd)
songs=${3:+$(cd "$3" && pwd)}
cd "$(dirname "$0")/../.."
label=$(scripts/version.sh label)

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
app="$stage/StepStream/StepStream.app"
c="$app/Contents"
mkdir -p "$c/MacOS" "$c/Frameworks" "$c/Resources/images/icons" "$c/Resources/assets"

# Programs only in MacOS: a signature takes everything in there for code.
cp "$bin"/{stepcraft,stepcraft-pack-optimizer,stepcraft-visualizer} "$c/MacOS/"
# What a double-click starts: the launcher reads "Unlocked" from its own name, as the
# menu entry of the .deb does.
cp "$bin/stepcraft-launcher" "$c/MacOS/StepStream Unlocked"
cp "$pm/libprojectM-4.dylib" "$c/Frameworks/"

r="$c/Resources"
cp LICENSE NOTICE THIRD-PARTY-LICENSES.txt "$pm"/*.txt "$r/"
cp -R brand/fonts "$r/fonts"
rm -f "$r/fonts/BAUHS93.TTF" "$r/fonts/FREESCPT.TTF"
cp brand/out/StepStream-logo.png "$r/images/"
cp brand/out/icons/* "$r/images/icons/"
cp -R assets/coach assets/noteskins assets/sounds assets/visualizer "$r/assets/"
if [[ -n "$songs" ]]; then
  cp -R "$songs" "$r/Songs"
fi

icons="$stage/StepStream.iconset"
mkdir "$icons"
for s in 16 32 128 256 512; do
  sips -z $s $s brand/out/icons/StepStream-icon-1024.png --out "$icons/icon_${s}x$s.png" >/dev/null
  d=$((s * 2))
  sips -z $d $d brand/out/icons/StepStream-icon-1024.png --out "$icons/icon_${s}x$s@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$r/StepStream.icns"

# 20270102_1109 -> 20270102.1109: Apple wants numbers and dots.
number=${label/_/.}
cat > "$c/Info.plist" <<XML
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>StepStream</string>
  <key>CFBundleDisplayName</key><string>StepStream</string>
  <key>CFBundleIdentifier</key><string>com.stepstreamgame.StepStream</string>
  <key>CFBundleExecutable</key><string>StepStream Unlocked</string>
  <key>CFBundleIconFile</key><string>StepStream</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>$number</string>
  <key>CFBundleVersion</key><string>$number</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music-games</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSLocalNetworkUsageDescription</key>
  <string>StepStream looks for lights and shared song folders on your network.</string>
</dict>
</plist>
XML
plutil -lint "$c/Info.plist"

xattr -cr "$app"
sign=(codesign --force --sign "${SIGN_IDENTITY:--}")
if [[ -n "${SIGN_IDENTITY:-}" ]]; then
  sign+=(--options runtime --timestamp)
fi
"${sign[@]}" "$c/Frameworks/libprojectM-4.dylib"
for f in "$c/MacOS"/*; do
  "${sign[@]}" "$f"
done
"${sign[@]}" "$app"
codesign --verify --deep --strict --verbose=2 "$app"

ln -s /Applications "$stage/StepStream/Applications"
cp "packaging/macos/How to open StepStream.txt" "$stage/StepStream/"
mkdir -p dist
out=dist/StepStream-macos.dmg
# hdiutil says "Resource busy" now and then on build machines.
for try in 1 2 3 4; do
  hdiutil create -quiet -ov -volname StepStream -srcfolder "$stage/StepStream" \
    -format UDZO "$out" && break
  [[ $try -lt 4 ]] || exit 1
  sleep 5
done
ls -l "$out"
