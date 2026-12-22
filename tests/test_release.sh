#!/bin/sh
# test_release.sh PROGRAM: check that an mpdf program works on this computer.
#
# Starts a new paper with it in a temporary folder, accepts and verifies that,
# and lets bin/audit check the record. It needs what a user needs: typst,
# gnuplot, sqlite3, pdffonts and the DejaVu fonts, and b3sum for bin/audit.
# TOOLCHAIN=FOLDER uses pinned tools from there.
set -eu
[ $# -eq 1 ] || { echo "usage: test_release.sh PROGRAM" >&2; exit 2; }
program=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
work=$(mktemp -d "${TMPDIR:-/tmp}/mpdf-release.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM
cd "$work"
"$program" --version
"$program" init "my paper" > /dev/null
cd "my paper"
"$program" accept
"$program" verify
bin/audit
for f in build/paper.pdf build/paper.html; do [ -s "$f" ] || { echo "no $f" >&2; exit 1; }; done
echo "test_release: OK"
