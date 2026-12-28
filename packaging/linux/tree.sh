# Sourced by deb.sh and flatpak.sh: lays out a finished release zip the way a
# system package has it (docs/SPEC.md "The .deb and the Flatpak").
#
#   tree <zip> <game dir> <prefix> <kind>
#
# <game dir> gets the game, <prefix>/share the menu entry, the icons and the
# app store description. Run from the repository root; sets $id, $label and $version.
id=com.stepstreamgame.StepStream
label=$(scripts/version.sh label)
version=${label/_/.} # packages take no underscore

tree() {
  local zip=$1 game=$2 share=$3/share kind=$4 here=packaging/linux png n unzipped
  unzipped=$(mktemp -d)
  unzip -q "$zip" -d "$unzipped"
  mkdir -p "$(dirname "$game")" "$share/applications" "$share/metainfo"
  mv "$unzipped/STEPcraft" "$game"
  rmdir "$unzipped"
  # The menu entry does what the double-click launchers do.
  rm -f "$game/StepStream "*
  # Tells the game that it can't replace its own files (crates/stepcraft/src/package.rs).
  echo "$kind $label" > "$game/installed-by-system"
  # The second one is hidden and opens stepstream:// links from the website.
  cp "$here/$id.desktop" "$here/$id.Link.desktop" "$share/applications/"
  sed -e "s/@VERSION@/$version/" -e "s/@DATE@/$(date -u +%F)/" "$here/$id.metainfo.xml" \
    > "$share/metainfo/$id.metainfo.xml"
  for png in "$here"/icons/*.png; do
    n=$(basename "$png" .png)
    mkdir -p "$share/icons/hicolor/${n}x$n/apps"
    cp "$png" "$share/icons/hicolor/${n}x$n/apps/$id.png"
  done
}
