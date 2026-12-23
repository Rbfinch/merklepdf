#!/bin/sh
# test_e2e.sh: end-to-end tests for merklepdf.
#
# Runs in a scratch copy of the repository, so your build/, .cas/ and
# provenance.db are left alone. Checks:
#   1. a clean build passes `make verify`, and a second `make` runs nothing;
#   2. bit-for-bit determinism: two clean builds give identical hashes;
#   3. drift: mixing dataset roots makes `make verify` fail;
#   4. stale citation: an artifact rebuilt without re-emitting the manifest fails;
#   5. corruption: a tampered CAS object fails;
#   6. unverified lineage: a failed or missing execution fails;
#   7. a failing step publishes nothing and records its exit code;
#   8. `make crate` writes a self-consistent RO-Crate;
#   9. a store pinned to SHA-256 builds and verifies as well;
#  10. bin/toolchain prints valid install scripts for every OS/arch pair and
#      detects a font that does not match toolchain.lock;
#  11. put {out}/{outN} placeholders and multi-output steps;
#  12. new steps in mpdf.toml add PNG + PDF figures and a metrics table, and
#      removing them drops their outputs from the manifest;
#  13. #allow-datasets permits declared datasets and rejects the rest;
#  14. the number lint flags typed numbers (prose, equation decimals) and the
#      gate fails false claims; malformed claims do not compile.
#  15. CLAIM_MARKS=on|off: ticks change the PDF, each setting is cached, and
#      a failing claim gets a cross.
#  16. metric units and descriptions: unit: auto / unit: "..." checks, the
#      note on undescribed metrics, HTML tooltips (descriptions, claim values,
#      figure steps and inputs), the store migration from v2, and a step
#      whose output is its input (a loop in the lineage);
#  17. verified bibliography: DOI snapshot (fixtures via file://), checks of
#      the expected author and year, plain bibliographies rejected, and
#      unverified extra entries counted or failed;
#  18. known-answer tests: they pass, catch a wrong formula (via the hand
#      answers and the awk oracle), a wrong expected value and a scrambled
#      file, and verify reports failed or missing coverage;
#  19. results lock: verify requires and matches it, reports a changed value
#      precisely, make accept records it, and update refuses a failing paper;
#  20. wider prose lint: number words and comparisons outside a claim fail,
#      claims and #literal[] exempt them, #metric(words:) writes integers;
#  21. verify --json: the report on success, lint, claim, lock and compile
#      findings with their keys, pages and expected/actual values;
#  (17 also: title fragments, retraction/correction notices, uncited entries)
#  22. checkable Methods statements: a file path in the prose fails the lint,
#      #computed-by names a real input of the step, #source must lie upstream
#      of a citation in the current build, an edited script is reported as
#      stale, and the lock records each named file.
#  23. data and value contracts: a dataset is checked against its schema
#      before it is registered (types, ranges, values, row count, header,
#      unique keys), and every metric must meet its declared limits;
#  24. output hygiene: Typst warnings, unreferenced or unlabelled figures,
#      images without alt text and fonts not embedded in the PDF fail.
#  25. feedback loop for agents: every finding has check, key, page,
#      expected/actual and a hint; make verify puts build-time failures (data
#      contract, reference list, failing step, malformed limits) in
#      build/verify.json too.
#  26. unknown keys (metric, artifact, field, claim name, citation, label,
#      dataset): the error suggests the closest known key and lists them
#      all; the finding has actual, expected and a replacement hint.
#  27. a faster loop: verify reusing the evaluation made in the parallel build
#      (never a stale one), the draft of mpdf watch, and serial and
#      parallel builds giving the same bytes;
#  28. the independent verifier: it accepts the project and its crate, finds
#      an edited database, value and object, and changes nothing;
#  29. the Makefile: a missing program and settings of earlier versions.
set -eu

src=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/mpdf-e2e.XXXXXX")
log="$work/.log"
cleanup() { rm -rf "$work"; }
trap cleanup EXIT INT TERM

for d in Makefile mpdf.toml toolchain.lock bin schema data queries plots analysis kat manuscript tests; do
  [ ! -e "$src/$d" ] || cp -R "$src/$d" "$work/"
done
# Reuse an installed pinned toolchain (read-only use, so a symlink is enough).
[ ! -d "$src/.toolchain" ] || ln -s "$src/.toolchain" "$work/.toolchain"
cd "$work"
# mpdf finds these tools itself. Some tests also call them directly.
[ ! -d .toolchain/bin ] || PATH="$work/.toolchain/bin:$PATH"

# The program under test. The Makefile uses the same variable.
MPDF_RS=${MPDF_RS:-$src/rust/target/release/mpdf}
[ -x "$MPDF_RS" ] || { echo "no program at $MPDF_RS: run (cd rust && cargo build --release), or set MPDF_RS" >&2; exit 1; }
export MPDF_RS
PUT="$MPDF_RS put" GATE="$MPDF_RS gate" CHECK_DATA="$MPDF_RS check-data"
# The gate tests keep their own settings; a build uses mpdf.toml.
MK_METRICS=$("$MPDF_RS" list metrics) MK_PUBLISHED=$("$MPDF_RS" list published)
# manifest [-M TABLE] [PATH...]: write the manifest from what is in the store,
# with more tables and paths than mpdf.toml lists, and build nothing.
manifest() {
  _tables=
  for _t in $MK_METRICS; do _tables="$_tables -M $_t"; done
  # shellcheck disable=SC2086 # no path here has spaces
  "$MPDF_RS" manifest -o build/provenance.json $_tables "$@" $MK_PUBLISHED
}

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

echo "mpdf e2e tests (scratch dir: $work)"

# 1. Clean build + verify + incremental no-op
expect_ok "clean build and verify" make all verify
if run make all && grep -q ": 0 run, " "$log"; then ok "a second make runs nothing"; else bad "a second make runs something"; fi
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
run make build/fig1.svg DATA=tests/fixtures/alt_readings.csv
run manifest
# make verify would rebuild and so repair this state: check it with the gate itself.
expect_fail "mixed dataset roots fail verify" "distinct dataset roots" $GATE
expect_ok "restore consistent state" make all verify

# 4. Stale citation: summary rebuilt from another dataset, manifest not re-emitted
run make build/summary_stats.tsv DATA=tests/fixtures/alt_readings.csv
expect_fail "stale citation fails verify" "stale citation" $GATE
expect_ok "restore consistent state" make all verify

# 5. Corruption of a cited CAS object
obj=$(fig1_obj)
chmod u+w "$obj"; printf '<!-- tampered -->' >> "$obj"; chmod 444 "$obj"
expect_fail "corrupted CAS object fails verify" "corrupted" make verify
rm -f "$obj"
expect_ok "restore after corruption" make all verify

# 6. Unverified lineage (make verify would run the step again)
fa=$(jq -r '.artifacts.fig1.action_hash' build/provenance.json)
sql "UPDATE executions SET exit_code = 1 WHERE action_hash = X'$fa';"
expect_fail "failed execution in lineage fails verify" "failed execution" $GATE
sql "UPDATE executions SET exit_code = 0 WHERE action_hash = X'$fa';"
sa=$(jq -r '.artifacts.summary_stats.action_hash' build/provenance.json)
sh=$(jq -r '.artifacts.summary_stats.hash' build/provenance.json)
sql "DELETE FROM edges WHERE src = X'$sa' AND dst = X'$sh' AND kind = 'out';"
expect_fail "artifact without a producing execution fails verify" "no successful execution" $GATE
expect_ok "restore after lineage tampering" sh -c 'make distclean && make all verify'

