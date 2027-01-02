#!/usr/bin/env bash
# Builds StepStream as an Android app for TV sticks: dist/StepStream-android.apk
# (docs/SPEC.md "Android"). No Gradle: the SDK's own tools, one after the other.
#
#   ANDROID_HOME=... packaging/android/build.sh [abi...]
#
#   abi   armeabi-v7a (default; Fire OS runs 32-bit programs only), arm64-v8a, x86_64
#
# Needs, in $ANDROID_HOME: one version each of ndk, build-tools and platforms/android-30 or
# newer. Plus a JDK, cmake, ninja and rustup's target for each abi. With SONGS_DIR set (see
# scripts/songs.sh) the songs that come with the game go in too. Signed with the key in
# $ANDROID_KEYSTORE (password in $ANDROID_KEYSTORE_PASS), or else with a test key that is
# made on the spot: Android only takes an update with the key of the version it has.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$PWD
abis=("${@:-armeabi-v7a}")
api=28

newest() { ls -d "$1"/* | sort -V | tail -n 1; }
tools=$(newest "$ANDROID_HOME/build-tools")
platform=$(newest "$ANDROID_HOME/platforms")/android.jar
export ANDROID_NDK_HOME=${ANDROID_NDK_HOME:-$(newest "$ANDROID_HOME/ndk")}
export ANDROID_NDK_ROOT=$ANDROID_NDK_HOME ANDROID_NDK=$ANDROID_NDK_HOME
llvm=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin

work=$root/target/android
rm -rf "$work"
mkdir -p "$work"/{apk/assets/game,classes,res/drawable,lib} dist

# ---- the program ---------------------------------------------------------------
for abi in "${abis[@]}"; do
    case $abi in
    armeabi-v7a) target=armv7-linux-androideabi clang=armv7a-linux-androideabi ;;
    arm64-v8a) target=aarch64-linux-android clang=$target ;;
    x86_64) target=x86_64-linux-android clang=$target ;;
    *) echo "unknown abi $abi" >&2 && exit 1 ;;
    esac
    low=${target//-/_}
    export "CARGO_TARGET_${low^^}_LINKER=$llvm/$clang$api-clang"
    export "CC_$low=$llvm/$clang$api-clang" "CXX_$low=$llvm/$clang$api-clang++"
    export "AR_$low=$llvm/llvm-ar" "RANLIB_$low=$llvm/llvm-ranlib"
    export "CMAKE_TOOLCHAIN_FILE_$low=$ANDROID_NDK_HOME/build/cmake/android.toolchain.cmake"
    export CMAKE_GENERATOR=Ninja
    # Read by the toolchain file's users (SDL, Opus).
    export ANDROID_ABI=$abi ANDROID_PLATFORM=android-$api
    # 32-bit ARM: every Fire TV has NEON, which Rust doesn't count on by itself.
    flags="-C link-arg=-Wl,-z,max-page-size=16384"
    [ "$abi" = armeabi-v7a ] && flags+=" -C target-feature=+neon"
    export "CARGO_TARGET_${low^^}_RUSTFLAGS=$flags"
    cargo build --release -p stepcraft-android --target "$target"
    out=$work/apk/lib/$abi
    mkdir -p "$out"
    "$llvm/llvm-strip" -o "$out/libmain.so" "target/$target/release/libmain.so"
    sdl=$(find "target/$target/release/build" -path '*sdl3-sys*' -name libSDL3.so | head -n 1)
    "$llvm/llvm-strip" -o "$out/libSDL3.so" "$sdl"
done

# ---- the game's files ------------------------------------------------------------
game=$work/apk/assets/game
cp -r assets "$game/assets"
mkdir -p "$game/fonts" "$game/images"
cp brand/fonts/*.otf brand/fonts/*.ttf brand/fonts/*.txt "$game/fonts/"
cp -r brand/out/. "$game/images/"
cp LICENSE NOTICE THIRD-PARTY-LICENSES.txt "$game/"
[ -n "${SONGS_DIR:-}" ] && cp -r "$SONGS_DIR" "$game/Songs"

# ---- the app around it -----------------------------------------------------------
python3 packaging/android/pictures.py "$work/res/drawable"
"$tools/aapt2" compile --dir "$work/res" -o "$work/res.zip"
label=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
# 20270101.2255.0 is too long for Android's number: days and minutes count up as well.
IFS=. read -r day minute _ <<<"$label"
code=$((($(date -u -d "$day" +%s) / 86400 - 20000) * 1440 + 10#$minute / 100 * 60 + 10#$minute % 100))
"$tools/aapt2" link -o "$work/app.apk" --manifest packaging/android/AndroidManifest.xml \
    -I "$platform" --version-code "$code" --version-name "$label" ${DEBUGGABLE:+--debug-mode} \
    "$work/res.zip"
sdl_java=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/sdl3-src-*/SDL/android-project/app/src/main/java | sort -V | tail -n 1)
find "$sdl_java" packaging/android/java -name '*.java' >"$work/sources"
javac -nowarn -source 8 -target 8 -bootclasspath "$platform" -d "$work/classes" "@$work/sources" 2>&1 |
    grep -v '^Note:\|^Picked up\|warning' || true
find "$work/classes" -name '*.class' >"$work/compiled"
"$tools/d8" --release --min-api $api --lib "$platform" --output "$work/apk" "@$work/compiled"

(cd "$work/apk" && zip -q -r "$work/app.apk" classes.dex lib assets)
"$tools/zipalign" -f -p 4 "$work/app.apk" "$work/aligned.apk"
key=${ANDROID_KEYSTORE:-$HOME/.android/stepstream-test.keystore}
pass=${ANDROID_KEYSTORE_PASS:-android}
if [ ! -f "$key" ]; then
    mkdir -p "$(dirname "$key")"
    keytool -genkeypair -keystore "$key" -storepass "$pass" -alias stepstream -keyalg RSA \
        -keysize 2048 -validity 10000 -dname "CN=StepStream test"
fi
"$tools/apksigner" sign --ks "$key" --ks-pass "pass:$pass" --out dist/StepStream-android.apk "$work/aligned.apk"
ls -l dist/StepStream-android.apk
