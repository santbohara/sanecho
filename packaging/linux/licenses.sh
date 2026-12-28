#!/usr/bin/env bash
# Writes the licences of everything the packages include into one file. Fails
# if a library has none, so that a new one is not forgotten.
#
#   licenses.sh OUTPUT
set -euo pipefail
export LC_ALL=C
output=$1

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Libraries often share the same text, so each text is kept once.
add() {
  local name=$1 file sum
  shift
  for file; do
    [ -s "$file" ] || { echo "$file is empty" >&2; return 1; }
    sum=$(sha256sum <"$file")
    sum=${sum%% *}
    cp "$file" "$work/$sum.text"
    echo "$name" >>"$work/$sum.names"
  done
}

# Slint is used under its royalty-free licence, not the two others it offers.
find_texts() {
  find "$1" -type f ! -path '*/tests/*' ! -name 'GPL-3.0*' ! -name 'LicenseRef-Slint-Software*' \
    \( -iname 'licen[cs]e*' -o -iname 'copying*' -o -iname 'copyright*' -o -iname 'notice*' \
    -o -iname 'unlicense*' -o -path '*/LICENSES/*' \)
}

cargo tree --locked --target x86_64-unknown-linux-gnu --edges normal,no-proc-macro \
  --prefix none --format '{p}' | sed 's/ (\*)$//' | grep -v '^sanecho ' | sort -u >"$work/libraries"

while read -r name version _; do
  folder=$(echo "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/"$name-${version#v}")
  mapfile -t texts < <(find_texts "$folder")
  # Some libraries leave the text out of what they publish.
  if [ ${#texts[@]} -eq 0 ]; then
    mapfile -t texts < <(compgen -G "packaging/licenses/${name%%_*}*.txt")
  fi
  if [ ${#texts[@]} -eq 0 ]; then
    echo "$name $version has no licence text. Add it to packaging/licenses." >&2
    exit 1
  fi
  add "$name ${version#v}" "${texts[@]}"
done <"$work/libraries"

# Rust's own notice is a web page. The texts it links to are beside it.
rust="$(rustc --print sysroot)/share/doc/rust"
sed -n '/<h1>/,$p' "$rust/COPYRIGHT-library.html" \
  | sed -e 's/<[^>]*>//g' -e 's/^ *$//' \
    -e "s/&#34;/\"/g; s/&#39;/'/g; s/&#60;/</g; s/&#62;/>/g; s/&amp;/\&/g" \
  | cat -s >"$work/rust.txt"
add "The Rust standard library" "$work/rust.txt" \
  "$rust"/licenses/{Apache-2.0,LLVM-exception,MIT,Unicode-3.0,BSD-2-Clause}.txt

add "Source Code Pro, the fixed-width font" assets/fonts/SourceCodePro-LICENSE.txt
for file in packaging/licenses/appimage/*.txt; do
  add "$(basename "$file" .txt), only in the AppImage" "$file"
done

line=$(printf '=%.0s' {1..80})
{
  echo "Sanecho includes the software below. Each text applies to what is listed above it."
  for names in $(grep -H -m1 '' "$work"/*.names | sort -t: -k2 | cut -d: -f1); do
    printf '\n%s\n' "$line"
    sort -u "$names"
    printf '%s\n\n' "$line"
    cat "${names%.names}.text"
    echo
  done
} >"$output"
echo "$output: $(wc -l <"$work/libraries") libraries, $(find "$work" -name '*.text' | wc -l) texts"