# 7. A failing step publishes nothing
if run $PUT -o build/broken.txt -s broken -i build/data.csv -- sh -c 'echo partial; exit 3'; then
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
expect_ok "SHA-256 pinned store builds and verifies" env MPDF_HASH=sha256 make all verify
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

# 11. Placeholders and multi-output steps
run make distclean
run make build/data.csv
if run $PUT -o build/p.svg -s t:ext -- sh -c 'case $1 in *.svg) printf "<svg/>" > "$1" ;; *) exit 9 ;; esac' sh '{out}'
then ok "{out} is a temporary path with the extension of -o"; else bad "{out} placeholder"; fi
if run $PUT -o build/m1.txt -k m1 -o build/m2.txt -k m2 -s t:multi -- \
     sh -c 'printf one > "$1"; printf two > "$2"' sh '{out1}' '{out2}' &&
   [ "$(cat build/m1.txt)$(cat build/m2.txt)" = onetwo ] &&
   run $PUT -o build/m1.txt -k m1 -o build/m2.txt -k m2 -s t:multi -- \
     sh -c 'printf one > "$1"; printf two > "$2"' sh '{out1}' '{out2}' && grep -q cached "$log"
then ok "multi-output step publishes both outputs and is cached as a unit"; else bad "multi-output step"; fi
expect_fail "unwritten placeholder output fails" "did not write {out2}" \
  $PUT -o build/u1.txt -o build/u2.txt -s t:unwritten -- sh -c 'printf x > "$1"' sh '{out1}' '{out2}'
if [ ! -e build/u1.txt ]; then ok "nothing published by the failed multi-output step"
else : > "$log"; bad "partial publish"; fi
expect_fail "placeholder without a matching -o fails" "no matching -o" \
  $PUT -o build/r.txt -s t:range -- sh -c ':' sh '{out2}'
expect_fail "several outputs without placeholders fail" "must write them through" \
  $PUT -o build/a.txt -o build/b.txt -s t:nostdout -- echo hi

# 12. New steps: multi-output PNG + PDF figures and a metrics table.
cp mpdf.toml .mpdf.orig
mkdir analysis
cat > analysis/swatch.sh <<'SH'
typst compile --ignore-system-fonts --ppi 72 "$1" "$2" &&
typst compile --ignore-system-fonts --creation-timestamp 0 "$1" "$3"
SH
cat >> mpdf.toml <<'TOML'

[tool.typst]
version = ["typst", "--version"]

[step."render:swatch"]
run = ["sh", "analysis/swatch.sh", "tests/fixtures/swatch.typ", "{out1}", "{out2}"]
inputs = ["build/data.csv", "tests/fixtures/swatch.typ", "analysis/swatch.sh"]
tools = ["typst"]
out = [
  { path = "build/swatch.png", key = "swatch_png", type = "image/png" },
  { path = "build/swatch.pdf", key = "swatch_pdf", type = "application/pdf" },
]

[step."query:extra"]
run = ["sh", "-c", "printf '%s\\t%s\\n' n_rows \"$(($(wc -l < build/data.csv) - 1))\""]
inputs = ["build/data.csv"]
out = { path = "build/extra_metrics.tsv", key = "extra_metrics", type = "text/tab-separated-values", metrics = true }
TOML
cp manuscript/paper.typ .paper.orig
cp manuscript/paper.lock .lock.orig
cat >> manuscript/paper.typ <<'TYP'

Rows counted by an extra step: #metric("n_rows"); see @fig:png and @fig:pdf.
#verified-fig("swatch_png", [A raster figure.], width: 30%, alt: "A colour swatch.") <fig:png>
#verified-fig("swatch_pdf", [A vector PDF figure.], width: 30%, alt: "A colour swatch.") <fig:pdf>
TYP
expect_fail "the results lock reports the new figures and value" "results lock: added: figure swatch_png" make all verify
expect_ok "make accept records them" make accept
if run make all verify && grep -q "4 figure(s)" "$log" &&
   [ "$(jq -r '.metrics.n_rows.value' build/provenance.json)" = 126 ] &&
   [ "$(jq -r '.artifacts.swatch_png.media_type' build/provenance.json)" = image/png ]
then ok "steps added to mpdf.toml give PNG + PDF figures and a metric"
else bad "steps added to mpdf.toml"; fi
rm analysis/swatch.sh
rmdir analysis
cp .mpdf.orig mpdf.toml
cp .paper.orig manuscript/paper.typ
cp .lock.orig manuscript/paper.lock
if run make all verify && [ "$(jq -r '.artifacts | has("swatch_png")' build/provenance.json)" = false ] &&
   [ "$(jq -r '.metrics | has("n_rows")' build/provenance.json)" = false ]
then ok "removing the steps drops their outputs from the manifest"; else bad "stale outputs after removing steps"; fi

# 13. Declared datasets: a second dataset with its own key and figure.
run $PUT -r -o build/alt.csv -k alt -m text/csv tests/fixtures/alt_readings.csv
run $PUT -o build/alt.tsv -k alt_data -m text/tab-separated-values -s query:alt -i build/alt.csv \
  -I queries/fig1_summary.sql -- sqlite3 -batch -bail -cmd '.import --csv build/alt.csv readings' :memory:
run $PUT -o build/alt.svg -k altfig -m image/svg+xml -s plot:alt -I build/alt.tsv -i plots/fig1.gp -- gnuplot plots/fig1.gp
run manifest build/alt.svg
for v in none ok narrow; do
  { cat manuscript/paper.typ; printf '\nSee @fig:alt.\n#verified-fig("altfig", [Second campaign.], alt: "Daily means, second campaign.") <fig:alt>\n'
    case $v in ok) printf '#allow-datasets("dataset", "alt")\n' ;; narrow) printf '#allow-datasets("dataset")\n' ;; esac
  } > "manuscript/two_$v.typ"
done
expect_fail "two datasets without #allow-datasets fail" "distinct dataset roots" $GATE manuscript/two_none.typ
expect_ok "two declared datasets pass" $GATE manuscript/two_ok.typ
expect_fail "an undeclared dataset fails" "does not list" $GATE manuscript/two_narrow.typ

