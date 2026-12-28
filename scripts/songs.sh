#!/usr/bin/env bash
# Gets the songs ready for the downloads (docs/SPEC.md "Songs in the download").
#
#   scripts/songs.sh <songs repo> <out dir>
#
# <songs repo>: a checkout of leecyrille/stepstream-songs, which holds the "StepStream Song
# Pack" folder and the "StepStream Workout" one. Copies both into <out dir>, for SONGS_DIR in
# scripts/package.sh. Stops if a song has no steps or no audio, or if a licence is missing.
set -euo pipefail
src=${1:?songs repo}
out=${2:?out dir}

mkdir -p "$out"
for pack in "StepStream Song Pack" "StepStream Workout"; do
  songs=0
  for song in "$src/$pack"/*/; do
    steps=$(compgen -G "$song*.ssc" | head -n 1) || {
      echo "no .ssc file in $song" >&2
      exit 1
    }
    # The workout versions play the audio in the song pack's folder.
    music=$(sed -n 's/^#MUSIC:\(.*\);.*$/\1/p' "$steps" | head -n 1)
    if [[ -z $music || ! -f $song$music ]]; then
      echo "no audio for $song: ${music:-no #MUSIC}" >&2
      exit 1
    fi
    songs=$((songs + 1))
  done
  if [[ ! -f $src/$pack/LICENSE.txt ]]; then
    echo "no LICENSE.txt in $src/$pack" >&2
    exit 1
  fi
  cp -r "$src/$pack" "$out/"
  echo "$songs songs in $out/$pack"
done
