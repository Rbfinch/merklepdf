#!/bin/sh
# test_e2e.sh: end-to-end tests for Provenance PDF.
#
# Runs in a scratch copy of the repository, so your build/, .cas/ and
# provenance.db are left alone. Checks:
#   1. a clean build passes `make verify`, and a second `make` does nothing;
#   2. bit-for-bit determinism: two clean builds give identical hashes;
#   3. drift: mixing dataset roots makes `make verify` fail;
#   4. stale citation: an artifact rebuilt without re-emitting the manifest fails;
#   5. corruption: a tampered CAS object fails;
#   6. unverified lineage: a failed or missing execution fails;
#   7. a failing step publishes nothing and records its exit code;
#   8. `make crate` writes a self-consistent RO-Crate;
#   9. a store pinned to SHA-256 builds and verifies as well;
#  10. bin/toolchain prints valid install scripts for every OS/arch pair and
#      detects a font that does not match toolchain.lock.
set -eu

src=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/prov-e2e.XXXXXX")
log="$work/.log"
cleanup() { rm -rf "$work"; }
trap cleanup EXIT INT TERM

for d in Makefile toolchain.lock bin schema data queries plots manuscript tests; do cp -R "$src/$d" "$work/"; done
# Reuse an installed pinned toolchain (read-only use, so a symlink is enough).
[ ! -d "$src/.toolchain" ] || ln -s "$src/.toolchain" "$work/.toolchain"
cd "$work"

pass=0 failn=0
ok()   { pass=$((pass + 1)); printf '  ok   %s\n' "$*"; }
bad()  { failn=$((failn + 1)); printf '  FAIL %s\n' "$*"; sed 's/^/       | /' "$log" | tail -15; }
run()  { "$@" > "$log" 2>&1; }

# expect_fail DESCRIPTION PATTERN CMD...: CMD must fail and its output must match PATTERN.
expect_fail() {
  _d=$1 _p=$2; shift 2
  if run "$@"; then bad "$_d (expected failure, got success)"
  elif grep -q "$_p" "$log"; then ok "$_d"
  else bad "$_d (failed, but output did not match /$_p/)"
  fi
}
expect_ok() { _d=$1; shift; if run "$@"; then ok "$_d"; else bad "$_d"; fi; }

hashes() {
  for f in build/paper.pdf build/paper.html build/fig1.svg build/provenance.json build/summary_stats.tsv; do
    printf '%s %s\n' "$(sha256sum < "$f" 2>/dev/null || shasum -a 256 < "$f")" "$f"
  done | awk '{ print $1, $NF }'
}
sql() { sqlite3 -batch provenance.db "$@"; }
fig1_obj() { jq -r '.artifacts.fig1.cas_path' build/provenance.json; }

echo "prov-pdf e2e tests (scratch dir: $work)"