# 14. Number lint and claims (variants of the paper, checked with the gate)
run make all
variant() { { cat manuscript/paper.typ; printf '\n%s\n' "$2"; } > "manuscript/v_$1.typ"; }
variant prose 'The mean was 14.79 a.u. over 14 days.'
variant mathdec '$ y = 12.19 + x^2 $'
variant mathint '$ y = 2 x^2 + 1 $'
variant literal 'Whiskers extend #literal(reason: "by convention")[1.5] IQR.'
variant newpage '#pagebreak() More words. #set page(flipped: true)
Words on a page of their own.'
variant false '#claim("slope_alpha > slope_gamma")[alpha drifts fastest].'
variant nometric '#claim("1 < 2")[a tautology].'
variant notbool '#claim("slope_alpha + 1")[not a test].'
expect_fail "a number typed in prose fails the lint" "bare number on page .*14.79" $GATE manuscript/v_prose.typ
expect_fail "a decimal typed in an equation fails the lint" "bare number on page .*12.19" $GATE manuscript/v_mathdec.typ
expect_ok "integers in equations pass the lint" $GATE manuscript/v_mathint.typ
expect_ok "#literal[] exempts a deliberate constant" $GATE manuscript/v_literal.typ
expect_ok "the footer's page numbers pass the lint after a page break" $GATE manuscript/v_newpage.typ
if run env MPDF_LINT=warn $GATE manuscript/v_prose.typ && grep -q "WARN: bare number" "$log"
then ok "MPDF_LINT=warn reports without failing"; else bad "MPDF_LINT=warn"; fi
expect_ok "MPDF_LINT=off skips the lint" env MPDF_LINT=off $GATE manuscript/v_prose.typ
{ printf '#import "mpdf.typ": metric\nSlope #metric("slope").\n'; } > manuscript/v_nolint.typ
expect_fail "a document without the lint active fails" "lint is not active" $GATE manuscript/v_nolint.typ
expect_fail "a false claim fails verify" "claim does not hold: slope_alpha > slope_gamma" $GATE manuscript/v_false.typ
expect_fail "a claim naming no metric does not compile" "names no numeric metric" $GATE manuscript/v_nometric.typ
expect_fail "a claim that is not a boolean does not compile" "not a boolean test" $GATE manuscript/v_notbool.typ

# 15. Claim markers as a compile option
run make all
pdf_off=$(cksum < build/paper.pdf)
expect_ok "CLAIM_MARKS=on builds" make all CLAIM_MARKS=on
pdf_on=$(cksum < build/paper.pdf)
if [ "$pdf_on" != "$pdf_off" ]; then ok "markers change the PDF"; else bad "markers change the PDF"; fi
if [ "$(grep -o 'class="prov-mark holds"' build/paper.html | wc -l | tr -d ' ')" = 3 ]; then ok "HTML marks all 3 claims"; else bad "HTML marks all 3 claims"; fi
if run make CLAIM_MARKS=on && grep -q ": 0 run, " "$log"; then ok "CLAIM_MARKS=on is up to date on a second run"; else bad "CLAIM_MARKS=on a second time"; fi
if run make all && grep -q 'typst:pdf .*cached' build/build.log && [ "$(cksum < build/paper.pdf)" = "$pdf_off" ]
then ok "switching back to off reuses the cached unmarked PDF"; else bad "switching back to off"; fi
if ! grep -q 'class="prov-mark' build/paper.html; then ok "unmarked HTML has no markers"; else bad "unmarked HTML has no markers"; fi
expect_fail "an invalid CLAIM_MARKS is rejected" "must be on or off" make all CLAIM_MARKS=maybe
if run typst compile --root . --features html --format html --input claim-marks=on manuscript/v_false.typ - &&
   grep -q 'class="prov-mark fails"' "$log"
then ok "a false claim gets a cross"; else bad "a false claim gets a cross"; fi

# 16. Units and descriptions on metrics
run make all
if [ "$(jq -r '.metrics.mean.unit + "|" + .metrics.n_days.unit' build/provenance.json)" = "a.u.|" ] &&
   [ -n "$(jq -r '.metrics.slope.description' build/provenance.json)" ]
then ok "manifest carries units and descriptions"; else bad "manifest carries units and descriptions"; fi
variant unitok 'Mean #metric("mean", unit: "a.u.").'
variant unitbad 'Mean #metric("mean", unit: "kg").'
variant unitnone 'Days #metric("n_days", unit: auto).'
expect_ok "a matching unit: passes" $GATE manuscript/v_unitok.typ
expect_fail "a wrong unit: does not compile" "is in 'a.u.', not 'kg'" $GATE manuscript/v_unitbad.typ
expect_fail "unit: auto on a metric without a unit does not compile" "has no unit" $GATE manuscript/v_unitnone.typ
if grep -q 'title="Mean of all readings' build/paper.html; then ok "HTML tooltips show descriptions"; else bad "HTML tooltips show descriptions"; fi
if [ "$(jq -r '.artifacts.fig1.step + " " + (.artifacts.fig1.inputs | join(","))' build/provenance.json)" = "plot:fig1 build/fig1.tsv,plots/fig1.gp" ] &&
   grep -q 'title="made by step plot:fig1 from build/fig1.tsv, plots/fig1.gp' build/paper.html
then ok "figure tooltips name the step and its inputs"; else bad "figure tooltips name the step and its inputs"; fi
if grep -q 'title="claim holds: range_gamma .* range_gamma = 7.21 a.u."' build/paper.html
then ok "claim tooltips show the values tested"; else bad "claim tooltips show the values tested"; fi
printf 'extra_n\t5\n' > extra_metrics.tsv
run $PUT -r -o build/extra.tsv -k extra -m text/tab-separated-values extra_metrics.tsv
run manifest -M build/extra.tsv build/extra.tsv
variant undesc '#allow-datasets("dataset", "extra") Extra #metric("extra_n").'
if run $GATE manuscript/v_undesc.typ && grep -q "without a description: extra_n" "$log"
then ok "verify notes cited metrics without a description"; else bad "verify notes cited metrics without a description"; fi
# A step whose output is its input makes a loop in the lineage. In a store from
# before v5 the lineage view follows it for ever, so the update must replace it.
within() {  # SECONDS CMD...: fail if CMD takes longer
  _left=$(($1 * 4)); shift
  "$@" & _pid=$!
  while kill -0 "$_pid" 2>/dev/null; do
    [ "$_left" -gt 0 ] || { kill "$_pid"; wait "$_pid" 2>/dev/null || true; return 1; }
    sleep 0.25; _left=$((_left - 1))
  done
  wait "$_pid"
}
run $PUT -o build/same.csv -s copy:dataset -i build/data.csv -- cat build/data.csv
expect_ok "a step that copies its input does not make the lineage endless" \
  within 20 sqlite3 -batch provenance.db "SELECT count(*) FROM v_roots;"
run sqlite3 provenance.db "DROP VIEW v_lineage; CREATE VIEW v_lineage AS
  WITH RECURSIVE up (node, ancestor, depth) AS (SELECT hash, hash, 0 FROM artifacts
    UNION SELECT up.node, e.src, up.depth + 1 FROM up JOIN edges e ON e.dst = up.ancestor)
  SELECT node, ancestor, min(depth) AS depth FROM up GROUP BY node, ancestor;"
run sqlite3 provenance.db "ALTER TABLE metrics DROP COLUMN unit; ALTER TABLE metrics DROP COLUMN description;
  ALTER TABLE metrics DROP COLUMN limits;
  UPDATE meta SET value = '2' WHERE key = 'schema_version';"
if run within 120 make all verify && [ "$(sqlite3 provenance.db "SELECT value FROM meta WHERE key = 'schema_version'")" = 5 ] &&
   [ "$(jq -r '.metrics.r_squared.limits' build/provenance.json)" = "[0,1]" ]
then ok "a schema v2 store is migrated to v5 (units, descriptions, limits, lineage)"; else bad "a schema v2 store is migrated to v5"; fi

