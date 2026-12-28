#!/usr/bin/env bash
# Runs inside the container. Use build.sh to start it.
set -euo pipefail

version=$(cargo pkgid | sed 's/.*[#@]//')
name="sanecho-$version-linux-x86_64"
binary=target/release/sanecho

# The linker keeps only one copy of functions that are identical.
cargo rustc --release --locked --bin sanecho -- -C link-arg=-Wl,--icf=all

bash packaging/linux/licenses.sh target/THIRD-PARTY-LICENSES.txt

cargo deb --no-build --no-strip --output "dist/$name.deb"
cargo generate-rpm --output "dist/$name.rpm"
bash packaging/linux/appimage.sh "$binary" "dist/$name.AppImage"

folder="target/sanecho-$version"
rm -rf "$folder"
mkdir "$folder"
cp "$binary" packaging/linux/sanecho.desktop assets/logo.svg \
  assets/icons/sanecho-256.png LICENSE target/THIRD-PARTY-LICENSES.txt README.md "$folder/"
tar -C target -czf "dist/$name.tar.gz" "sanecho-$version"

"dist/$name.AppImage" --appimage-extract-and-run --version

check_size() {
  size=$(stat -c %s "$1")
  echo "$1: $size bytes (limit $2)"
  test "$size" -le "$2"
}
check_size "$binary" 16000000
for package in "dist/$name".*; do
  check_size "$package" 8000000
done