# 1. Clean build + verify + incremental no-op
expect_ok "clean build and verify" make all verify
if make -q all > /dev/null 2>&1; then ok "second make is a no-op (make -q)"; else bad "make -q all reports work to do"; fi
# Check the mode bits rather than `test -w`, which is always true for root.
case $(readlink build/fig1.svg 2>/dev/null):$(ls -lL build/fig1.svg | cut -c1-10) in
  ../.cas/objects/*:-r--r--r--) ok "build/fig1.svg is a relative symlink to a 0444 CAS object" ;;
  *) : > "$log"; bad "CAS symlink/permissions: $(ls -lL build/fig1.svg)" ;;
esac

# 2. Determinism
hashes > "$work/.h1"
run make distclean
expect_ok "second clean build" make all
hashes > "$work/.h2"
if cmp -s "$work/.h1" "$work/.h2"; then ok "bit-for-bit identical outputs across clean builds"
else diff "$work/.h1" "$work/.h2" > "$log" || true; bad "outputs differ between clean builds"; fi

# 3. Drift: Fig. 1 from another dataset, metrics from the original one
run make -B build/fig1.svg DATA=tests/fixtures/alt_readings.csv
run bin/emit-manifest
expect_fail "mixed dataset roots fail verify" "distinct dataset roots" make verify
expect_ok "restore consistent state" make -B all verify

# 4. Stale citation: summary rebuilt from another dataset, manifest not re-emitted
run make -B build/summary_stats.tsv DATA=tests/fixtures/alt_readings.csv
expect_fail "stale citation fails verify" "stale citation" make verify
expect_ok "restore consistent state" make -B all verify

# 5. Corruption of a cited CAS object
obj=$(fig1_obj)
chmod u+w "$obj"; printf '<!-- tampered -->' >> "$obj"; chmod 444 "$obj"
expect_fail "corrupted CAS object fails verify" "corrupted" make verify
rm -f "$obj"
expect_ok "restore after corruption" make -B all verify

# 6. Unverified lineage
fa=$(jq -r '.artifacts.fig1.action_hash' build/provenance.json)
sql "UPDATE executions SET exit_code = 1 WHERE action_hash = X'$fa';"
expect_fail "failed execution in lineage fails verify" "failed execution" make verify
sql "UPDATE executions SET exit_code = 0 WHERE action_hash = X'$fa';"
sa=$(jq -r '.artifacts.summary_stats.action_hash' build/provenance.json)
sh=$(jq -r '.artifacts.summary_stats.hash' build/provenance.json)
sql "DELETE FROM edges WHERE src = X'$sa' AND dst = X'$sh' AND kind = 'out';"
expect_fail "artifact without a producing execution fails verify" "no successful execution" make verify
expect_ok "restore after lineage tampering" sh -c 'make distclean && make all verify'

# 7. A failing step publishes nothing
if run bin/cas-put -o build/broken.txt -s broken -i build/data.csv -- sh -c 'echo partial; exit 3'; then
  bad "failing step should exit non-zero"
else
  rc=$(sql "SELECT exit_code FROM executions WHERE step = 'broken';")
  if [ "$rc" = 3 ] && [ ! -e build/broken.txt ]; then ok "failing step recorded (exit 3), nothing published"
  else bad "failing step: exit_code='$rc', output exists=$([ -e build/broken.txt ] && echo yes || echo no)"; fi
fi

# 8. RO-Crate
expect_ok "make crate" make crate
m=dist/crate/ro-crate-metadata.json
if jq -e '
    (.["@graph"] | map(.["@id"])) as $ids
    | (.["@graph"][] | select(.["@id"] == "./") | .["@type"] == "Dataset" and has("datePublished"))
      and ([.["@graph"][] | select(.["@type"] == "CreateAction")] | length >= 5)
      and ([.["@graph"][] | select(.["@type"] == "CreateAction")
            | (.object + .result + [.instrument])[] | .["@id"]] | all(. as $r | $ids | index($r)))
      and ([.["@graph"][] | select(.["@id"] == "./") | .hasPart[] | .["@id"]] | all(. as $r | $ids | index($r)))
  ' "$m" > "$log" 2>&1; then ok "ro-crate-metadata.json is self-consistent"
else bad "ro-crate-metadata.json references dangling entities"; fi
missing=''
for f in paper.pdf paper.html provenance.db provenance.json; do [ -f "dist/crate/$f" ] || missing="$missing $f"; done
for id in $(jq -r '.["@graph"][] | select(.["@type"] == "File") | .["@id"]' "$m"); do
  [ -f "dist/crate/$id" ] || missing="$missing $id"
done
if [ -z "$missing" ]; then ok "every File entity exists in dist/crate"; else : > "$log"; bad "missing in crate:$missing"; fi
if [ "$(sqlite3 dist/crate/provenance.db 'PRAGMA integrity_check;')" = ok ]; then ok "crate provenance.db passes integrity_check"
else : > "$log"; bad "crate provenance.db integrity"; fi

# 9. SHA-256 store
run make distclean
expect_ok "SHA-256 pinned store builds and verifies" env PROV_HASH=sha256 make all verify
if [ "$(sql "SELECT value FROM meta WHERE key = 'hash_algo';")" = sha256 ]; then ok "hash_algo pinned to sha256 in meta"
else : > "$log"; bad "hash_algo not pinned"; fi

# 10. Toolchain helper
tc_ok=1
for os in debian alpine macos; do
  for arch in x86_64 aarch64; do
    if ! bin/toolchain install-commands --os "$os" --arch "$arch" > "$work/.inst" 2> "$log" ||
       ! sh -n "$work/.inst" 2>> "$log"; then
      tc_ok=0; echo "$os/$arch: script invalid" >> "$log"; continue
    fi
    k="TYPST_SHA256_${arch}_$( [ "$os" = macos ] && echo macos || echo linux )"
    for key in "$k" GNUPLOT_SHA256 DEJAVU_SHA256; do
      v=$(sed -n "s/^$key=//p" toolchain.lock)
      grep -q "'$v'" "$work/.inst" || { tc_ok=0; echo "$os/$arch: $key not pinned in script" >> "$log"; }
    done
  done
done
if [ "$tc_ok" -eq 1 ]; then ok "install scripts for debian/alpine/macos x x86_64/aarch64 are valid and pinned"
else bad "toolchain install-commands"; fi
mkdir -p "$work/.fakefont"; printf 'not a font' > "$work/.fakefont/DejaVuSans.ttf"
expect_fail "toolchain check rejects a non-upstream font" "MISMATCH" env FONT_DIR="$work/.fakefont" bin/toolchain check
expect_fail "unsupported OS is refused" "unsupported" bin/toolchain install-commands --os plan9

echo "prov-pdf e2e: $pass passed, $failn failed"
[ "$failn" -eq 0 ]