# 17. Verified bibliography (fixture DOIs under the 10.5555 test prefix)
fixdoi="file://$work/tests/fixtures/doi"
[ -f manuscript/references.tsv ] || : > manuscript/references.tsv
cp manuscript/references.tsv refs.orig
cat tests/fixtures/references.tsv >> manuscript/references.tsv
expect_ok "make references snapshots DOI metadata" env MPDF_DOI_RESOLVER="$fixdoi" make references
expect_ok "the bibliography builds offline" make all
if jq -e '.ada2021.type == "article" and .ada2021.parent.title == "Journal of Test Fixtures"' build/references.yml >/dev/null
then ok "Crossref journal articles keep their journal"; else bad "Crossref journal articles keep their journal"; fi
variant bib 'See @ada2021 and @fixdata.
#import "mpdf.typ": verified-bibliography
#verified-bibliography()'
if run $GATE manuscript/v_bib.typ && grep -q "\([0-9]*\) reference(s) (\1 DOI-verified, 0 retracted)" "$log"
then ok "verified references pass and are counted"; else bad "verified references pass and are counted"; fi
variant plainbib 'See @ada2021.
#bibliography("/build/references.yml")'
expect_fail "a plain #bibliography is rejected" "not placed with #verified-bibliography" $GATE manuscript/v_plainbib.typ
cp tests/fixtures/extra.yml manuscript/extra.yml
variant extra 'See @ada2021 and @nodoi.
#import "mpdf.typ": verified-bibliography
#verified-bibliography(extra: "/manuscript/extra.yml")'
if run $GATE manuscript/v_extra.typ && grep -q "1 cited reference(s) not verified by DOI: nodoi" "$log"
then ok "unverified extra entries are counted"; else bad "unverified extra entries are counted"; fi
expect_fail "MPDF_UNVERIFIED_REFS=error fails on them" "not verified by DOI: nodoi" \
  env MPDF_UNVERIFIED_REFS=error $GATE manuscript/v_extra.typ
sed 's/	Ångström	2021$/	Lovelace	2021/' manuscript/references.tsv > refs.tmp && mv refs.tmp manuscript/references.tsv
expect_fail "a DOI whose first author differs fails the build" "lists 'Ångström' as first author" make all
sed 's/	Lovelace	2021$/	Ångström	2020/' manuscript/references.tsv > refs.tmp && mv refs.tmp manuscript/references.tsv
expect_fail "a DOI whose year differs fails the build" "gives 2021 for 10.5555/merklepdf.test.1, not 2020" make all
printf 'ghost\t10.5555/mpdf.no-such-doi\tGhost\t2024\n' >> manuscript/references.tsv
expect_fail "a DOI that does not resolve fails make references" "did not resolve" \
  env MPDF_DOI_RESOLVER="$fixdoi" make references
cp refs.orig manuscript/references.tsv
# Stronger reference checks: title fragments, update notices, uncited entries.
cat tests/fixtures/references.tsv >> manuscript/references.tsv
printf 'retro2018\t10.5555/merklepdf.test.3\tBabbage\t2018\tretracted test record\n' >> manuscript/references.tsv
if run env MPDF_DOI_RESOLVER="$fixdoi" make references &&
   grep -q "retro2018: 10.5555/merklepdf.test.3 has an update notice (retraction): 10.5555/merklepdf.notice.2" "$log" &&
   jq -e '.["10.5555/merklepdf.test.3"].updates | length == 2 and any(.[]; .type == "retraction")' manuscript/references.json >/dev/null &&
   jq -e '.["10.5555/merklepdf.test.1"].updates == []' manuscript/references.json >/dev/null
then ok "make references records retraction and correction notices"; else bad "make references records notices"; fi
expect_ok "a matching title fragment passes" make all
variant retro 'See @retro2018, @ada2021 and @fixdata.
#import "mpdf.typ": verified-bibliography
#verified-bibliography()'
expect_fail "citing a retracted work fails verify" \
  "reference retro2018 (10.5555/merklepdf.test.3) has been retracted: retraction notice 10.5555/merklepdf.notice.2 (2020-6-1)" \
  $GATE manuscript/v_retro.typ
if grep -q "note: reference retro2018 .* has an update notice (correction): 10.5555/merklepdf.notice.1" "$log"
then ok "a correction notice is noted"; else bad "a correction notice is noted"; fi
if run env MPDF_RETRACTED=warn $GATE manuscript/v_retro.typ && grep -q "WARN: reference retro2018" "$log" &&
   grep -q "1 retracted" "$log"
then ok "MPDF_RETRACTED=warn reports without failing"; else bad "MPDF_RETRACTED=warn"; fi
if run $GATE manuscript/v_bib.typ && grep -q "WARN: reference retro2018 is listed but never cited" "$log"
then ok "a listed but uncited reference warns"; else bad "a listed but uncited reference warns"; fi
sed 's/	retracted test record$/	an unrelated title/' manuscript/references.tsv > refs.tmp && mv refs.tmp manuscript/references.tsv
expect_fail "a title fragment the registry title lacks fails the build" \
  "registry title of 10.5555/merklepdf.test.3 is 'A retracted test record', which does not contain 'an unrelated title'" make all
jq '.["10.5555/merklepdf.test.1"] |= del(.updates)' manuscript/references.json > snap.tmp && mv snap.tmp manuscript/references.json
if run env MPDF_DOI_RESOLVER="$fixdoi" make references &&
   jq -e '.["10.5555/merklepdf.test.1"] | has("updates")' manuscript/references.json >/dev/null
then ok "entries saved before notices were recorded are re-fetched"; else bad "old snapshot entries are re-fetched"; fi
cp refs.orig manuscript/references.tsv

# 18. Known-answer tests
expect_ok "make kat passes" make kat
if jq -e '.failures == 0 and (.covered | index("slope_alpha")) and (.covered | index("sd"))' build/kat.json >/dev/null
then ok "the report lists the metrics covered"; else bad "the report lists the metrics covered"; fi
cp queries/summary_stats.sql .sql.orig
sed 's|sxx / (n - 1)               AS var|sxx / n                     AS var|' .sql.orig > queries/summary_stats.sql
if ! run make kat && grep -q "FAIL line: known sd" "$log" && grep -q "FAIL sample-data: oracle sd" "$log"
then ok "a wrong SD formula fails the hand answers and the oracle"; else bad "a wrong SD formula"; fi
cp .sql.orig queries/summary_stats.sql
cp kat/line/metrics.tsv .kat.orig
sed 's|^slope	2/3$|slope	3/4|' .kat.orig > kat/line/metrics.tsv
expect_fail "a wrong expected value fails" "FAIL line: known slope: expected 3/4" make kat
sed 's|^slope	2/3$|slope	2/0|' .kat.orig > kat/line/metrics.tsv
expect_fail "an infinite expected value fails" "FAIL line: known slope: expected 2/0, got" make kat
cp .kat.orig kat/line/metrics.tsv
cp kat/oracle.awk .oracle.orig
echo 'BEGIN { exit 1 }' > kat/oracle.awk
expect_fail "an oracle that stops with an error fails" "FAIL line: oracle -: expected succeeds, got failed" make kat
cp .oracle.orig kat/oracle.awk
cp queries/fig1_summary.sql .fig.orig
sed "s|sensor = 'beta'  THEN|sensor = 'gamma' THEN|" .fig.orig > queries/fig1_summary.sql
expect_fail "a scrambled column fails the file check" "FAIL line: file fig1.tsv@2:3" make kat
cp .fig.orig queries/fig1_summary.sql
expect_ok "fixed again" make kat
jq '.covered -= ["mean"]' build/kat.json > kat-gap.json
if run env KAT_REPORT=kat-gap.json $GATE && grep -q "not checked by a known-answer test: mean" "$log"
then ok "verify notes a cited metric without a known-answer test"; else bad "verify notes uncovered metrics"; fi
expect_fail "MPDF_KAT=error fails on it" "not checked by a known-answer test: mean" \
  env KAT_REPORT=kat-gap.json MPDF_KAT=error $GATE
