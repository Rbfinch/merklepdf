# Provenance PDF (`prov-pdf`)

A small reproducibility engine for scientific publishing. It compiles a Typst
manuscript into a **deterministic PDF and HTML5** pair. Every number and
figure in the manuscript is bound to a content hash in a provenance DAG
stored in SQLite, and the build **fails** when a citation is stale, comes
from a failed step, is corrupted, or traces back to a different dataset.

The pipeline is POSIX `sh`, a Makefile, `sqlite3`, `jq`, `gnuplot` and
`typst`. There are no Python or Node toolchains and no daemons.

[DESIGN.md](DESIGN.md) explains how it works, with a diagram.
[ROADMAP.md](ROADMAP.md) lists the current limitations and what is planned.

```sh
make doctor        # check tools, fonts and the store's hash algorithm
make               # data -> TSV -> SVG -> manifest -> build/paper.pdf + build/paper.html
make verify        # consistency gate on the manuscript's <prov-ref> citations
make preview       # live draft view while you write (typst watch; PREVIEW=html)
make watch         # rebuild + verify on every save (entr)
make watch-paper   # the same, watching only the manuscript
make crate         # RO-Crate 1.1 package in dist/crate/
make audit         # check the record with a separate, small script
make references    # snapshot DOI metadata for manuscript/references.tsv (network)
make references-refresh  # re-fetch every DOI (new retractions, corrections)
make test          # end-to-end tests (determinism, drift, corruption, ...)
make kat           # known-answer tests of the analysis steps (verify runs them)
make accept        # record the paper's current results in manuscript/paper.lock
make toolchain-check  # compare typst/gnuplot/fonts with toolchain.lock
make distclean     # remove build/, dist/, .cas/ and provenance.db
```

## Requirements

| Tool | Tested | Install |
|---|---|---|
| sqlite3 ≥ 3.38 (JSON functions, `.import --csv`) | 3.45.1 | `apt install sqlite3` / `apk add sqlite` / preinstalled on macOS |
| jq | 1.7 | `apt install jq` / `apk add jq` / `brew install jq` |
| gnuplot (svg terminal) | 6.0.0 | `apt install gnuplot-nox` / `apk add gnuplot` / `brew install gnuplot` |
| typst | 0.15.1 | <https://github.com/typst/typst/releases> / `brew install typst` |
| GNU make ≥ 3.81 | 4.3 | macOS `/usr/bin/make` works |
| DejaVu Sans fonts | | `fonts-dejavu-core` / `font-dejavu` / `brew install --cask font-dejavu` |
| b3sum (optional) | 1.2.0 | `apt/apk/brew install b3sum` |
| entr (only for `watch`) | 5.5 | `apt/apk/brew install entr` |
| pdffonts (optional, font check) | 24.02 | `apt/apk install poppler-utils`, `brew install poppler` |
| curl (only for `make references`) | 8.5 | `apt/apk/brew install curl` |

The tests pass with dash as `/bin/sh` and with BusyBox userland tools
(`mktemp`, `ln`, `sed`, `awk`, `sha256sum`, ...).

### Pinned toolchain (byte-identical output across machines)

Distro packages are fine for building, but two machines produce identical
bytes only with the **same typst binary, the same gnuplot version and the
same font files**. Typst embeds font subsets in the PDF. The font version
alone is not enough: Debian's DejaVu "2.37" package is rebuilt from source
and its `DejaVuSans.ttf` differs from the upstream 2.37 release, which
changes the PDF.

`toolchain.lock` pins all three:

- **typst 0.15.1**: official static binaries, one sha256 per platform.
- **gnuplot 6.0.0**: source tarball.
- **DejaVu 2.37**: upstream release archive, plus the hash of `DejaVuSans.ttf`.

`bin/toolchain` turns the lock into an install script for your platform. It
prints the script and runs nothing:

```sh
bin/toolchain install-commands                         # detect this machine
bin/toolchain install-commands --os alpine --arch aarch64
bin/toolchain install-commands --os macos              # Apple Silicon or Intel (auto)
bin/toolchain install-commands | sh                    # review first, then run
make toolchain-check                                   # compare what make will use with the lock
```

| `--os` | System packages via | typst | gnuplot | fonts |
|---|---|---|---|---|
| `debian` (also Ubuntu) | `apt-get` | static musl binary | source build | upstream TTFs |
| `alpine` | `apk` | static musl binary | source build | upstream TTFs |
| `macos` (needs Homebrew + Xcode CLT) | `brew` | Apple Darwin binary | source build | upstream TTFs |

The script checks every download against `toolchain.lock`, needs no root
except for the package-manager step (`--no-packages` skips that step), and
installs into `.toolchain/` (`--prefix` changes this). Installation takes
under a minute. gnuplot is built with only its built-in terminals, because
the SVG terminal needs no libraries.

When `.toolchain/` exists, the Makefile uses its `typst`, `gnuplot` and
fonts in place of the system ones. Each typst step records the typst
version and a `cksum` of the font file as parameters, so a toolchain change
shows up as a new action in `provenance.db`.

## How it works

```
data/*.csv ──(cas-put -r)──▶ dataset root
     │
     ├─ queries/fig1_summary.sql ──▶ build/fig1.tsv ── plots/fig1.gp ──▶ build/fig1.svg ─┐
     ├─ plots/fig2.gp ({out}) ──────────────────────────────────────────▶ build/fig2.svg ─┤
     └─ queries/summary_stats.sql ─▶ build/summary_stats.tsv (METRICS) ──────────────────┤
                                                                                         ▼
                              bin/emit-manifest ──▶ build/provenance.json ──▶ typst ──▶ paper.pdf / paper.html
                                                                                         │
                                                                bin/verify-manuscript ◀──┘ (<prov-ref> markers)
```

