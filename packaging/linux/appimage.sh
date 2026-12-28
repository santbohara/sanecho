#!/usr/bin/env bash
# Runs inside the container, which holds the AppImage tools.
#
#   appimage.sh BINARY OUTPUT
set -euo pipefail
binary=$1
output=$2

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

app="$work/Sanecho.AppDir"
install -Dm755 "$binary" "$app/usr/bin/sanecho"
install -Dm644 packaging/linux/sanecho.desktop "$app/usr/share/applications/sanecho.desktop"
install -Dm644 assets/icons/sanecho-256.png "$app/usr/share/icons/hicolor/256x256/apps/sanecho.png"
install -Dm644 -t "$app/usr/share/doc/sanecho" LICENSE target/THIRD-PARTY-LICENSES.txt
cp packaging/linux/sanecho.desktop assets/icons/sanecho-256.png "$app/"
mv "$app/sanecho-256.png" "$app/sanecho.png"
ln -s sanecho.png "$app/.DirIcon"
ln -s usr/bin/sanecho "$app/AppRun"

# Containers have no FUSE, so the tool is extracted instead of mounted.
ARCH=x86_64 /opt/appimage/appimagetool --appimage-extract-and-run \
  --runtime-file /opt/appimage/runtime --no-appstream \
  --mksquashfs-opt -Xcompression-level --mksquashfs-opt 22 \
  --mksquashfs-opt -b --mksquashfs-opt 1M \
  "$app" "$output"