jq '.failures = 1' build/kat.json > kat-failed.json
expect_fail "verify fails on a report with failed checks" "known-answer check(s) failed" \
  env KAT_REPORT=kat-failed.json $GATE

# 19. Results lock
if run make all verify && grep -q "results match manuscript/paper.lock" "$log"
then ok "make verify matches the results lock"; else bad "make verify matches the results lock"; fi
mv manuscript/paper.lock .lock.saved
expect_fail "make verify requires a results lock" "no results lock at manuscript/paper.lock" make verify
if run $GATE && grep -q "note: no results lock" "$log"
then ok "the gate alone only notes a missing lock"; else bad "missing lock note"; fi
mv .lock.saved manuscript/paper.lock
sed "s|SELECT 'mean',       printf('%.2f', mx)|SELECT 'mean',       printf('%.3f', mx)|" .sql.orig > queries/summary_stats.sql
run make all
expect_fail "a changed value fails with a precise diff" "results lock: changed: metric mean: 14.79 a.u. -> 14.792 a.u." make verify
if run env MPDF_LOCK=warn make verify && grep -q "WARN: results lock: changed" "$log"
then ok "MPDF_LOCK=warn reports without failing"; else bad "MPDF_LOCK=warn"; fi
if run make accept && grep -q "accepted: changed: metric mean" "$log" && grep -q "mean	14.792 a.u." manuscript/paper.lock
then ok "make accept records the change"; else bad "make accept records the change"; fi
expect_ok "and verify passes again" make verify
cp .sql.orig queries/summary_stats.sql
run make all
run make accept
expect_fail "accept refuses a paper that fails verify" "not updated: fix the problems above first" \
  env MPDF_LOCK=update $GATE manuscript/v_false.typ
if [ ! -f manuscript/v_false.lock ]; then ok "and writes no lock"; else bad "and writes no lock"; fi
# Typst writes long text with formatting or an apostrophe over several lines.
variant longlit "At most #literal(reason: \"quoted\")[the maker's stated limit of 5 units, _not_ measured here]."
if run env MPDF_LOCK=update $GATE manuscript/v_longlit.typ &&
   run env MPDF_LOCK=require $GATE manuscript/v_longlit.typ
then ok "a long formatted #literal[] matches its lock"; else bad "a long formatted #literal[] matches its lock"; fi

# 20. Wider prose lint
variant numword 'Readings came from twelve sites.'
variant compare 'Beta drifts faster than alpha.'
variant claimed '#claim("slope_alpha > slope_beta")[Alpha drifts faster than beta].'
variant litword 'The #literal(reason: "a name")[twelve] apostles. One sensor is enough.'
variant words 'We used #metric("n_sensors", words: true) sensors. #metric("n_sensors", words: "cap") sensors drift.'
variant wordsbad 'Mean #metric("mean", words: true).'
expect_fail "a number word fails the lint" "number word on page .*: twelve" $GATE manuscript/v_numword.typ
expect_fail "a comparison outside a claim fails the lint" "comparison not backed by a claim on page .*: faster" \
  $GATE manuscript/v_compare.typ
expect_ok "a comparison inside a claim passes" $GATE manuscript/v_claimed.typ
expect_ok "#literal[] exempts a number word; 'one' is not flagged" $GATE manuscript/v_litword.typ
if run $GATE manuscript/v_words.typ &&
   typst compile --root . --features html --format html manuscript/v_words.typ v_words.html 2>/dev/null &&
   grep -q '>three</span> sensors' v_words.html && grep -q '>Three</span> sensors drift' v_words.html
then ok "#metric(words:) writes an integer as a word"; else bad "#metric(words:) writes an integer as a word"; fi
expect_fail "words: on a decimal does not compile" "cannot be written as a word" $GATE manuscript/v_wordsbad.typ

# 21. verify --json
if $GATE --json manuscript/paper.typ > ok.json 2> "$log" &&
   jq -e '.ok and .summary.citations > 0 and all(.findings[]; .severity != "error") and .summary.lint.number_words == 0' ok.json >/dev/null &&
   grep -q "verify: OK" "$log"
then ok "--json reports success on stdout, the summary line on stderr"; else bad "--json success report"; fi
if run make verify && jq -e '.ok and .summary.lock.status == "match"' build/verify.json >/dev/null
then ok "make verify writes build/verify.json"; else bad "make verify writes build/verify.json"; fi
jcheck() {  # DESCRIPTION DOC JQ-TEST: verify --json DOC fails and the report passes JQ-TEST
  if ! $GATE --json "$2" > f.json 2> "$log" && jq -e "$3" f.json >/dev/null
  then ok "$1"; else jq . f.json > "$log" 2>&1 || true; bad "$1"; fi
}
jcheck "--json: a bare number with its page" manuscript/v_prose.typ \
  '(.ok | not) and any(.findings[]; .check == "lint-number" and .key == "14.79" and (.page | type) == "number")'
jcheck "--json: a false claim with expected and actual" manuscript/v_false.typ \
  'any(.findings[]; .check == "claim" and .expected == "holds" and (.actual | test("slope_alpha=")))'
jcheck "--json: a compile error at its call site" manuscript/v_unitbad.typ \
  'any(.findings[]; .check == "compile" and (.key | test("^manuscript/v_unitbad.typ:[0-9]+:[0-9]+$")) and (.message | test("not .kg.")))'
sed 's/^metric	mean	14.79 a.u.$/metric	mean	14.80 a.u./' manuscript/paper.lock > alt.lock
if ! MPDF_LOCK_FILE=alt.lock $GATE --json manuscript/paper.typ > f.json 2>/dev/null &&
   jq -e 'any(.findings[]; .check == "lock" and .key == "metric mean" and .expected == "14.80 a.u." and .actual == "14.79 a.u.")' f.json >/dev/null
then ok "--json: a lock change with old and new values"; else bad "--json: a lock change"; fi

# 22. Checkable Methods statements
# shellcheck disable=SC2016 # backticks are Typst raw markup, not a command
variant path 'Computed in `queries/sensor_stats.sql` and drawn by fig2.gp.'
variant wrongby 'Slope from #computed-by("slope", "queries/sensor_stats.sql").'
variant nofile 'Data from #source("queries/nope.sql").'
variant notup 'Data from #source("tests/fixtures/alt_readings.csv").'
variant methok 'See #source("queries/sensor_stats.sql") and #computed-by(("mean", "fig1_data"), "build/data.csv").'
expect_fail "a file path in the prose fails the lint" "file path not checked on page .*: queries/sensor_stats.sql" \
  $GATE manuscript/v_path.typ
if grep -q "file path not checked on page .*: fig2.gp" "$log"; then ok "... in plain text too"; else bad "plain-text path lint"; fi
expect_fail "#computed-by with a file the step did not use does not compile" \
  "'slope' was not computed by queries/sensor_stats.sql: its step query:summary_stats used build/data.csv, queries/summary_stats.sql" \
  $GATE manuscript/v_wrongby.typ
