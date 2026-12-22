#!/bin/sh
# third-party.sh OUTPUT: write the licences of everything inside mpdf, as HTML.
# Needs cargo-about (https://github.com/EmbarkStudios/cargo-about). Fails when a
# package has a licence that about.toml does not list.
set -eu
[ $# -eq 1 ] || { echo "usage: third-party.sh OUTPUT" >&2; exit 2; }
out=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
cd "$(dirname "$0")"
cargo about generate --fail --locked -o "$out" about.hbs
# The fonts are files inside a package, so cargo-about does not see their terms.
assets=$(cargo metadata --format-version 1 --locked |
  grep -o '"manifest_path":"[^"]*/typst-assets-[0-9][^"/]*/Cargo.toml"' |
  sed 's/^"manifest_path":"//; s/Cargo.toml"$//' | head -n 1)
[ -f "${assets}NOTICE" ] || { echo "third-party.sh: no NOTICE in typst-assets" >&2; exit 1; }
# Nor does it see what is not a package: the C library and Rust's own library.
{
  echo '<h2 id="libraries">Rust standard library, musl and SQLite</h2>'
  echo '<p>The Rust standard library is copyright The Rust Project Contributors. The Linux'
  echo 'programs also contain musl, copyright © 2005-2020 Rich Felker, et al. Both are used'
  echo 'under the MIT licence:</p>'
  echo '<pre>'
  sed -n '/^Permission is hereby/,$p' ../LICENSE-MIT
  echo '</pre>'
  echo '<p>SQLite is in the public domain.</p>'
  echo '<h2 id="fonts">Fonts and data that come with Typst</h2>'
  echo '<pre>'
  sed 's/&/\&amp;/g; s/</\&lt;/g; s/>/\&gt;/g' "${assets}NOTICE"
  echo '</pre>'
  echo '</body>'
  echo '</html>'
} >> "$out"