* **`bin/cas-put`** runs one step. It hashes every declared input, then derives
  `action_hash = H(step, argv, outputs, input hashes, params)`. It runs the
  command, capturing stdout or the files written through `{out}`/`{outN}`.
  Each output is stored read-only (`chmod 444`) at `.cas/objects/<2 hex>/<hash>`,
  and its working path in `build/` becomes a relative symlink to that object.
  Finally it records the execution, edges, params and refs in a single SQLite
  transaction. An action that already succeeded is relinked from the CAS
  without running again. A failed command, or one that leaves an output
  unwritten, is recorded with its exit code and publishes nothing.
* **`schema/init.sql`** defines the store (`provenance.db`, WAL mode, `WITHOUT
  ROWID` tables keyed by 32-byte BLOB hashes): `artifacts`, `executions`,
  `edges` (`in`: artifact→execution, `out`: execution→artifact), `params`,
  `refs`, `metrics` (schema v5, checked when the store is opened), plus the recursive views `v_lineage`, `v_roots` and
  `v_upstream_exec`.
* **Hash algorithm**: chosen once per store and pinned in `meta.hash_algo`.
  The default is BLAKE3 when `b3sum` is installed and SHA-256 otherwise
  (`sha256sum` or `shasum -a 256`). Set `PROV_HASH=sha256` before the first
  build to choose SHA-256 explicitly. One store never mixes algorithms, and
  if the pinned tool is missing the tools refuse to run.
* **`bin/emit-manifest`** writes `build/provenance.json` for exactly the
  paths in `PUBLISHED`. It maps their logical keys (`fig1`, `summary_stats`,
  ...) to path, hash, action hash, media type, CAS path and dataset root, and
  holds every scalar metric from the tables in `METRICS`. Keys are sorted and there are no
  timestamps, so the file is byte-identical whenever the DAG is.
* **`manuscript/prov.typ`** provides `#metric("key")`,
  `#verified-fig("key", [caption])`, `#allow-datasets(...)` and the `paper`
  template. Each helper
  emits a `<prov-ref>` metadata marker. In HTML, metrics become
  `<span class="prov-metric" data-hash=…>` and figures become
  `<div class="prov-figure" data-hash=… data-action-hash=…>`. Figures are
  loaded from the CAS object the manifest names, so the picture always
  matches the cited hash.
* **`bin/verify-manuscript`** (`make verify`) collects the markers with
  `typst eval 'query(<prov-ref>)'` and checks that:
  - every cited hash is in the store;
  - each one was produced by a successful execution, with no failed
    execution anywhere upstream;
  - each citation matches the current ref (it is not stale);
  - the CAS object still hashes to its name;
  - all citations derive from **one** common dataset root, or, if the paper
    declares `#allow-datasets("a", "b")`, each derives from one of those
    datasets. Identical bytes can derive from more than one dataset (the
    store keeps every run), so a citation may list several roots;
  - every image figure carries a marker;
  - the known-answer tests passed and covered every cited metric, and the
    paper still matches its results lock (see below).
* **`bin/build-crate`** (`make crate`) copies the papers, the manifest, a
  `.backup` snapshot of the store, the sources, and every intermediate blob
  into `dist/crate/`. It also writes `ro-crate-metadata.json`, with one
  `CreateAction` (instrument, object, result) per current step.

## Adding an analysis step

Each step is a small rule file next to its script. The Makefile includes
every `*.mk` in `data/`, `queries/`, `plots/` and `analysis/`, so adding a
figure, table or metric means adding a rule file and nothing else.
`plots/fig2.mk` is a complete example:

```make
PUBLISHED += build/fig2.svg            # publish it in build/provenance.json
build/fig2.svg: build/data.csv plots/fig2.gp $(THIS) $(TOOLS) | $(DB)
	$(CASPUT) -o $@ -k fig2 -m image/svg+xml -s plot:fig2 \
	  -I build/data.csv -i plots/fig2.gp -p 'gnuplot=$(GNUPLOT_V)' \
	  -- gnuplot -e "out='{out}'" plots/fig2.gp
```

Then cite it in the paper with `#verified-fig("fig2", [Caption]) <fig:spread>`.

* **Any command.** Use Python, R, Julia, awk, gnuplot, a binary, or a shell
  pipeline. Declare every file it reads with `-i` (or `-I` for stdin), and
  record its version with `-p name=version`. Only declared inputs are
  tracked, and the script is responsible for its own determinism (fixed
  seeds, sorted output, fixed float precision).
* **Output.** By default the command's stdout is the output. Tools that write
  to a named file get `{out}`, a temporary path ending in the `-o`
  extension, so `ggsave()` and `savefig()` pick the right format. For
  example: `-- Rscript plots/fig3.R {out}`.
* **Several outputs from one run.** Repeat `-o` (each followed by its own
  `-k`/`-m`) and write them through `{out1}`, `{out2}`, ... The outputs are
  recorded, cached and published together. In Make, give the recipe to the
  first output and make the others depend on it (this works in GNU make
  3.81 too):
  ```make
  PUBLISHED += build/a.png build/b.pdf
  build/a.png: build/data.csv analysis/ab.py $(THIS) $(TOOLS) | $(DB)
  	$(CASPUT) -o build/a.png -k a -m image/png -o build/b.pdf -k b -m application/pdf \
  	  -s plot:ab -i build/data.csv -i analysis/ab.py -- python3 analysis/ab.py '{out1}' '{out2}'
  build/b.pdf: build/a.png
  ```