expect_fail "#source of a missing file does not compile" "file not found" $GATE manuscript/v_nofile.typ
# Section 13 built byte-identical outputs from this file; only the current build counts.
expect_fail "#source of a file outside the current build fails" "alt_readings.csv (#[0-9a-f]*) is not upstream" \
  $GATE manuscript/v_notup.typ
expect_ok "#source and #computed-by (several keys) pass when true" $GATE manuscript/v_methok.typ
cp plots/fig2.gp fig2.gp.orig
echo '# edited after the build' >> plots/fig2.gp
jcheck "an edited script is a stale Methods statement" manuscript/paper.typ \
  'any(.findings[]; .check == "method-stale" and .key == "fig2 plots/fig2.gp" and .expected != .actual)'
if jq -e 'any(.findings[]; .check == "lock" and .key == "source plots/fig2.gp")' f.json >/dev/null
then ok "... and the results lock shows the file changed"; else bad "lock records Methods files"; fi
cp fig2.gp.orig plots/fig2.gp
if run $GATE --json=m.json manuscript/paper.typ &&
   jq -e '.summary.methods.computed_by > 0 and .summary.methods.sources > 0 and .summary.lint.file_paths == 0' m.json >/dev/null &&
   grep -q "^source	queries/summary_stats.sql	sha256:" manuscript/paper.lock
then ok "the paper's Methods statements verify and are locked"; else bad "paper Methods statements"; fi

# 23. Data and value contracts
rm -f build/.runner  # what the checks last passed on
if run make all && grep -q "meets data/sample_readings.schema (126 rows, 3 columns)" "$log"
then ok "the dataset is checked against its schema before it is registered"; else bad "dataset checked against its schema"; fi
before=$(sqlite3 provenance.db "SELECT hex(hash) FROM refs WHERE name = 'build/data.csv'")
{ cat data/sample_readings.csv; printf 'delta,15,140.5\n'; } > bad_readings.csv
cp data/sample_readings.schema bad_readings.schema
expect_fail "data that breaks its contract fails the build" "line 128: sensor = 'delta' is not one of alpha, beta, gamma" \
  make all DATA=bad_readings.csv
if grep -q "the dataset has 127 rows; the schema expects 126" "$log" && grep -q "line 128: day = 15 is outside 1..14" "$log" &&
   grep -q "line 128: value = 140.5 is outside 0..100" "$log" &&
   [ "$(sqlite3 provenance.db "SELECT hex(hash) FROM refs WHERE name = 'build/data.csv'")" = "$before" ]
then ok "... with every problem and its line, and nothing is registered"; else bad "contract problems listed, nothing registered"; fi
sed '1s/value/reading/' data/sample_readings.csv > hdr_readings.csv
cp data/sample_readings.schema hdr_readings.schema
expect_fail "a header that differs from the schema fails" "the header is sensor,day,reading; hdr_readings.schema expects sensor,day,value" \
  make all DATA=hdr_readings.csv
{ sed 's/^rows .*/rows    100..200/' data/sample_readings.schema; } > range.schema
expect_ok "a row-count range passes" $CHECK_DATA range.schema data/sample_readings.csv
{ cat data/sample_readings.schema; printf 'unique sensor day\n'; } > uniq.schema
expect_fail "a unique key with duplicates fails" "lines 2, 3, 4: duplicate (sensor, day) = ('alpha', '1')" \
  $CHECK_DATA uniq.schema data/sample_readings.csv
# SQLite's import drops extra fields: "3,14" with a decimal comma would be read as 3.
sed '3s/\.[0-9]*$/,14/' data/sample_readings.csv > uneven.csv
expect_fail "a row with an extra field fails" "uneven.csv: line 3: has 4 fields; the header has 3" \
  $CHECK_DATA data/sample_readings.schema uneven.csv
sed '3s/,[^,]*$//' data/sample_readings.csv > uneven.csv
expect_fail "a row with a missing field fails" "uneven.csv: line 3: has 2 fields; the header has 3" \
  $CHECK_DATA data/sample_readings.schema uneven.csv
# A quote that is never closed takes the rows after it into one value.
printf 's,v\n1,a\n2,"b\n3,c\n' > quote.csv
printf 's integer\nv text\n' > quote.schema
expect_fail "an unclosed quote fails" "quote.csv: line 3: has a quote that is never closed" $CHECK_DATA quote.schema quote.csv
sed 's/^day .*/day integer 1..x/' data/sample_readings.schema > badrange.schema
expect_fail "a malformed schema is rejected" "malformed range '1..x'" $CHECK_DATA badrange.schema data/sample_readings.csv
run make all
printf 'extra_r\t1.4\t-\tA ratio that must lie in [0, 1]\t[0,1]\n' > lim_metrics.tsv
run $PUT -r -o build/lim.tsv -k lim -m text/tab-separated-values lim_metrics.tsv
run manifest -M build/lim.tsv build/lim.tsv
jcheck "a metric outside its declared limits fails verify, cited or not" manuscript/paper.typ \
  'any(.findings[]; .check == "metric-limit" and .key == "extra_r" and .expected == "[0,1]" and .actual == "1.4")'
printf 'extra_r\t0.4\t-\tA ratio\t[0,x]\n' > lim_metrics.tsv
run $PUT -r -o build/lim.tsv -k lim -m text/tab-separated-values lim_metrics.tsv
expect_fail "malformed limits are rejected when the manifest is built" "metric 'extra_r' has malformed limits: \[0,x\]" \
  manifest -M build/lim.tsv build/lim.tsv
if run make verify && jq -e '.summary.metric_limits == 9' build/verify.json >/dev/null
then ok "the paper's metrics meet their limits"; else bad "the paper's metrics meet their limits"; fi

# 24. Output hygiene
variant hwarn '#text(font: "NoSuchFont")[odd]'
variant hunref '#verified-fig("fig1", [Again.], alt: "Daily means.")'
variant horphan '#verified-fig("fig1", [Again.], alt: "Daily means.") <fig:again>'
variant hnoalt 'See @fig:again. #verified-fig("fig1", [Again.]) <fig:again>'
variant hok 'See @fig:again. #verified-fig("fig1", [Again.], alt: "Daily means.") <fig:again>'
expect_fail "a Typst warning fails verify" "Typst warning at manuscript/v_hwarn.typ:[0-9]*:[0-9]*: unknown font family: nosuchfont" \
  $GATE manuscript/v_hwarn.typ
expect_fail "an unlabelled figure fails" "image figure 3 on page [0-9]* has no label and is never referenced" \
  $GATE manuscript/v_hunref.typ
expect_fail "a labelled figure the text never references fails" "image figure 3 <fig:again> on page [0-9]* is never referenced" \
  $GATE manuscript/v_horphan.typ
expect_fail "an image without alt text fails" "image 'fig1' on page [0-9]* has no alt text" \
  $GATE manuscript/v_hnoalt.typ
expect_ok "a referenced figure with alt text passes" $GATE manuscript/v_hok.typ
if run env MPDF_HYGIENE=warn $GATE manuscript/v_hnoalt.typ && grep -q "WARN: image 'fig1'" "$log"
then ok "MPDF_HYGIENE=warn reports without failing"; else bad "MPDF_HYGIENE=warn"; fi
expect_fail "a PDF with a font that is not embedded fails" "1 font(s) not embedded: Helvetica" \
  env MPDF_PDF=tests/fixtures/unembedded.pdf $GATE manuscript/paper.typ
