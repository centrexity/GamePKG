#!/usr/bin/env bash
# Build a self-contained GamePKG Flatpak bundle from a Linux release archive.
#
# The bundle contains the released host binaries. Its tiny launcher forwards
# the GUI and CLI to the host through the Flatpak session portal, because
# GamePKG needs nested bubblewrap sandboxes and the user's Rust toolchain.
set -euo pipefail

usage() {
    echo "usage: $0 <gamepkg-VERSION-linux-x86_64.tar.gz> [--output-dir DIR]" >&2
    exit 2
}

archive=
output_dir=
while [ $# -gt 0 ]; do
    case "$1" in
        --output-dir) [ $# -ge 2 ] || usage; output_dir=$2; shift 2 ;;
        --help|-h) usage ;;
        -*) usage ;;
        *) [ -z "$archive" ] || usage; archive=$1; shift ;;
    esac
done
[ -n "$archive" ] || usage
[ -f "$archive" ] || { echo "no such archive: $archive" >&2; exit 2; }
archive=$(cd "$(dirname "$archive")" && pwd)/$(basename "$archive")

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
top=$(set +o pipefail; tar -tzf "$archive" | head -n1 | cut -d/ -f1)
case "$top" in
    gamepkg-*-linux-x86_64) ;;
    *) echo "unexpected archive root: $top" >&2; exit 2 ;;
esac
version=${top#gamepkg-}
version=${version%-linux-x86_64}

work=${GAMEPKG_FLATPAK_BUILD:-$HOME/gamepkg-flatpak}
out=${output_dir:-$work}
mkdir -p "$out"
out=$(cd "$out" && pwd)/gamepkg-$version-x86_64.flatpak

rm -rf "$work/app" "$work/extract" "$work/repo"
mkdir -p "$work/extract"
tar -xzf "$archive" -C "$work/extract"

flatpak build-init "$work/app" com.gamepkg.GamePKG \
    org.freedesktop.Sdk org.freedesktop.Platform 25.08
cp -a "$work/extract/$top/." "$work/app/files/"
cc -O2 -s -o "$work/app/files/bin/gamepkg-flatpak" "$here/gamepkg-flatpak.c"
cp "$work/app/files/bin/gamepkg-flatpak" "$work/app/files/bin/gamepkg-flatpak-cli"

install -Dm644 "$here/com.gamepkg.GamePKG.desktop" \
    "$work/app/files/share/applications/com.gamepkg.GamePKG.desktop"
install -Dm644 "$here/com.gamepkg.GamePKG.metainfo.xml" \
    "$work/app/files/share/metainfo/com.gamepkg.GamePKG.metainfo.xml"
for size in 16 24 32 48 64 128 256 512; do
    install -Dm644 "$here/icons/com.gamepkg.GamePKG-$size.png" \
        "$work/app/files/share/icons/hicolor/${size}x${size}/apps/com.gamepkg.GamePKG.png"
done

flatpak build-finish "$work/app" \
    --command=gamepkg-flatpak \
    --talk-name=org.freedesktop.Flatpak \
    --env=GAMEPKG_FLATPAK=1
flatpak build-export "$work/repo" "$work/app" master >/dev/null
flatpak build-bundle "$work/repo" "$out" com.gamepkg.GamePKG master >/dev/null

(cd "$(dirname "$out")" && sha256sum "$(basename "$out")" >"$(basename "$out").sha256")
echo "$out"
cat "$out.sha256"