* **Figure formats.** `verified-fig` embeds SVG, PNG, JPEG, GIF, WebP or PDF
  according to the step's `-m` media type. Pass `format:` to override it.
* **Inline numbers.** Any published TSV with
  `key<TAB>value[<TAB>unit[<TAB>description]]` rows becomes a source of
  `#metric()` values once its rule adds `METRICS += build/x.tsv`. Blank
  lines and `#` lines are skipped, and a key defined in two tables is an
  error. See [Units and descriptions](#units-and-descriptions-on-metrics).
* **More than one dataset.** Register each dataset with
  `cas-put -r -o build/x.csv -k x`. A paper that cites artifacts from
  several datasets declares them with `#allow-datasets("dataset", "x")`.
  Without that declaration, `make verify` requires one dataset root that
  every citation derives from.
  Every cited artifact must trace back to a registered dataset, so a
  schematic figure with no data lineage is rejected.
* **Removing a step.** Delete its `.mk` file. Its outputs drop out of the
  manifest on the next `make`. `make manifest` re-emits the manifest from the
  current refs without rebuilding anything.

### Without Make: `prov.toml` (optional)

`prov.toml` describes the same pipeline in one file, and the Rust program runs
it. The step above is written:

```toml
[step."plot:fig2"]
run = ["gnuplot", "-e", "out='{out}'", "plots/fig2.gp"]
stdin = "build/data.csv"
inputs = ["plots/fig2.gp"]
tools = ["gnuplot"]
out = { path = "build/fig2.svg", key = "fig2", type = "image/svg+xml" }
```

```sh
(cd rust && cargo build --release)
rust/target/release/prov-pdf build      # as make
rust/target/release/prov-pdf verify     # as make verify; --both also runs the shell gate
rust/target/release/prov-pdf watch      # a live draft with every check (see The writing loop)
rust/target/release/prov-pdf accept     # as make accept
rust/target/release/prov-pdf references # as make references
rust/target/release/prov-pdf crate      # as make crate
```

Results are identical and share one store with `make`. Mistakes in the file are
reported before anything runs, and one failing step does not hide another.
`make` is still the default and reads only the `.mk` files, so **change a step
in both places** if you use both. [rust/PORT.md](rust/PORT.md) has the full
format and shows how to convert a `.mk` file.

## Guarding the prose: number lint and claims

Provenance proves where a cited value came from. It cannot stop text that
bypasses the citation helpers. The checks below, all run by `make verify`, narrow that gap,
which matters most when a draft is written or edited by an AI model.

* **Number lint.** The paper template marks every number in the text. A
  number is fine if it comes from `#metric()`, from generated numbering
  (headings, equations, figures, lists, references) or from raw/code. A
  deliberate constant wrapped in `#literal[1.5]` is also fine; literals are
  counted in the verify summary so a reviewer can audit them. In equations,
  integers pass (exponents, small constants) and decimals are flagged, so a
  hand-typed `$ y = 12.19 + ... $` fails. Anything else fails the gate:

  ```
  verify: FAIL: bare number on page 1: 14.79
  verify:   cite it with #metric(), back it with #claim(), or mark a deliberate constant with #literal[]
  ```

  `PROV_LINT=warn make verify` only reports, and `PROV_LINT=off` skips the
  whole prose lint (this and the next item).
* **Number words and comparisons.** Numbers written as words also fail:
  "two" to "ninety-nine", "hundred", "thousand", "million", "billion",
  "twice", "thrice" and "dozen" (not "one", which is mostly a pronoun, and
  not ordinals). Write a counted number with
  `#metric("n_sensors", words: true)`, which prints the metric as a word
  ("three"; `words: "cap"` gives "Three" at the start of a sentence). It
  needs an integer from 0 to 99 and cannot be combined with `unit:`.
  Comparison and statistical words fail unless they sit inside a `#claim`
  body: "-er"/"-est" forms of fast, slow, high, low, large, small, wide,
  narrow, great, strong, weak, steep and shallow, plus "similar",
  "comparable", "significant", "correlated", "outperform", "exceed",
  "doubled" and "halved". So "gamma drifts fastest" has to carry a test:

  ```
  verify: FAIL: number word on page 1: three
  verify:   write it with #metric(key, words: true), or mark deliberate text with #literal[]
  verify: FAIL: comparison not backed by a claim on page 2: faster
  verify:   put the sentence in #claim("test")[...] so the data backs it, or mark deliberate text with #literal[]
  ```

  The word lists are a heuristic. They catch the common ways a draft states
  a result without a source, not every way. `#literal[]` remains the escape
  hatch, and every literal is counted in the summary and the results lock.
  The lint covers the body text; the title and other `set document`
  metadata are outside it. The example paper's own "three sensors" and
  "three readings per sensor per day" now come from the `n_sensors` and
  `n_replicates` metrics.
* **Checkable claims.** `#claim("expr")[sentence]` attaches a test to a
  qualitative sentence. `expr` is Typst code evaluated with every numeric
  metric in scope as a float:

  ```typst
  #claim("slope_gamma > slope_alpha and slope_gamma > slope_beta")[gamma drifts fastest]
  ```

  The test must name at least one metric and return a boolean, or the paper
  does not compile. The metrics it names are cited, so their provenance goes
  through the same gate. `make verify` fails when a claim is false:

  ```
  verify: FAIL: claim does not hold: slope_alpha > slope_gamma  (slope_alpha=0.347, slope_gamma=0.496)
  ```

  In HTML a claim becomes `<span class="prov-claim" data-expr=… data-holds=…>`.
  Claims usually need metrics that exist only to back them, such as
  `queries/sensor_stats.sql` (per-sensor slope and range).

  **Showing the claims.** Claims render as ordinary text by default. Build
  with `make all CLAIM_MARKS=on` to put a green tick after each claim and a
  legend (`✓ checked claim`) in the footer. A claim whose test fails gets a
  red cross, so a draft built without `make verify` still shows it. In HTML
  the marker is a `sup.prov-mark`. With or without it, hovering over a claim
  shows its test, whether it holds, and the values it was evaluated on. The setting
  is passed to Typst as `--input claim-marks=on|off`, so both PDFs are stored
  and switching back and forth reuses them without recompiling. The option
  is remembered in `build/.options` only to trigger that rebuild: a plain
  `make` means `off`.

* **Checkable Methods statements.** A Methods section names its scripts,
  and nothing used to check those names, so an outdated or invented
  description passed. Name files with two helpers instead:

  ```typst
  Daily means are computed in SQL (#computed-by("fig1_data", "queries/fig1_summary.sql"))
  and plotted by #computed-by("fig1", "plots/fig1.gp"). The raw readings come
  from #source("data/sample_readings.csv").
  #computed-by(("intercept", "slope", "r_squared"), "queries/summary_stats.sql")
  ```

  `#computed-by(key, path)` takes a metric key (or a list of them) or an
  artifact key such as a figure. The paper does not compile unless the file
  exists and is one of the inputs of the step that made that metric's table
  or that artifact, so the error appears at the sentence:

  ```
  error: assertion failed: prov: 'slope' was not computed by queries/sensor_stats.sql:
         its step query:summary_stats used build/data.csv, queries/summary_stats.sql
  ```

  `make verify` then checks `provenance.db`: the step ran successfully with
  that file as a recorded input, and the file has not changed since. Edit a
  script without rebuilding and verify says so (`method-stale`).
  `#source(path)` checks that the file's current content was an input
  somewhere in the build that made what the paper cites. It follows only
  the current build, not every run in the store, so a file that once made
  byte-identical output does not count. Both helpers print the path in
  monospace; in HTML it is a `code.prov-source` whose tooltip says what was
  checked. Every named file is recorded in the results lock with its
  SHA-256, so a change to a script the Methods describe needs `make accept`,
  which is the prompt to re-read that paragraph.

  The prose lint also flags file paths typed as text or as raw
  (`` `queries/x.sql` ``, `fig2.gp`): paths under `bin/`, `queries/`,
  `plots/`, `analysis/`, `data/`, `kat/`, `schema/`, `manuscript/` or
  `tests/`, and file names ending in `.sql`, `.gp`, `.sh`, `.awk`, `.py`,
  `.R`, `.jl`, `.csv`, `.tsv`, `.typ` or `.mk`. Code blocks are not linted.

  ```
  verify: FAIL: file path not checked on page 1: queries/sensor_stats.sql
  verify:   name it with #source("path") or #computed-by(key, "path") so the provenance graph backs it, or mark deliberate text with #literal[]
  ```

None of these checks judges whether a sentence is *right*. A claim proves its test
holds, not that the test captures what the sentence means. A Methods
statement proves which script ran, not that the prose describes what the
script does. The code behind a metric and the Methods prose still need
review.

## Units and descriptions on metrics

A metrics table may give each value a unit, a description and limits:

```
mean	14.79	a.u.	Mean of all readings, pooled over sensors and days	-
n_days	14	-	Number of distinct sampling days	int >=1
```

`-` (or an empty column) means no unit, as for a count, or no limits. The
columns go into `build/provenance.json` and the `metrics` table of
`provenance.db`. Limits are described in
[Data and value contracts](#data-and-value-contracts).

* `#metric("mean", unit: auto)` prints the value with its recorded unit
  (`14.79 a.u.`), so the unit is never typed by hand.
* `#metric("mean", unit: "a.u.")` prints the same, but the paper does not
  compile unless the recorded unit is `a.u.`. The writer states what they
  believe the value measures, and a mismatch is caught. For example, a
  variance in `a.u.²` cited as a standard deviation in `a.u.`.
* In HTML, each value's tooltip shows its description, unit, source and hash.
  A figure's hash badge names the step that made it and that step's inputs
  (the manifest records `step` and `inputs` for every artifact).
* `#cited-values()` prints a table of every metric the paper cites (directly
  or through a claim) with value, unit, description and source. The example
  paper ends with one, so a reviewer, or a second AI pass, can check each
  value's meaning against the sentence that uses it.
* `make verify` notes cited metrics that have no description.

A store created by an earlier version (schema v2 or v3) is upgraded in place.

## Verified bibliography

AI drafting tools often invent references. Here no bibliography entry is
typed by hand. References are listed by DOI in `manuscript/references.tsv`,
with the first author, year and (optionally) a few words of the title the
writer expects:

```
# key	doi	first author (family name)	year	title fragment
wilkinson2016	10.1038/sdata.2016.18	Wilkinson	2016	FAIR guiding principles
```

1. `make references` asks the DOI resolver (doi.org, content negotiation,
   covering Crossref, DataCite and mEDRA DOIs) for each new DOI's metadata. It
   saves the fields a bibliography needs in `manuscript/references.json`.
   A DOI that does not resolve fails here. This is the only step that needs
   the network, so commit the snapshot: builds stay offline and
   deterministic, and a reviewer can diff the metadata.
2. `make` runs `bin/make-bibliography` as a recorded step. It checks each
   DOI's first author, year and title fragment against the expectation in
   the TSV, so a real DOI that points to the wrong work fails the build. The
   title fragment matters because author and year often collide (the same
   author publishing twice in a year); it is matched ignoring case,
   punctuation and markup:

   ```
   make-bibliography: line 9: retro2018: the registry title of 10.5555/prov-pdf.test.3 is
     'A retracted test record', which does not contain 'an unrelated title'
   ```
 Then it writes
   `build/references.yml` (Hayagriva) from the registry metadata alone.
3. `#verified-bibliography()` places that file and cites it like any
   artifact, so `make verify` checks that it is current, unaltered and built
   by a successful step. Verify fails if the document has any other
   `#bibliography`.

Cite with `@key` as usual. Works without a DOI (web pages, some software)
can go in a hand-written file:
`#verified-bibliography(extra: "/manuscript/extra.yml")`. Cited entries from
it are listed as not verified, and `PROV_UNVERIFIED_REFS=error` makes them
fail. The summary line counts the verified ones:
`… 3 reference(s) (3 DOI-verified, 0 retracted) …`.

**Retractions and other notices.** The snapshot also keeps the update
notices the registry links to each work (Crossref's `updated-by`, which
includes Retraction Watch data). `make verify` fails when the paper cites a
retracted work (also partial retractions, withdrawals and removals), warns
on an expression of concern, and notes corrections and addenda:

```
verify: FAIL: reference retro2018 (10.5555/prov-pdf.test.3) has been retracted: retraction notice 10.5555/prov-pdf.notice.2 (2020-6-1)
verify: note: reference wilkinson2016 (10.1038/sdata.2016.18) has an update notice (addendum): 10.1038/s41597-019-0009-6 (2019-3-19); check it does not change what you cite it for
```

The second line is real: the FAIR principles paper the example cites has a
2019 addendum. `PROV_RETRACTED=warn` reports a retraction without failing,
for a paper that discusses the retracted work. Notices appear after
publication, and the snapshot is offline, so re-check from time to time
with `make references-refresh`, which re-fetches every DOI. An entry saved
before notices were recorded is re-fetched by `make references`. A
retraction also shows in the results lock (`doi:… (retracted)`).

**Unused entries.** A reference listed in `references.tsv` but never cited
is a warning (`reference-unused`), unless the paper prints the whole list
with `#verified-bibliography(full: true)`.

What it proves: each cited work exists in a DOI registry, matches its
expected first author, year and title, and has not been retracted (as of
the last snapshot). What it does not prove: that the work
supports the sentence that cites it. That still needs a reader.

## Data and value contracts

**Input schema.** A dataset may carry a contract: a `.schema` file next to
the CSV (`data/sample_readings.schema` for `data/sample_readings.csv`).
`bin/check-data` checks it in SQLite *before* the CSV is registered, so data
that breaks it never reaches a step and nothing is built from it:

```
# Contract for data/sample_readings.csv
rows    126
sensor  text     alpha beta gamma
day     integer  1..14
value   real     0..100
```

* `rows N` or `rows MIN..MAX`: the number of data rows.
* One line per column, in header order: `NAME TYPE [RANGE | VALUE...]`.
  Types are `integer`, `real`, `text` and `date` (YYYY-MM-DD). A range
  `LO..HI` is inclusive and either side may be empty (`0..`). A text column
  may list the only values allowed.
* `unique COL [COL...]`: no two rows share these values.
* The header must list exactly these columns in this order, every row must
  have as many fields as the header, and no value may be empty. A value typed
  with a decimal comma (`14,72`) is therefore an error, not 14. So is a quote
  that is not closed, which would hide the rows after it.

Every problem is reported with its CSV line:

```
check-data: bad_readings.csv: the dataset has 127 rows; the schema expects 126
check-data: bad_readings.csv: line 128: sensor = 'delta' is not one of alpha, beta, gamma
check-data: bad_readings.csv: line 128: day = 15 is outside 1..14
check-data: bad_readings.csv: line 128: value = 140.5 is outside 0..100
check-data: bad_readings.csv breaks its contract bad_readings.schema (4 problem(s)); nothing was registered
```

A dataset without a schema (`make DATA=other.csv` with no `other.schema`)
is registered unchecked; `DATA_SCHEMA=` names a schema elsewhere. A change
to the data's shape then needs a deliberate change to the schema, visible
in review.

**Metric limits.** The fifth column of a metrics table declares bounds the
value must meet: `int`, `>=N`, `>N`, `<=N`, `<N`, and intervals such as
`[0,1]`, `(0,1]` or `[0,)`, separated by spaces (`int >=1`). The example
queries declare counts as `int >=1`, standard deviations and ranges as
`>=0`, and R² as `[0,1]`. `make verify` checks every metric in the
manifest on every build, cited or not, and malformed limits fail when the
manifest is built:

```
verify: FAIL: metric 'extra_r' = 1.4 breaks its limit [0,1] (limits: [0,1], from lim)
```

These are claims that need no sentence: an R² of 1.4 or a count of
`varies` is a bug whatever the text says. The HTML tooltip of each value
shows its limits.

## Output hygiene

`make verify` also checks the rendered document:

* **Typst warnings are errors.** An unknown font, a missing glyph or any
  other warning from the compiler fails, with its location
  (`Typst warning at manuscript/paper.typ:111:12: unknown font family: nosuchfont`).
* **Alt text.** Every image needs alt text: pass `alt: "..."` to
  `#verified-fig`, describing what the figure shows.
* **Every figure and table is referenced.** Each needs a label and an
  `@label` reference in the text. `#cited-values(label: <tab:values>)`
  labels the generated table.
* **Fonts are embedded.** When `build/<doc>.pdf` exists (`PROV_PDF`
  overrides the path), `pdffonts` (poppler-utils) must list every font as
  embedded. Without `pdffonts` this is a note.

`PROV_HYGIENE=warn` reports these without failing, and `off` skips them.

## Known-answer tests

Provenance proves *where* a number came from, not that the code computed
the right thing. If a step divides by `n` where it should divide by
`n - 1`, the gate still certifies the wrong value. `make kat` (also run by
`make verify`) tests the analysis steps themselves:

* **Hand-worked answers.** `kat/<name>/data.csv` is a small fixture
  dataset designed so that its results can be worked out by hand.
  `kat/<name>/metrics.tsv` lists those answers (`key<TAB>expected`, where
  expected is a number, a fraction such as `11/3`, or text), with the
  derivation in comments. `kat/<name>/files/fig1.tsv` gives the expected
  content of an intermediate file.
* **An independent oracle.** `kat/oracle.awk` computes every metric again
  in plain awk with textbook formulas. Each test checks the pipeline
  against it, on the fixture and, through `kat/sample-data/` (which has no
  `data.csv`), on the paper's own dataset.
* **The real rules.** `bin/kat` runs the project's unchanged Make rules in
  a throwaway copy with `DATA=` set to the fixture, so it tests exactly the
  code the paper uses.
* Numbers must agree to the precision the step prints (half a unit in its
  last digit), unless a third column gives a tolerance.

The report, `build/kat.json`, lists every check and the metric keys that
passed one. `make verify` fails if a check failed, and notes cited metrics
that no test covers (`PROV_KAT=error` fails on them, `off` skips this). The
example covers all 15 cited metrics. With the SD bug above, both the hand
answer and the oracle fail:

```
kat: FAIL line: known sd: expected 1.8230549667 (±0.005), got 1.77
kat: FAIL sample-data: oracle sd: expected 1.799723868 (±0.005), got 1.79
```

A new metric needs a hand answer in a fixture, a line in the oracle, or
both. The oracle and the hand answers are only as good as their
derivations, but a mistake now has to be made twice, independently.

## Results lock

`manuscript/paper.lock` records what the paper shows: each cited value with
its unit, the SHA-256 of each figure, each claim and whether it holds, each
reference's DOI, each literal, and the SHA-256 of each file a Methods
statement names. It is committed with the paper.
`make verify` fails when the paper no longer matches it, and says exactly
what changed:

```
verify: FAIL: results lock: changed: metric mean: 14.79 a.u. -> 14.792 a.u.
verify:   review the changes; if they are intended, run 'make accept' to update manuscript/paper.lock
```

If you, a collaborator or an AI changes a query, a script or the data, the
changes to the paper's results become a visible step in review, not a side
effect. `make accept` writes the lock, and only when every other check
passes. `PROV_LOCK=warn` reports without failing; `off` skips the check.
Figures are locked by SHA-256 of their bytes, whatever the store's hash, so
a different gnuplot or font also shows up as a change (see
[Pinned toolchain](#pinned-toolchain-byte-identical-output-across-machines)).

## Feedback loop for AI agents: `verify --json`

Every check above reports through one structured channel, so an agent
drafting the paper can read the problems and fix each one directly, instead
of parsing text output. The loop is:

```sh
make verify                         # build, run every check, write build/verify.json
jq -r '.findings[] | select(.severity == "error")
       | "\(.check) \(.key) p\(.page // "-"): \(.message)\n  fix: \(.hint)"' build/verify.json
# fix each finding at its key, run make verify again, until .ok is true
```

`bin/verify-manuscript --json` writes the report to stdout (the human
messages go to stderr) and `--json=FILE` to a file. `make verify` and
`make accept` always write `build/verify.json`. **`make verify` runs the
build itself**, so a failure at any stage still ends in that file with a
finding saying what to fix. That covers a dataset that breaks its contract,
a reference that does not match the registry, malformed metric limits and a
step whose command fails. Those checks run before the document exists, and
they write their findings to `build/findings/`; when the build fails, the
report holds only those findings, since the paper cannot be checked
against a failed build.

```json
{
  "schema": "prov-pdf/verify-v1",
  "document": "manuscript/paper.typ",
  "ok": false,
  "summary": { "citations": 18, "figures": 2, "claims": 3, "lint": { ... }, ... },
  "findings": [
    { "severity": "error", "check": "claim", "key": "slope_alpha > slope_gamma", "page": 3,
      "message": "claim does not hold: slope_alpha > slope_gamma  (...), on page 3",
      "expected": "holds", "actual": "slope_alpha=0.347 a.u./day, slope_gamma=0.496 a.u./day",
      "hint": "the data contradict this sentence: rewrite it and its test, or fix the analysis" },
    { "severity": "error", "check": "lint-number", "key": "14.79", "page": 3,
      "message": "bare number on page 3: 14.79",
      "hint": "cite it with #metric(), back it with #claim(), or mark a deliberate constant with #literal[]" },
    { "severity": "error", "check": "data-contract", "key": "data/sample_readings.csv:128",
      "message": "data/sample_readings.csv: line 128: sensor = 'delta' is not one of alpha, beta, gamma",
      "expected": "one of alpha, beta, gamma", "actual": "delta",
      "hint": "fix the dataset at the CSV line in key, or change its .schema deliberately" },
    { "severity": "error", "check": "step", "key": "query:sensor_stats",
      "message": "step query:sensor_stats failed (exit code 1); nothing published for build/sensor_stats.tsv",
      "expected": "exit code 0", "actual": "exit code 1",
      "detail": "Parse error near line 21: near \"SELEKT\": syntax error\n  SELEKT nonsense;\n  ^--- error here",
      "hint": "fix the step named in key; detail holds the end of its error output" }
  ]
}
```

Each finding is one problem (several uncited references are several
findings, not one list), with:

| Field | Meaning |
|---|---|
| `severity` | `error` (fails verify), `warning` or `note` |
| `check` | a stable id, listed below |
| `key` | the thing to fix: a metric or figure key, a claim's test, a figure label, a reference key, a `file:line:col` in the manuscript, a `file:line` in a CSV or `references.tsv`, a step name, a lock entry |
| `page` | where it appears in the document: the first page citing the metric, figure or reference, or where the claim, number, path or figure is |
| `expected`, `actual` | what the check wanted and what it found, where that applies |
| `detail` | longer context with newlines: Typst's full error, a step's error output, the end of the build log |
| `hint` | how to fix it |

Empty fields are left out. When the paper does not compile, the `compile`
finding is keyed by the `file:line:col` of the call in the manuscript (not
inside `prov.typ`).

### Unknown keys

A mistyped or invented key is the most common error an agent makes, so every
place a key is looked up lists the valid keys when one is missing. The
compile error reads

```
prov: unknown metric 'slope_alfa' (not in build/provenance.json); did you mean 'slope_alpha'?; known: intercept, mean, n_days, ..., slope_alpha, slope_beta, slope_gamma
```

and the finding repeats it in structured form, so an agent does not have to
parse the message:

```json
{ "severity": "error", "check": "compile", "key": "manuscript/paper.typ:68:27",
  "message": "prov: unknown metric 'slope_alfa' ...",
  "expected": "one of: intercept, mean, n_days, ..., slope_gamma", "actual": "slope_alfa",
  "hint": "replace 'slope_alfa' with 'slope_alpha' (the closest known key) at manuscript/paper.typ:68:27, or use another key from expected" }
```

The cases that give this kind of error are:

| Mistake | Known keys listed |
|---|---|
| `#metric("slope_alfa")` | the metrics in the manifest |
| `#metric("mean", field: "valeu")` | the fields of that metric |
| `#verified-fig("fig3", ...)` | the artifacts in the manifest |
| `#computed-by("sumary_stats")` | metrics and artifacts |
| a name in a `#claim` test, e.g. `slope_alfa > 0` | the numeric metrics the test can use |
| a test that names no metric at all | the numeric metrics |
| `@wilkinson2061`, `@fig:trnd` | reference keys and labels in the document |
| `allow-datasets: ("datset",)` | the registered datasets |

"Did you mean" is a guess based on edit distance. A suggestion is given only
when a key is close (at most max(2, a third of its length) edits away);
otherwise the hint says to choose from `expected`. Labels for `@` references
are found by searching the document source. If `make verify` stops because
the Typst compile step failed, verify still evaluates the document, so the
report holds this finding rather than the step's raw error output.

The check ids are:

* document: `compile`, `typst-warning`, `figure-marker`, `figure-unreferenced`,
  `figure-alt`, `font-embedding`, `lint-number`, `lint-number-word`,
  `lint-comparison`, `lint-path`, `lint-inactive`
* provenance: `artifact`, `execution`, `stale`, `integrity`, `dataset-root`,
  `allow-datasets`, `method`, `method-stale`
* values: `claim`, `metric-limit`, `metric-description`, `kat`, `kat-report`,
  `kat-coverage`, `lock`
* references: `bibliography`, `reference-list`, `reference-unverified`,
  `reference-retracted`, `reference-concern`, `reference-updated`,
  `reference-unused`
* build: `data-contract`, `manifest`, `step`, `build`, `setup`, and `config`
  (a mistake in `prov.toml`, from `prov-pdf verify`)

## The writing loop: preview, watch and verify

There are two speeds, and only the slower one counts:

| | `make preview` | `make verify` (or `make watch`) |
|---|---|---|
| What runs | `typst watch`, kept running: the document and fonts stay in memory and only what changed is recompiled | the build (only the steps whose inputs changed), the known-answer tests and every check |
| After an edit to the paper | about 0.2 s | about 1 s |
| Errors you see | everything `prov.typ` raises while compiling: an unknown key (with the known keys), a failing claim, a bare number | all of that, plus the provenance, reference, lock and hygiene checks, in `build/verify.json` |
| Output | `build/preview/paper.pdf` (or HTML served with live reload), marked "Preview: not verified" on every page | `build/paper.pdf` and `build/paper.html`, recorded in the store |

The times were measured in this repository's container on the sample paper
(4 CPUs). Use the preview while drafting and `make verify` before you trust
or share the result:

```sh
make preview                     # build/preview/paper.pdf; open it in a viewer that reloads
make preview PREVIEW=html        # http://127.0.0.1:3000, reloads on save (PREVIEW_PORT=...)
make watch                       # in another terminal: rebuild and verify on every save
```

The preview runs outside the provenance store: it records nothing, publishes
nothing, and its pages carry a banner, so it cannot be mistaken for the
verified paper. It reads `build/provenance.json`, so when a rebuild changes
the data (`make`, or `make watch` in another terminal), the preview updates
too.

**Both at once (optional).** With the Rust program, one command shows the draft
and runs every check after each save:

```sh
rust/target/release/prov-pdf watch   # http://127.0.0.1:3000 and build/preview/paper.pdf
```

The page shows the paper with the findings above it, about 0.1 s after a save
(0.3 s in the browser). When data, a script or `prov.toml` changes, the steps
that need it run in the background. An agent can read the same findings from
`build/preview/draft.json`. It is still a draft: nothing is recorded, and only
`verify` can verify the paper. It needs a `prov.toml`; see
[rust/PORT.md](rust/PORT.md) for the options and the file's format.

What makes `make verify` fast:

* **Rust engine (optional).** `make ENGINE=rust` runs the steps with the Rust
  version of `cas-put`, which takes about 4 ms per cached step instead of 45.
  It shares the store with the shell version, so switching rebuilds nothing.
  Data contracts, known-answer tests, references and the RO-Crate use it too.
  `GATE=rust` does the same for the gate (20 ms instead of 218 ms), with an
  identical report.
  Build it first with `cd rust && cargo build --release`; see
  [rust/PORT.md](rust/PORT.md).
* **Parallel steps.** `make` runs independent steps at once, with `JOBS`
  set to the number of CPUs (`make JOBS=1` runs one step at a time). The PDF,
  the HTML and verify's evaluation of the document (`build/facts.json`) are
  three Typst runs at the same time. `verify-manuscript --facts=FILE` then
  reuses that evaluation instead of running Typst again. The evaluation is
  removed at the start of every `make verify`, so a failed build cannot leave
  an old one behind. A serial and a parallel build give identical bytes
  (`make test` checks this). GNU make 3.81 (macOS's `/usr/bin/make`) ignores
  the `-j` the Makefile sets: run `make -j4 verify` there, or use a newer
  GNU make.
* **Few processes.** Starting a process costs a few milliseconds, and the
  shell used to start hundreds per run: one `sqlite3`, `jq` or hash per key.
  The checks now read everything they need from the evaluation and the
  manifest in one `jq` pass (`bin/verify-facts.jq`). One SQL query answers
  checks 1 to 5 for all citations and one more answers the Methods
  statements. Every cited object, figure and source file is hashed in one
  run of the hash tool (`p_hash_files`), and `cas-put` hashes all of a step's
  inputs the same way. A verify run went from about 350 processes to about
  60, and from 1.1 s of shell work to 0.2 s.
* **Memoization.** As before, a step whose action hash already succeeded is
  relinked from the store without running. Changing the paper and changing
  it back costs nothing.

## Checking the record independently: `bin/audit`

`make verify` is run by the author, and shares code with the scripts that write
the record. `bin/audit` is a separate script that shares none. It is for anyone
who wants to check a project, or a crate they were sent, without rebuilding it:

```sh
bin/audit                 # this project (or: make audit)
bin/audit path/to/crate   # a crate made by `make crate`
```

It needs `sh`, `awk`, `sqlite3` 3.37 or newer, and the hash tool of the store
(`b3sum`, or `sha256sum`/`shasum`). It does not need Typst, gnuplot, `jq` or
Rust. It only reads. It starts at the two papers, follows the steps back to the
data, and checks that:

* every stored file has the hash it is recorded under;
* every step succeeded, and its command, inputs, outputs and settings are the
  ones its action hash was made from;
* the manifest is the one the papers were built from, and agrees with the
  database and the metrics tables;
* every value and figure marked in the HTML is the one in the manifest;
* source files that are present have not changed since the build.

The exit code is 0 when all agree, 1 when there are problems and 2 when it could
not check. Values written as words are counted, not compared.

**What it does not show:** that a command really makes its recorded output
(rebuild for that), what the text of the PDF says, or who made the record.
Someone who rebuilds everything from false data passes. That needs a signature,
which is on the [roadmap](ROADMAP.md).

**Checking a crate you were sent?** Use a copy of `bin/audit` from a source you
trust, not the one in the crate: its sender could have changed it.

Each step's *action text*, from which its action hash is made, is kept in the
store for this. Steps last run by an older version have none until the next
`make -B all`.

## Determinism notes

* PDF: `SOURCE_DATE_EPOCH=0` and `--creation-timestamp 0` fix the document
  date and ID. `--ignore-system-fonts` with a pinned `--font-path`
  (DejaVu, auto-detected; override with `make FONT_DIR=…`) keeps a
  machine's font fallback from changing the output. Body text uses fonts
  embedded in Typst.
* SVG: fixed size, fixed font and no JS. `LC_ALL=C` keeps the decimal
  separator stable. gnuplot embeds its version string, so outputs are
  identical only for the same gnuplot version.
* SQL: explicit `ORDER BY`, and every float goes through `printf` with a
  fixed precision. No time or random functions are used.
* Byte-identical outputs across *machines* need the pinned toolchain (see
  "Pinned toolchain" above). Tool versions and the font fingerprint are part of each action
  hash (`params`), so a toolchain change appears as a new action.
* `provenance.db` records wall-clock timestamps and is deliberately not part
  of the determinism check.
* Typst prints a warning on every HTML build: HTML export is still marked
  experimental in Typst 0.15.