if run make verify && jq -e '.summary.hygiene | .typst_warnings == 0 and .unreferenced_figures == 0 and .images_without_alt == 0 and .pdf_fonts > 0 and .unembedded_fonts == 0' build/verify.json >/dev/null
then ok "the paper is clean: no warnings, every figure referenced and described, fonts embedded"; else bad "paper hygiene"; fi

# 25. Feedback loop for agents: every finding is a complete record, and
#     build-time failures reach build/verify.json too.
complete='all(.findings[]; (.severity | IN("error", "warning", "note")) and (.check | length > 0)
  and (.message | length > 0) and (.hint | length > 0))'
# shellcheck disable=SC2016 # backticks are Typst raw markup, not a command
variant many 'The mean was 14.79 over twelve days, faster than `queries/x.sql`.
#claim("slope_alpha > slope_gamma")[alpha drifts fastest].
#verified-fig("fig1", [Again.])'
$GATE --json manuscript/v_many.typ > f.json 2>/dev/null || true
if jq -e "(.ok | not) and $complete and (.findings | length) >= 6" f.json >/dev/null &&
   jq -e 'all(.findings[] | select(.check | test("^(lint-|claim|figure-)")); (.page | type) == "number")' f.json >/dev/null &&
   jq -e 'any(.findings[]; .check == "claim" and .expected == "holds" and (.page | type) == "number")' f.json >/dev/null &&
   jq -e 'any(.findings[]; .check == "lint-number" and (.hint | test("#metric")))' f.json >/dev/null
then ok "each finding has check, key, page, expected/actual where they apply, and a hint"
else jq . f.json > "$log" 2>&1 || true; bad "complete finding records"; fi
variant unknownkey '#metric("nope")'
jcheck "an unknown metric names the known keys" manuscript/v_unknownkey.typ \
  'any(.findings[]; .check == "compile" and (.message | test("known: .*n_sensors")) and (.detail | test("\n")))'
if ! run make verify DATA=bad_readings.csv &&
   jq -e "(.ok | not) and $complete and .summary.build.ok == false" build/verify.json >/dev/null &&
   jq -e 'any(.findings[]; .check == "data-contract" and .key == "bad_readings.csv:128" and .expected == "one of alpha, beta, gamma" and .actual == "delta")' build/verify.json >/dev/null
then ok "make verify reports a dataset that breaks its contract, keyed by CSV line"; else bad "data contract in build/verify.json"; fi
cp queries/sensor_stats.sql .ss.orig
printf 'SELEKT nonsense;\n' >> queries/sensor_stats.sql
if ! run make verify &&
   jq -e 'any(.findings[]; .check == "step" and .key == "query:sensor_stats" and (.detail | test("syntax error")))' build/verify.json >/dev/null
then ok "make verify reports a failing step with its error output"; else bad "failing step in build/verify.json"; fi
cp .ss.orig queries/sensor_stats.sql
cp manuscript/references.tsv refs.orig
sed 's/	Sandve	2013	/	Sandve	2014	/' refs.orig > manuscript/references.tsv
if ! run make verify &&
   jq -e 'any(.findings[]; .check == "reference-list" and (.key | test("^manuscript/references.tsv:[0-9]+$")) and .expected == "2013" and .actual == "2014")' build/verify.json >/dev/null
then ok "make verify reports a reference that does not match the registry"; else bad "reference list in build/verify.json"; fi
cp refs.orig manuscript/references.tsv
cat >> mpdf.toml <<'TOML'

[step."query:lim"]
run = ["cat", "lim_metrics.tsv"]
inputs = ["lim_metrics.tsv"]
out = { path = "build/lim.tsv", key = "lim", type = "text/tab-separated-values", metrics = true }
TOML
if ! run make verify &&
   jq -e 'any(.findings[]; .check == "metric-limit" and .key == "extra_r" and .actual == "[0,x]")' build/verify.json >/dev/null &&
   jq -e '[.findings[] | select(.severity == "error")] | length == 1' build/verify.json >/dev/null
then ok "make verify reports malformed limits once, keyed by metric"; else bad "malformed limits in build/verify.json"; fi
cp .mpdf.orig mpdf.toml
if run make verify && jq -e '.ok and all(.findings[]; .severity != "error")' build/verify.json >/dev/null && [ -z "$(ls build/findings 2>/dev/null)" ]
then ok "a clean run leaves no build findings"; else bad "clean run after build failures"; fi

