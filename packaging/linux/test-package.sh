#!/usr/bin/env bash
# Installs a package in a clean container and opens the window on a virtual
# display.
#
#   test-package.sh IMAGE PACKAGE
set -euo pipefail
image=$1
package=$(realpath "$2")

podman run --rm --security-opt label=disable --volume "$package:/tmp/$(basename "$package"):ro" "$image" \
  bash -euo pipefail -c '
case $1 in
  *.deb)
    export DEBIAN_FRONTEND=noninteractive
    install="apt-get install -y -qq --no-install-recommends"
    display_tools="xvfb x11-utils"
    apt-get update -qq ;;
  *.rpm)
    install="dnf install -y -q --setopt=install_weak_deps=False"
    display_tools="xorg-x11-server-Xvfb /usr/bin/xwininfo" ;;
esac

$install "$1" >/dev/null
sanecho --version

# Checked before the display tools are installed, as those bring X11 libraries.
for library in libwayland-client.so.0 libX11.so.6 libX11-xcb.so.1 libXcursor.so.1 \
  libXi.so.6 libxkbcommon.so.0 libxkbcommon-x11.so.0; do
  ldconfig -p | grep -q "$library" || { echo "missing $library"; exit 1; }
done

$install $display_tools >/dev/null
Xvfb :9 -screen 0 1280x800x24 >/dev/null 2>&1 &
export DISPLAY=:9
for _ in $(seq 60); do
  xwininfo -root >/dev/null 2>&1 && break
  sleep 0.5
done
sanecho &
for _ in $(seq 20); do
  if xwininfo -name Sanecho >/dev/null 2>&1; then
    sleep 1
    kill -0 $!
    echo "window opened"
    exit 0
  fi
  sleep 0.5
done
echo "the window did not open"
exit 1
' _ "/tmp/$(basename "$package")"