# 26. Unknown keys: the error names the key, the closest known key and all
#     known keys, and the finding carries them as actual / expected / hint.
ukey() {  # NAME TEXT ACTUAL NEAR: the variant fails with a suggestion
  variant "$1" "$2"
  jcheck "unknown key ($1): '$3' -> '$4'" "manuscript/v_$1.typ" \
    "any(.findings[]; .severity == \"error\" and .actual == \"$3\" and (.expected | startswith(\"one of: \"))
      and (.hint | contains(\"replace '$3' with '$4'\")) and (.message | contains(\"did you mean '$4'?\")))"
}
ukey ukmetric '#metric("slope_alfa")' slope_alfa slope_alpha
ukey ukfig '#verified-fig("fig3", [Again.], alt: "Again.")' fig3 fig1
ukey ukcomp 'See #computed-by("sumary_stats", "queries/summary_stats.sql").' sumary_stats summary_stats
ukey ukfield '#metric("mean", field: "valeu")' valeu value
ukey ukclaim '#claim("slope_alfa > 0 and slope_beta > 0")[both rise]' slope_alfa slope_alpha
ukey ukcite 'See @wilkinson2061.' wilkinson2061 wilkinson2016
ukey uklabel 'See @fig:trnd.' fig:trnd fig:trend
ukey ukdata '#allow-datasets("datset")' datset dataset
variant ukfar '#metric("zzzzzzzz")'
jcheck "an unknown key with no close match lists the known keys only" manuscript/v_ukfar.typ \
  'any(.findings[]; .actual == "zzzzzzzz" and (.expected | contains("slope_alpha")) and (.message | contains("did you mean") | not))'
cp manuscript/paper.typ .paper.orig
sed 's/#metric("slope_gamma", unit: "a.u.\/day")/#metric("slope_gama", unit: "a.u.\/day")/' .paper.orig > manuscript/paper.typ
if ! run make verify &&
   jq -e 'any(.findings[]; .check == "compile" and (.key | test("^manuscript/paper.typ:[0-9]+:[0-9]+$")) and .actual == "slope_gama"
     and (.hint | contains("with '\''slope_gamma'\''")))' build/verify.json >/dev/null &&
   jq -e 'all(.findings[]; .check != "step")' build/verify.json >/dev/null
then ok "make verify reports an unknown key in the paper at its line, with the fix"; else bad "unknown key through make verify"; fi
cp .paper.orig manuscript/paper.typ
expect_ok "and passes again once it is fixed" make verify

# 27. A faster loop: one document evaluation shared with the parallel build,
#     serial and parallel builds agree, and the draft.
run $GATE --eval-only --facts=build/f1.json manuscript/paper.typ
if [ -f build/f1.json ] && [ -f build/f1.json.err ] && [ "$(cat build/f1.json.rc)" = 0 ] &&
   run $GATE --json=build/plain.json manuscript/paper.typ &&
   run $GATE --json=build/reuse.json --facts=build/f1.json manuscript/paper.typ &&
   cmp -s build/plain.json build/reuse.json
then ok "--facts reuses an evaluation from --eval-only and reports the same"; else bad "--eval-only / --facts"; fi
variant ffail '#metric("slope_alfa")'
run $GATE --eval-only --facts=build/f2.json manuscript/v_ffail.typ
if [ "$(cat build/f2.json.rc)" != 0 ] &&
   ! run $GATE --json=build/f2r.json --facts=build/f2.json manuscript/v_ffail.typ &&
   jq -e 'any(.findings[]; .check == "compile" and .actual == "slope_alfa")' build/f2r.json >/dev/null
then ok "--eval-only records a failed evaluation; --facts reports it as a compile finding"; else bad "failed evaluation via --facts"; fi
# A toolchain whose typst counts the evaluations.
count=$work/.count; mkdir -p "$count/bin"
[ ! -d .toolchain/fonts ] || ln -s "$work/.toolchain/fonts" "$count/fonts"
for t in typst gnuplot; do
  real=$(PATH=$work/.toolchain/bin:$PATH command -v $t)
  printf '#!/bin/sh\n[ "$1" != eval ] || echo eval >> "%s/evals"\nexec "%s" "$@"\n' "$count" "$real" > "$count/bin/$t"
  chmod +x "$count/bin/$t"
done
if run env TOOLCHAIN="$count" make verify && [ "$(grep -c . "$count/evals")" = 1 ] && [ -f build/facts.json ]
then ok "make verify evaluates the paper in the parallel build and reuses it"; else bad "make verify with build/facts.json"; fi
echo '{"refs": []}' > build/facts.json; echo 0 > build/facts.json.rc; : > build/facts.json.err
cp queries/sensor_stats.sql .ss.orig
printf 'SELEKT nonsense;\n' >> queries/sensor_stats.sql
if ! run make verify && [ ! -f build/facts.json ] &&
   jq -e 'all(.findings[]; .check != "setup")' build/verify.json >/dev/null
then ok "a failed build never reuses an old evaluation"; else bad "stale build/facts.json after a failed build"; fi
cp .ss.orig queries/sensor_stats.sql
expect_ok "and the next build is clean" make verify

# The draft, which is marked and outside the store.
run make -n preview
if grep -q 'mpdf watch\|mpdf-e2e watch' "$log"; then ok "make preview runs mpdf watch"; else bad "make -n preview"; fi
rm -rf build/preview
"$MPDF_RS" watch --no-serve > "$work/.preview.log" 2>&1 &
ppid=$!
seen() { i=0; while ! grep -q "$1" build/preview/paper.html 2>/dev/null && [ "$i" -lt 120 ]; do sleep 0.25; i=$((i + 1)); done; grep -q "$1" build/preview/paper.html 2>/dev/null; }
seen 'class="prov-preview"' && p1=1 || p1=''
cp manuscript/paper.typ .paper.orig
printf '\nA sentence added while the preview runs.\n' >> manuscript/paper.typ
seen 'added while the preview runs' && p2=1 || p2=''
kill "$ppid" 2>/dev/null || true
wait "$ppid" 2>/dev/null || true
cp .paper.orig manuscript/paper.typ
if [ -n "$p1" ] && [ -n "$p2" ]; then ok "the draft is marked unverified and follows a save"
else cp "$work/.preview.log" "$log"; bad "the draft (marked: ${p1:-no}, updated: ${p2:-no})"; fi
if ! grep -q 'class="prov-preview"' build/paper.html && [ -z "$(sql "SELECT 1 FROM refs WHERE name LIKE 'build/preview/%' LIMIT 1;")" ]
then ok "the verified paper has no preview marker; the store has no preview"; else bad "preview leaked into the build"; fi

# Serial and parallel builds give the same bytes.
run make verify
hashes > "$work/.hpar"
run make distclean
expect_ok "a serial build (JOBS=1) from scratch" make JOBS=1 all
hashes > "$work/.hser"
if cmp -s "$work/.hpar" "$work/.hser"; then ok "serial and parallel builds are identical"
else diff "$work/.hpar" "$work/.hser" > "$log" 2>&1; bad "serial and parallel builds differ"; fi

# A step reads the raw file before it is registered: it must still count as data.
run make distclean
run $PUT -o build/early.txt -s early:count -i data/sample_readings.csv -- wc -l data/sample_readings.csv
expect_ok "a dataset that a step read before it was registered still counts as data" make verify

# 28. bin/audit, which shares no code with the build
run make verify
hashes > "$work/.haud"
expect_ok "make audit accepts the project" make audit
run make crate
expect_ok "bin/audit accepts the crate" bin/audit dist/crate
expect_ok "... with the crate as the current folder" sh -c 'cd dist/crate && ../../bin/audit'
rm -rf "$work/.aud"; cp -R dist/crate "$work/.aud"
sqlite3 "$work/.aud/provenance.db" "UPDATE executions SET command = 'gnuplot other.gp' WHERE step = 'plot:fig1';"
expect_fail "bin/audit finds an edited command in a crate" "text of step plot:fig1 differ in their command" bin/audit "$work/.aud"
rm -rf "$work/.aud"; cp -R dist/crate "$work/.aud"
# The files of a crate are read-only, for everyone but root.
rm -f "$work/.aud/paper.html"
sed 's/14\.79/14.97/' dist/crate/paper.html > "$work/.aud/paper.html"
expect_fail "bin/audit finds an edited paper in a crate" "stored copy of build/paper.html is damaged" bin/audit "$work/.aud"
rm -rf "$work/.aud"
printf '\n' >> plots/fig2.gp
expect_fail "bin/audit finds a script edited since the build" "plots/fig2.gp has changed since the papers were built" bin/audit
sed '$d' plots/fig2.gp > .fig2.gp && cat .fig2.gp > plots/fig2.gp && rm .fig2.gp
expect_ok "... and accepts it when the edit is undone" bin/audit
hashes > "$work/.haud2"
if cmp -s "$work/.haud" "$work/.haud2"; then ok "bin/audit changes nothing"; else bad "bin/audit changed the project"; fi
expect_fail "bin/audit refuses other folders" "neither a project" bin/audit tests

# 29. The Makefile
expect_fail "make names the command that builds a missing program" "cargo build --release" make MPDF_RS=/none/mpdf
expect_fail "ENGINE=sh is refused" "ENGINE=sh and GATE=sh are gone" make ENGINE=sh
expect_fail "GATE=sh is refused" "ENGINE=sh and GATE=sh are gone" make verify GATE=sh
: > plots/old.mk
expect_fail "a leftover .mk file is not ignored" "plots/old.mk: steps are described in mpdf.toml" make
rm plots/old.mk
expect_ok "and make works again" make

# 30. A project from before the program was called mpdf
expect_fail "a setting with its old name is not ignored" "PROV_LOCK is now called MPDF_LOCK" env PROV_LOCK=off "$MPDF_RS" verify
mv mpdf.toml prov.toml
expect_fail "prov.toml is not overlooked" "prov.toml is now called mpdf.toml" "$MPDF_RS" build
mv prov.toml mpdf.toml

echo "mpdf e2e: $pass passed, $failn failed"
[ "$failn" -eq 0 ]
