# merklepdf

A small reproducibility engine for scientific publishing. It compiles a Typst
manuscript into a **deterministic PDF and HTML5** pair. Every number and
figure in the manuscript is bound to a content hash in a provenance DAG
stored in SQLite, and the build **fails** when a citation is stale, comes
from a failed step, is corrupted, or traces back to a different dataset.

One program, `mpdf` (written in Rust), builds and checks the paper. The steps
of the analysis are described in `mpdf.toml` and can be any command: the sample
paper uses `sqlite3` and `gnuplot`. There are no Python or Node toolchains and no
daemons.

[DESIGN.md](DESIGN.md) explains how it works, with a diagram.
[ROADMAP.md](ROADMAP.md) lists the current limitations and what is planned.
[publication/](publication/README.md) is for a paper about merklepdf itself, and is separate
from the sample paper in `manuscript/`.

**The name** honours Ralph Merkle, who invented the Merkle tree. merklepdf does not
arrange its records in one, but draws on a similar idea: each step's hash covers the
hashes of its inputs, so a change in the data shows in everything made from it. Its
default hash function, [BLAKE3](https://github.com/BLAKE3-team/BLAKE3), does use a
Merkle tree inside: it hashes a file in pieces of 1024 bytes and combines them as a tree.

## Install

Programs for Linux (Intel and ARM, any distribution) and for macOS on Apple
Silicon are on the
[releases page](https://github.com/Rbfinch/merklepdf/releases). For example:

```sh
v=0.4.0 target=x86_64-unknown-linux-musl   # or aarch64-unknown-linux-musl, aarch64-apple-darwin
url=https://github.com/Rbfinch/merklepdf/releases/download/v$v
curl -fLO "$url/merklepdf-$v-$target.tar.gz" -fLO "$url/SHA256SUMS"
sha256sum -c --ignore-missing SHA256SUMS   # on macOS: shasum -a 256 -c --ignore-missing SHA256SUMS
tar -xzf "merklepdf-$v-$target.tar.gz"
sudo install -m 755 "merklepdf-$v-$target/mpdf" /usr/local/bin/mpdf
mpdf --version
```

- **On macOS**, a program that a browser downloaded is blocked, because it is not
  signed. The commands above avoid that. Otherwise, once you have checked the
  checksum, run `xattr -d com.apple.quarantine mpdf`.
- **Where a file was built:** `gh attestation verify FILE --repo Rbfinch/merklepdf`
  checks that GitHub built it from this repository.
- **Also needed:** `typst`, and what your steps use. See the
  [requirements](#requirements).
- **With Rust:** `cargo install --locked merklepdf` compiles the same program from
  [crates.io](https://crates.io/crates/merklepdf), in some minutes. Only the command is
  supported: the library may change in any version.
- To build the program yourself, see [below](#build-from-source).

## Start a paper

```sh
mpdf init my-paper
cd my-paper
mpdf accept     # build it, check it, and record its results as accepted
mpdf watch      # write: a draft at http://127.0.0.1:3000, checked after every save
mpdf verify     # build the paper and check it: build/paper.pdf, build/paper.html
```

`init` writes a small paper that passes every check: a dataset with its contract,
a table of values, a figure, a claim and a known-answer test. Replace them with
your own. It needs `gnuplot` and the DejaVu fonts, and never overwrites a file.

## Commands

| Command | With make | What it does |
|---|---|---|
| `mpdf build` | `make` | data → tables → figures → manifest → PDF and HTML |
| `mpdf verify` | `make verify` | build, run the known-answer tests and check the paper |
| `mpdf watch` | `make watch` | show a draft and check it after every save |
| `mpdf accept` | `make accept` | record the paper's current results in `manuscript/paper.lock` |
| `mpdf review` | | verify, then list [what only the author can judge](#what-only-the-author-can-judge-mpdf-review) |
| `mpdf sign --key FILE` | | show the same, then [sign the paper](#signing-the-paper-mpdf-sign) with your SSH key |
| `mpdf reproduce` | | build, then run every step twice more and compare the bytes |
| `mpdf kat` | `make kat` | the known-answer tests alone |
| `mpdf references` | `make references` | save DOI metadata for `manuscript/references.tsv` (network) |
| `mpdf references --refresh` | `make references-refresh` | ask again about every DOI: new retractions, corrections |
| `mpdf crate` | `make crate` | RO-Crate 1.1 package in `dist/crate/` |
| `bin/audit` | `make audit` | check the record with a separate, small script |
| `bin/toolchain check` | `make toolchain-check` | compare typst, gnuplot and fonts with `toolchain.lock` |
| | `make doctor` | show the tools, the fonts and the store's hash algorithm |
| | `make test` | end-to-end tests (determinism, drift, corruption, ...) |
| | `make distclean` | remove `build/`, `dist/`, `.cas/` and `provenance.db` |

The `Makefile` only gives these commands short names, and finds the program
without `PATH`. You can do without it. `mpdf --help` lists every option.

## Build from source

This also makes the larger sample paper of this repository, which the rest of
this document describes. It needs Rust 1.92 or newer (<https://rustup.rs>) and a C
compiler.

```sh
git clone https://github.com/Rbfinch/merklepdf && cd merklepdf
(cd rust && cargo build --release)            # once, and after an update
export PATH="$PWD/rust/target/release:$PATH"  # so that mpdf is found
mpdf verify                                   # build/paper.pdf, build/paper.html
```

The first build takes 5 to 6 minutes. With `--no-default-features` it takes about
one, and lacks only `watch`.

## Requirements

| Tool | Tested | Install |
|---|---|---|
| typst | 0.15.1 | <https://github.com/typst/typst/releases> |
| DejaVu Sans fonts | | `fonts-dejavu-core` / `font-dejavu` |
| pdffonts (optional, font check) | 24.02 | `apt/apk install poppler-utils` |
| curl (only for `mpdf references`) | 8.5 | `apt/apk install curl` |
| awk (only for `kat/oracle.awk`) | | part of every system |
| sqlite3 ≥ 3.38 (the sample's steps, and `bin/audit`) | 3.45.1, 3.55.0 | `apt install sqlite3` / `apk add sqlite` |
| gnuplot, svg terminal (the sample's figures) | 6.0.0 | `apt install gnuplot-nox` / `apk add gnuplot` |
| b3sum (only for `bin/audit`) | 1.2.0 | `apt/apk install b3sum` |
| ssh-keygen (only for signed papers) | 9.6 | part of macOS; `apt install openssh-client` / `apk add openssh-keygen` |
| GNU make (optional) | 4.3 | `apt/apk install make` |

Every change is tested on Linux (Intel and ARM) and macOS (Apple Silicon). The
end-to-end tests pass with dash as `/bin/sh` and with BusyBox userland tools; they also need `jq`.

### Pinned toolchain (byte-identical output across machines)

Distro packages are fine for building, but two machines produce identical
bytes only with the **same typst binary, the same gnuplot version and the
same font files**. Typst embeds font subsets in the PDF. The font version
alone is not enough: Debian's DejaVu "2.37" package is rebuilt from source
and its `DejaVuSans.ttf` differs from the upstream 2.37 release, which
changes the PDF.

With these three, Linux (Intel and ARM) and macOS make the same PDF, figures and
tables. The **HTML** also shows the hash of each step in its tooltips, and that
includes the version of every tool the step records. So it is identical only when
those match too: for the sample, `sqlite3`.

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
bin/toolchain check                                    # compare what a build will use with the lock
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

When `.toolchain/` exists, `mpdf` uses its `typst`, `gnuplot` and
fonts in place of the system ones. Each typst step records the typst
version and a `cksum` of the font file as parameters, so a toolchain change
shows up as a new action in `provenance.db`.

## merklepdf and Nix

[Nix](https://nixos.org) and merklepdf complement each other. Nix describes and
provides the environment: the same versions of every tool and library on each
computer. merklepdf starts where that ends: it records how each result was made
with those tools, and refuses a paper that does not match its results.

| Question | Nix | merklepdf |
|---|---|---|
| Which tools and libraries are used? | Provides and pins them all | Records the versions that a step names |
| Which data and commands made this figure? | Not in a development shell | Yes, for every published result |
| Is the number in the text the computed one? | No | Yes |
| Has anything changed since publication? | The environment: `flake.nix`, `flake.lock` | The results and how they were made: [`lineage_root`](#one-hash-for-the-whole-history-lineage_root) |

They share an idea: both identify a result by a hash of what it was made from. You do
not need both. merklepdf works without Nix, and `bin/toolchain` pins the three
tools that decide the bytes of the sample's PDF and figures. Nix goes further, and is
a good choice when an analysis depends on many tools or libraries.

**To use both,** put the tools in a development shell in `flake.nix`, and name its two
files as inputs of each step in `mpdf.toml`:

```toml
inputs = ["plots/fig1.gp", "flake.nix", "flake.lock"]
```

The environment is then part of the record: when either file changes, those steps run
again and `lineage_root` changes. Without this, merklepdf notices a new version of a
tool that a step names, but not a changed library, or another build of the same
version.

- Run `nix develop --ignore-environment -c "$(command -v mpdf)" verify`. Without that
  option, a tool missing from the shell is taken from the computer, unnoticed. With
  it, the shell does not find an installed `mpdf` by name, so this gives its full path.
- Set `FONT_DIR` in the shell to the folder of the DejaVu fonts, such as
  `"${pkgs.dejavu_fonts}/share/fonts/truetype"`.
- Do not install `.toolchain/`: `mpdf` would use it in place of the tools from Nix.
- Typst must be 0.15.1, as in nixpkgs 26.11.

Neither makes a command deterministic. A step that uses the time, or random numbers
without a fixed seed, can still give another result each time.

## How it works

```
data/*.csv ──(registered)──▶ dataset root
     │
     ├─ queries/fig1_summary.sql ──▶ build/fig1.tsv ── plots/fig1.gp ──▶ build/fig1.svg ─┐
     ├─ plots/fig2.gp ({out}) ──────────────────────────────────────────▶ build/fig2.svg ─┤
     └─ queries/summary_stats.sql ─▶ build/summary_stats.tsv (metrics) ──────────────────┤
                                                                                         ▼
                                       manifest ──▶ build/provenance.json ──▶ typst ──▶ paper.pdf / paper.html
                                                                                         │
                                                                             the gate ◀──┘ (<prov-ref> markers)
```

* **The runner** reads `mpdf.toml` and runs each step whose inputs changed,
  several at once. For each step it hashes every declared input, then derives
  `action_hash = H(step, argv, outputs, input hashes, params)`. It runs the
  command, capturing stdout or the files written through `{out}`/`{outN}`.
  Each output is stored read-only (`chmod 444`) at `.cas/objects/<2 hex>/<hash>`,
  and its working path in `build/` becomes a relative symlink to that object.
  Finally it records the execution, edges, params and refs in a single SQLite
  transaction. An action that already succeeded is relinked from the CAS
  without running again. A failed command, or one that leaves an output
  unwritten, is recorded with its exit code and publishes nothing.
* **`rust/schema.sql`** defines the store (`provenance.db`, WAL mode, `WITHOUT
  ROWID` tables keyed by 32-byte BLOB hashes): `artifacts`, `executions`,
  `edges` (`in`: artifact→execution, `out`: execution→artifact), `params`,
  `refs`, `metrics` (schema v5, checked when the store is opened), plus the recursive views `v_lineage`, `v_roots` and
  `v_upstream_exec`.
* **Hash algorithm**: chosen once per store and pinned in `meta.hash_algo`.
  New stores use BLAKE3. Set `MPDF_HASH=sha256` before the first build to
  choose SHA-256. One store never mixes algorithms.
* **The manifest**, `build/provenance.json`, holds exactly the outputs that
  `mpdf.toml` gives a `key`. It maps these logical keys (`fig1`, `summary_stats`,
  ...) to path, hash, action hash, media type, CAS path and dataset root, and
  holds every scalar metric from the tables marked `metrics = true`. Keys are sorted and there are no
  timestamps, so the file is byte-identical whenever the DAG is. It ends with
  two hashes of the whole, `dag_root` and `lineage_root`
  ([below](#one-hash-for-the-whole-history-lineage_root)).
* **`manuscript/mpdf.typ`** provides `#metric("key")`,
  `#verified-fig("key", [caption])`, `#allow-datasets(...)` and the `paper`
  template. Each helper
  emits a `<prov-ref>` metadata marker. In HTML, metrics become
  `<span class="prov-metric" data-hash=…>` and figures become
  `<div class="prov-figure" data-hash=… data-action-hash=…>`. Figures are
  loaded from the CAS object the manifest names, so the picture always
  matches the cited hash.
* **The gate** (`mpdf verify`) collects the markers with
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
* **`mpdf crate`** copies the papers, the manifest, a
  `.backup` snapshot of the store, the sources, and every intermediate blob
  into `dist/crate/`. It also writes `ro-crate-metadata.json`, with one
  `CreateAction` (instrument, object, result) per current step.

## Adding an analysis step

Each step is an entry in `mpdf.toml`, so adding a figure, table or metric means
adding an entry and its script. The step for Fig. 2 is a complete example:

```toml
[step."plot:fig2"]
run = ["gnuplot", "-e", "out='{out}'", "plots/fig2.gp"]
stdin = "build/data.csv"
inputs = ["plots/fig2.gp"]
tools = ["gnuplot"]
out = { path = "build/fig2.svg", key = "fig2", type = "image/svg+xml" }
```

Then cite it in the paper with `#verified-fig("fig2", [Caption], alt: "...")
<fig:spread>`, refer to it with `@fig:spread`, and run `mpdf accept` once you
have reviewed the result.

* **Any command.** Use Python, R, Julia, awk, gnuplot, a binary, or a shell
  pipeline (`["sh", "-c", "..."]`). List every file it reads in `inputs` (or
  `stdin`), and its tools in `tools`: each has a `[tool.NAME]` table that says
  how to ask for its version. The step runs in a folder that holds only these
  files ([below](#steps-see-only-what-they-declare)). The script is responsible
  for its own determinism (fixed seeds, sorted output, fixed float precision),
  which `mpdf reproduce` tests.
* **Output.** By default the command's stdout is the output. Tools that write
  to a named file get `{out}`, a temporary path with the extension of the
  output's path, so `ggsave()` and `savefig()` pick the right format. For
  example: `run = ["Rscript", "plots/fig3.R", "{out}"]`.
* **Several outputs from one run.** Give `out` a list, and write them through
  `{out1}`, `{out2}`, ... They are recorded, reused and published together:
  ```toml
  [step."plot:ab"]
  run = ["python3", "analysis/ab.py", "{out1}", "{out2}"]
  inputs = ["build/data.csv", "analysis/ab.py"]
  out = [
    { path = "build/a.png", key = "a", type = "image/png" },
    { path = "build/b.pdf", key = "b", type = "application/pdf" },
  ]
  ```
* **Figure formats.** `verified-fig` embeds SVG, PNG, JPEG, GIF, WebP or PDF
  according to the output's `type`. Pass `format:` to override it.
* **Inline numbers.** A TSV with
  `key<TAB>value[<TAB>unit[<TAB>description]]` rows becomes a source of
  `#metric()` values when its output has `metrics = true`. Blank
  lines and `#` lines are skipped, and a key defined in two tables is an
  error. See [Units and descriptions](#units-and-descriptions-on-metrics).
* **More than one dataset.** Add a `[dataset.x]` table for each. A paper that
  cites artifacts from several datasets declares them with
  `#allow-datasets("dataset", "x")`. Without that declaration, the gate
  requires one dataset root that every citation derives from.
  Every cited artifact must trace back to a registered dataset, so a
  schematic figure with no data lineage is rejected.
* **Removing a step.** Delete its entry. Its outputs drop out of the manifest
  on the next build.

Mistakes in the file are reported before anything runs, and one failing step
does not hide another. [rust/PORT.md](rust/PORT.md#provtoml) describes every
field, and shows how to convert the `.mk` files of an earlier version.

### Steps see only what they declare

A file that a step reads but does not list would be a hole in the record: when it
changes, the step is not run again. So `mpdf build` runs each step, and the
compile of the paper, in a new folder that holds only its declared inputs, as they
are in the store. What the step leaves there besides its outputs is deleted. A step
that needs another file fails, and the finding says what to add:

```
put:   [step.summary] does not declare "analysis/summary.awk", which its command or its errors
       name: if it reads that, add it to inputs under [step.summary] in mpdf.toml
```

A step that cannot run this way can have `isolate = false` in `mpdf.toml`. It then
runs in the project's folder, and `build/verify.json` lists it under
`not_isolated`.

This finds mistakes; it is not a sandbox. A step can still read a file by its
absolute path or use the network, and a program that carries on without a missing
file is not noticed. Results already in the store are used again without running
the step, so run `mpdf reproduce` to test those too.

### Does a step give the same bytes every time?

`mpdf reproduce` builds the project, then runs every step and the paper twice more
without the stored results, the second time in a later second. It names each step
whose bytes differ from each other or from the stored result, and exits with 1. The
report is `build/reproduce.json`, and nothing in the store changes. Name steps to
test only those: `mpdf reproduce plot:fig2`.

It cannot show a difference that needs another computer or another day.

### When the order of the rows does not matter

Some tools write the same rows in a different order each time. For the store that
is another dataset, and everything that depends on it changes. With `sort_rows` the
order no longer counts:

```toml
[dataset.dataset]
file = "data/sample_readings.csv"
sort_rows = true
out = "build/data.csv"
```

The steps then read a sorted form: the header first, the rows in the order of
their bytes, one style of quotes and line ends. Values and repeated rows stay as
they are, and the sorted form is what the dataset hash stands for. The original
file is kept in the store too, and `build/verify.json` has both hashes under
`summary.sorted_datasets`. The contract is checked on the original, so its line
numbers are those of your file.

It is off unless you ask for it, because the order can carry meaning, for example
in a series without a time column.

## Guarding the prose: number lint, claims and sentences

merklepdf proves where a cited value came from. It cannot stop text that
bypasses the citation helpers. The checks below, all run by `mpdf verify`, narrow that gap,
which matters most when a draft is written or edited by an AI model.

* **Number lint.** The paper template marks every number in the text. A
  number is fine if it comes from `#metric()`, from generated numbering
  (headings, footnotes, equations, figures, lists, outlines, references) or from raw/code. A
  deliberate constant is also fine with the reason why nothing computes it:
  `#literal(reason: "whisker length of a box plot")[1.5]`. Without a reason
  there is a finding, `literal-reason`. Literals are counted in the verify
  summary, and the results lock lists each with its reason. In equations,
  integers pass (exponents, small constants) and decimals are flagged, so a
  hand-typed `$ y = 12.19 + ... $` fails. Anything else fails the gate:

  ```
  verify: FAIL: bare number on page 1: 14.79
  verify:   cite it with #metric(), back it with #claim(), or mark a deliberate constant with #literal[]
  ```

  `MPDF_LINT=warn mpdf verify` only reports, and `MPDF_LINT=off` skips the
  whole prose lint (this and the next item). Either way
  [the paper says so](#relaxed-checks-show).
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
  hatch. The lint covers the text, the title and the description of each
  figure (`alt`). Both of the last may hold metrics:
  `alt: [Daily means over #metric("n_days") days.]`. The example paper's own
  "three-sensor array" comes from the `n_sensors` metric.
* **Every sentence of a strict section.** See
  [below](#every-sentence-is-anchored-or-marked).
* **Checkable claims.** `#claim("expr")[sentence]` attaches a test to a
  qualitative sentence. `expr` is Typst code evaluated with every numeric
  metric in scope as a float:

  ```typst
  #claim("slope_gamma > slope_alpha and slope_gamma > slope_beta")[gamma drifts fastest]
  ```

  The test must name at least one metric and return a boolean, or the paper
  does not compile. The metrics it names are cited, so their provenance goes
  through the same gate. `mpdf verify` fails when a claim is false:

  ```
  verify: FAIL: claim does not hold: slope_alpha > slope_gamma  (slope_alpha=0.347, slope_gamma=0.496)
  ```

  In HTML a claim becomes `<span class="prov-claim" data-expr=… data-holds=…>`.
  Claims usually need metrics that exist only to back them, such as
  `queries/sensor_stats.sql` (per-sensor slope and range).

  **Showing the claims.** Claims render as ordinary text by default. Build
  with `mpdf build --claim-marks` (`make CLAIM_MARKS=on`) to put a green tick after each claim and a
  legend (`✓ checked claim`) in the footer. Interpretations get `◇` and
  statements `○`. A claim whose test fails gets a
  red cross, so a draft built without the checks still shows it. In HTML
  the marker is a `sup.prov-mark`. With or without it, hovering over a claim
  shows its test, whether it holds, and the values it was evaluated on. The setting
  is passed to Typst as `--input claim-marks=on|off`, so both PDFs are stored
  and switching back and forth reuses them without recompiling.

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
  error: assertion failed: mpdf: 'slope' was not computed by queries/sensor_stats.sql:
         its step query:summary_stats used build/data.csv, queries/summary_stats.sql
  ```

  `mpdf verify` then checks `provenance.db`: the step ran successfully with
  that file as a recorded input, and the file has not changed since. Edit a
  script without rebuilding and verify says so (`method-stale`).
  `#source(path)` checks that the file's current content was an input
  somewhere in the build that made what the paper cites. It follows only
  the current build, not every run in the store, so a file that once made
  byte-identical output does not count. Both helpers print the path in
  monospace; in HTML it is a `code.prov-source` whose tooltip says what was
  checked. Every named file is recorded in the results lock with its
  SHA-256, so a change to a script the Methods describe needs `mpdf accept`,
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

### Every sentence is anchored or marked

"The sensors are safe for clinical use" has no number and no comparison, so the
checks above let it pass. In the **strict sections**, which are the abstract and every
section whose heading contains "Methods" or "Results", each sentence must therefore
be one of these:

| Class | The sentence has |
|---|---|
| Anchored | a `#metric()` or `#estimate()`, a [phrase](#words-that-follow-from-the-values), a `#claim()`, a reference to a verified figure or table, `#computed-by()`, `#source()`, or a citation |
| Statement | `#statement[...]` around all of it: a definition, a method or another plain fact that the author vouches for |
| Interpretation | `#interpretation[...]` around all of it: the author's judgement |

Any other sentence fails:

```
verify: FAIL: sentence without an anchor on page 2, in Results: The sensors are safe for clinical use.
verify:   back it with #metric(), #claim(), a figure, a checked file or a reference; or mark it #statement[] or #interpretation[] for the author to approve
```

- **A mark is for the author to approve.** Its words go in the results lock, so a new or
  changed one fails until `mpdf accept`. The number and comparison lint applies inside a
  mark too. In the PDF a mark is invisible; the HTML has a tooltip.
- **Choose the sections** with `paper(strict: ("Methods", "Results", "Discussion"), ...)`.
  A name stands for each heading that contains it, and for its subsections. A name
  without a heading is a finding (`strict-section`), and the list is in the lock.
- **Not sentences:** headings, captions, tables, blocks of code and equations on a line of
  their own. List items and footnotes are.
- **Counts:** the last line of `mpdf verify` has them, and `summary.coverage` in
  `build/verify.json` has them for each section.
- `MPDF_COVERAGE=warn` only reports, and `off` skips the check. Either way
  [the paper says so](#relaxed-checks-show).

What this does not show:

- An anchor shows that a sentence has a checked element, not that every word follows
  from it.
- Sentences are found by the rules of English punctuation. "e.g.", "et al.", "Fig." and
  the like do not end one, but an unusual abbreviation can.
- Text that the paper's own code makes during the layout (`#context ...`) cannot be read
  beforehand. In a strict section it is a finding, never passed silently.
- An agent can still write marks and run `mpdf accept`. Look at what changed in
  `manuscript/paper.lock`.

A paper keeps its present behaviour until you copy the new `manuscript/mpdf.typ` and
`style.css` from a folder made by `mpdf init`. Then give each literal a reason, anchor
or mark the sentences that `mpdf verify` lists, and run `mpdf accept` once.

### Words that follow from the values

A `#claim` tests a sentence that you wrote. These helpers write the words themselves, from
the values, so the words cannot contradict them:

| Helper | Gives |
|---|---|
| `#direction("slope")` | "rose", "fell" or "did not change", from the sign. "did not clearly change" when the value's [interval](#values-with-their-interval) includes zero |
| `#comparison("a", "b")` | "higher than", "lower than" or "the same as". Both need the same unit |
| `#change("before", "after")` | "rose by 12%", "fell by less than 1%" or "did not change". `digits:` sets the decimals, and `percent: false` gives the difference in the values' unit. A percentage needs a first value above zero and no negative value |

```typst
The pooled reading #direction("slope") by #metric("slope", unit: auto).
Sensor gamma was #comparison("range_gamma", "range_alpha", words: ("more variable than", "less variable than", "as variable as")) alpha.
```

`words:` gives other wording in the same order. Each phrase cites its metrics and is an
anchor, and its words are in the results lock, so data that turn "rose" into "fell" show
as a change to accept.

The words use the values as printed, so what looks equal is called equal. `#comparison`
and `#change` do not look at uncertainty. A percentage is worked out from printed values
and has no known-answer test. If it matters, let a step compute it.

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

### Values with their interval

What belongs to a value is a row of its own in any metrics table. Its key is the value's
key, a dot and one of these names:

```
slope	0.346	a.u./day	OLS slope of reading on day	-
slope.low	0.297	a.u./day	Lower end of the 95% confidence interval	-
slope.high	0.396	a.u./day	Upper end of the 95% confidence interval	-
slope.level	95	%	Level of the interval	[0,100]
slope.n	126	-	Number of readings	int >=3
```

`slope.p` and `slope.test` are possible too. `#estimate("slope", unit: auto)` prints what
is there and cites all of it: "0.346 a.u./day (95% CI 0.297 to 0.396, *n* = 126)".
`interval: "credible interval"` replaces "CI".

- `mpdf verify` fails when a value lies outside its interval, or when their units differ
  (`estimate`).
- A note (`estimate-alone`) names a value that has an interval, when the paper never
  shows it.
- A `#claim` test cannot use these keys, because Typst reads the dot as something else.

The example's interval comes from `analysis/slope_interval.awk`. `kat/oracle.awk` works it
out in another way, and `kat/line/metrics.tsv` by hand.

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
* `mpdf verify` notes cited metrics that have no description.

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

1. `mpdf references` asks the DOI resolver (doi.org, content negotiation,
   covering Crossref, DataCite and mEDRA DOIs) for each new DOI's metadata. It
   saves the fields a bibliography needs in `manuscript/references.json`.
   A DOI that does not resolve fails here. This is the only step that needs
   the network, so commit the snapshot: builds stay offline and
   deterministic, and a reviewer can diff the metadata.
2. A build makes the bibliography as a recorded step. It checks each
   DOI's first author, year and title fragment against the expectation in
   the TSV, so a real DOI that points to the wrong work fails the build. The
   title fragment matters because author and year often collide (the same
   author publishing twice in a year); it is matched ignoring case,
   punctuation and markup:

   ```
   bibliography: line 9: retro2018: the registry title of 10.5555/merklepdf.test.3 is
     'A retracted test record', which does not contain 'an unrelated title'
   ```

   Then it writes `build/references.yml` (Hayagriva) from the registry metadata alone.
3. `#verified-bibliography()` places that file and cites it like any
   artifact, so `mpdf verify` checks that it is current, unaltered and built
   by a successful step. Verify fails if the document has any other
   `#bibliography`.

Cite with `@key` as usual. Works without a DOI (web pages, some software)
can go in a hand-written file:
`#verified-bibliography(extra: "/manuscript/extra.yml")`. Cited entries from
it are listed as not verified, and `MPDF_UNVERIFIED_REFS=error` makes them
fail. The summary line counts the verified ones:
`… 3 reference(s) (3 DOI-verified, 0 retracted) …`.

**Retractions and other notices.** The snapshot also keeps the update
notices the registry links to each work (Crossref's `updated-by`, which
includes Retraction Watch data). `mpdf verify` fails when the paper cites a
retracted work (also partial retractions, withdrawals and removals), warns
on an expression of concern, and notes corrections and addenda:

```
verify: FAIL: reference retro2018 (10.5555/merklepdf.test.3) has been retracted: retraction notice 10.5555/merklepdf.notice.2 (2020-6-1)
verify: note: reference wilkinson2016 (10.1038/sdata.2016.18) has an update notice (addendum): 10.1038/s41597-019-0009-6 (2019-3-19); check it does not change what you cite it for
```

The second line is real: the FAIR principles paper the example cites has a
2019 addendum. `MPDF_RETRACTED=warn` reports a retraction without failing,
for a paper that discusses the retracted work. Notices appear after
publication, and the snapshot is offline, so re-check from time to time
with `mpdf references --refresh`, which re-fetches every DOI. An entry saved
before notices were recorded is re-fetched by `mpdf references`. A
retraction also shows in the results lock (`doi:… (retracted)`).

**Supporting passages.** `#cited` is a citation that also records the text it relies on:

```typst
common rules for reproducible work #cited(<sandve2013>,
  passage: "For Every Result, Keep Track of How It Was Produced", where: "Rule 1")
```

`where:` is printed in the citation, and the passage is not. The author sees it as a
tooltip in the HTML, in `summary.passages` of `build/verify.json`, and in the results
lock. **Nothing compares the passage with the source**: an agent can still invent one.
It gives the author something exact to look up. The summary counts the references
without a passage; that is not a finding.

**Unused entries.** A reference listed in `references.tsv` but never cited
is a warning (`reference-unused`), unless the paper prints the whole list
with `#verified-bibliography(full: true)`.

What it proves: each cited work exists in a DOI registry, matches its
expected first author, year and title, and has not been retracted (as of
the last snapshot). What it does not prove: that the work
supports the sentence that cites it. That still needs a reader.

## Data and value contracts

**Input schema.** A dataset may carry a contract, named by `schema` in
`mpdf.toml` (`data/sample_readings.schema` for `data/sample_readings.csv`).
`mpdf` checks it *before* the CSV is registered, so data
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

A dataset without a `schema` in `mpdf.toml` is registered unchecked. With
`mpdf build --data other.csv` (`make DATA=other.csv`), the contract is
`other.schema`, if there is one. A change
to the data's shape then needs a deliberate change to the schema, visible
in review.

**Metric limits.** The fifth column of a metrics table declares bounds the
value must meet: `int`, `>=N`, `>N`, `<=N`, `<N`, and intervals such as
`[0,1]`, `(0,1]` or `[0,)`, separated by spaces (`int >=1`). The example
queries declare counts as `int >=1`, standard deviations and ranges as
`>=0`, and R² as `[0,1]`. `mpdf verify` checks every metric in the
manifest on every build, cited or not, and malformed limits fail when the
manifest is built:

```
verify: FAIL: metric 'extra_r' = 1.4 breaks its limit [0,1] (limits: [0,1], from lim)
```

These are claims that need no sentence: an R² of 1.4 or a count of
`varies` is a bug whatever the text says. The HTML tooltip of each value
shows its limits.

## Output hygiene

`mpdf verify` also checks the rendered document:

* **Typst warnings are errors.** An unknown font, a missing glyph or any
  other warning from the compiler fails, with its location
  (`Typst warning at manuscript/paper.typ:111:12: unknown font family: nosuchfont`).
* **Alt text.** Every image needs alt text: pass `alt: "..."` to
  `#verified-fig`, describing what the figure shows.
* **Every figure and table is referenced.** Each needs a label and an
  `@label` reference in the text. `#cited-values(label: <tab:values>)`
  labels the generated table.
* **Fonts are embedded.** When `build/<doc>.pdf` exists (`MPDF_PDF`
  overrides the path), `pdffonts` (poppler-utils) must list every font as
  embedded. Without `pdffonts` this is a note.

`MPDF_HYGIENE=warn` reports these without failing, and `off` skips them.

## Known-answer tests

merklepdf proves *where* a number came from, not that the code computed
the right thing. If a step divides by `n` where it should divide by
`n - 1`, the gate still certifies the wrong value. `mpdf kat` (also run by
`mpdf verify`) tests the analysis steps themselves:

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
* **The real steps.** The tests run the project's unchanged `mpdf.toml` in
  a throwaway copy, with the fixture as its dataset, so they test exactly the
  code the paper uses.
* Numbers must agree to the precision the step prints (half a unit in its
  last digit), unless a third column gives a tolerance.

The report, `build/kat.json`, lists every check and the metric keys that
passed one. `mpdf verify` fails if a check failed, and notes cited metrics
that no test covers (`MPDF_KAT=error` fails on them, `off` skips this). The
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
reference's DOI, each literal with its reason, the words of each phrase,
`#interpretation[]` and `#statement[]`, each cited passage, the strict sections, and the SHA-256 of each file a Methods
statement names. It is committed with the paper.
`mpdf verify` fails when the paper no longer matches it, and says exactly
what changed:

```
verify: FAIL: results lock: changed: metric mean: 14.79 a.u. -> 14.792 a.u.
verify:   review the changes; if they are intended, run 'mpdf accept' to update manuscript/paper.lock
```

If you, a collaborator or an AI changes a query, a script or the data, the
changes to the paper's results become a visible step in review, not a side
effect. `mpdf accept` writes the lock, and only when every other check
passes. `MPDF_LOCK=warn` reports without failing; `off` skips the check.
Figures are locked by SHA-256 of their bytes, whatever the store's hash, so
a different gnuplot or font also shows up as a change (see
[Pinned toolchain](#pinned-toolchain-byte-identical-output-across-machines)).

### What only the author can judge: `mpdf review`

The checks show that a number, a test or a reference exists. Whether the sentence says
the same is for a person to decide. `mpdf review` runs `mpdf verify`, then lists each
sentence with what stands behind it, and what to ask:

```
Claims (1): does each test say what its sentence says?

  The sensors drift in the same direction.  [page 1, Results]
      test slope_alpha > 0 and slope_beta > 0 [slope_alpha=0.347 a.u./day, slope_beta=0.196 a.u./day]

Citations (1): does the work say this? Compare each passage with it

  It follows common rules @sandve2013.  [page 1, Introduction]
      cites sandve2013: "For Every Result, Keep Track of How It Was Produced" (Rule 1)
```

What needs the most judgement comes first: interpretations, statements and sentences
with nothing behind them, then claims, citations and typed numbers, then the title,
captions and descriptions. Sentences with values come last, since a value does not
prove the rest of its sentence.

- It works when `mpdf verify` passes, and also when only your approval of the results is
  missing, so that you can read before you run `mpdf accept`. It changes nothing.
- It names what it cannot list, such as the text of a table made by hand.
- The same list is in `build/review.txt`, with the hash of each file the paper is made
  from. An author [signs that text](#signing-the-paper-mpdf-sign), and from then on
  `mpdf review` lists only what is new. `--all` lists everything.

### Signing the paper: `mpdf sign`

A paper with an author list is a draft until every author on it has signed it, and any
later change makes it a draft again. The paper says so under its title and in the footer
of every page: "Draft: not signed by its author", or "Signed by Ada Lovelace, 2 January
2027".

**Set it up once:**

1. Make an SSH key with a passphrase, for signing papers only:
   `ssh-keygen -t ed25519 -f ~/.ssh/mpdf`. With a hardware key, use `-t ed25519-sk`: each
   signature then needs a touch.
2. Add a line to `manuscript/paper.authors` with an ID of your choice (one word), the
   content of `~/.ssh/mpdf.pub`, and your name:

   ```
   ada ssh-ed25519 AAAAC3Nza... Ada Lovelace
   ```

   In a paper started before 0.5.0, also add `authors = "manuscript/paper.authors"` under
   `[paper]` in `mpdf.toml`, and copy `manuscript/mpdf.typ` and `manuscript/style.css`
   from a folder made by `mpdf init`.
3. Protect that file, for example with a code owner and a rule on your repository.
   Whoever can change it decides who signs.

**Then, when the paper is ready:**

```sh
mpdf sign --key ~/.ssh/mpdf
```

It runs `mpdf verify`, shows the [review](#what-only-the-author-can-judge-mpdf-review),
and signs once you type your name. If you have signed before, you see only what is new.
Commit `manuscript/paper.review` (what was signed) and `manuscript/paper.signatures/`
with the paper. Your co-authors then sign the same text. If the paper changes first,
everyone signs again.

- It refuses while `mpdf verify` fails or results are not accepted, without a terminal,
  and with a key that is not in the list or has no passphrase (`--unprotected-key` allows
  that). It never asks `ssh-agent`, which could sign without you.
- A signature covers `mpdf.toml`, the text, its helpers and style, the author list, the
  results lock, the reference list and all results. It does not cover the versions of the
  tools, so co-authors can use different computers.
- `mpdf verify` rejects a wrong signature (`signature`), and a paper that does not show
  its state (`sign-state`). A draft is only a note (`unsigned`), so that you can work.
  Use `mpdf verify --signed` before you submit, and in CI, to make it an error.

**Check a signature without mpdf:**

```sh
sig=manuscript/paper.signatures/ada.sig
sed '/^-----BEGIN/,$d' $sig > statement
sed -n '/^-----BEGIN/,$p' $sig > signature
ssh-keygen -Y verify -f manuscript/paper.authors -I ada -n mpdf -s signature < statement
sha256sum manuscript/paper.review    # the hash in the statement (macOS: shasum -a 256)
```

**What a signature does not show:**

- **It is only as good as the key.** Whoever can use the key can sign. An AI agent that
  runs as you can read your files, and can imitate a terminal. The passphrase or the
  touch is what stops it, so never give it the passphrase.
- **Whoever can change the repository can change the author list**, and sign with keys of
  their own. The HTML shows the fingerprint of each key: compare it with one that the
  author has published elsewhere.
- The date is what the signer's computer said.
- It shows that the author approved the text, not how carefully they read it.

### Relaxed checks show

Six settings make `mpdf verify` weaker: `MPDF_LINT`, `MPDF_COVERAGE`,
`MPDF_HYGIENE`, `MPDF_KAT`, `MPDF_RETRACTED` and `MPDF_LOCK`. A paper made with one of them says so:

- every page of the PDF, and the top of the HTML, has a line such as
  "Relaxed checks: prose lint (warn)";
- the last line of `mpdf verify` ends with it, and `build/verify.json` has a list,
  `relaxed`;
- the results lock gets a line for it, so `mpdf verify` fails until the author runs
  `mpdf accept` with the same setting, and again when the setting is gone. The
  exception is `MPDF_LOCK`, which decides whether the lock is looked at.

A paper started with an older version needs the present `manuscript/mpdf.typ` to
show the line. Until then there is a warning (`relaxed`).

## Feedback loop for AI agents: `verify --json`

[AGENTS.md](rust/template/AGENTS.md) is the guide for the agent: the rules, this loop, how to
add a value, a figure or a reference, and what to leave to the author, such as
`mpdf accept`. `mpdf init` puts it in every new paper. Tools that read another file
name need a pointer to it. For Claude Code, that is a file `CLAUDE.md` with the
line `@AGENTS.md`.

The guide asks; it does not enforce. An agent that ignores it can still run
`mpdf accept`, so look at what changed in `manuscript/paper.lock`.

Every check above reports through one structured channel, so an agent
drafting the paper can read the problems and fix each one directly, instead
of parsing text output. The loop is:

```sh
mpdf verify                     # build, run every check, write build/verify.json
jq -r '.findings[] | select(.severity == "error")
       | "\(.check) \(.key) p\(.page // "-"): \(.message)\n  fix: \(.hint)"' build/verify.json
# fix each finding at its key, run mpdf verify again, until .ok is true
```

`mpdf gate --json` runs only the checks, writes the report to stdout (the human
messages go to stderr), or with `--json=FILE` to a file. `mpdf verify` and
`mpdf accept` always write `build/verify.json`. **`mpdf verify` runs the
build itself**, so a failure at any stage still ends in that file with a
finding saying what to fix. That covers a dataset that breaks its contract,
a reference that does not match the registry, malformed metric limits and a
step whose command fails. Those checks run before the document exists, and
they write their findings to `build/findings/`; when the build fails, the
report holds only those findings, since the paper cannot be checked
against a failed build.

```json
{
  "schema": "merklepdf/verify-v1",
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
inside `mpdf.typ`).

### Unknown keys

A mistyped or invented key is the most common error an agent makes, so every
place a key is looked up lists the valid keys when one is missing. The
compile error reads

```
mpdf: unknown metric 'slope_alfa' (not in build/provenance.json); did you mean 'slope_alpha'?; known: intercept, mean, n_days, ..., slope_alpha, slope_beta, slope_gamma
```

and the finding repeats it in structured form, so an agent does not have to
parse the message:

```json
{ "severity": "error", "check": "compile", "key": "manuscript/paper.typ:68:27",
  "message": "mpdf: unknown metric 'slope_alfa' ...",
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
are found by searching the document source. If `mpdf verify` stops because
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
  (a mistake in `mpdf.toml`)
* settings: `relaxed` (the paper cannot show that a check is relaxed)
* `reproduce`: only in `build/reproduce.json`

## The writing loop: watch and verify

There are two speeds, and only the slower one counts:

| | `mpdf watch` | `mpdf verify` |
|---|---|---|
| What runs | one process, kept open: the document and fonts stay in memory. Steps that need it run again in the background | the build (only the steps whose inputs changed), the known-answer tests and every check |
| After an edit to the paper | about 0.1 s (0.3 s in the browser) | about 1 s |
| Checks | all of them | all of them |
| Output | `build/preview/`, marked "Preview: not verified" on every page | `build/paper.pdf` and `build/paper.html`, recorded in the store |

The times were measured in this repository's container on the sample paper
(4 CPUs). Use `watch` while drafting, and `verify` before you trust or share the
result:

```sh
mpdf watch                   # http://127.0.0.1:3000 and build/preview/paper.pdf
mpdf watch --port 8080       # or --no-serve: files only, no web page
```

The page shows the paper with the findings above it. An agent can read the same
findings from `build/preview/draft.json`. The draft is outside the provenance
store: nothing about it is recorded, and its pages carry a banner, so it cannot
be mistaken for the verified paper. See [rust/PORT.md](rust/PORT.md) for the
details.

What makes `mpdf verify` fast:

* **Parallel steps.** Independent steps run at once, by default as many as there
  are CPUs (`-j 1` runs one at a time). The PDF, the HTML and the evaluation of
  the document for the checks (`build/facts.json`) are three Typst runs at the
  same time. The evaluation is removed at the start of every `verify`, so a
  failed build cannot leave an old one behind. A serial and a parallel build
  give identical bytes (`make test` checks this).
* **Skipped checks.** The data contracts and known-answer tests run again only
  when something they read has changed.
* **Memoization.** A step whose action hash already succeeded is
  relinked from the store without running. Changing the paper and changing
  it back costs nothing.

## Checking the record independently: `bin/audit`

`mpdf verify` is run by the author, and is the program that writes the
record. `bin/audit` is a separate script that shares none. It is for anyone
who wants to check a project, or a crate they were sent, without rebuilding it:

```sh
bin/audit                 # this project
bin/audit path/to/crate   # a crate made by `mpdf crate`
```

It needs `sh`, `awk`, `sqlite3` 3.37 or newer, and the hash tool of the store
(`b3sum`, or `sha256sum`/`shasum`). It does not need Typst, gnuplot or
`mpdf`. It only reads. It starts at the two papers, follows the steps back to the
data, and checks that:

* every stored file has the hash it is recorded under;
* every step succeeded, and its command, inputs, outputs and settings are the
  ones its action hash was made from;
* the manifest is the one the papers were built from, and agrees with the
  database and the metrics tables;
* every value and figure marked in the HTML is the one in the manifest;
* the two hashes of the whole, `dag_root` and `lineage_root`, are right;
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
store for this. Steps last run by an older version have none until they run again.

### One hash for the whole history: `lineage_root`

`build/provenance.json` holds two hashes that each stand for the whole paper's
results:

| Value | Question it answers | Covers |
|---|---|---|
| `dag_root` | Are these the same results? | The key and hash of every published result |
| `lineage_root` | Were they made in the same way, from the same data? | The same, and every step behind them: commands, settings, tool versions, data, source files and outputs |

If a command changes and its result does not, `dag_root` stays the same and
`lineage_root` changes. Runs that are no longer behind a result do not count.

**To publish it,** give the full value somewhere you cannot quietly change later,
such as a preprint, a registration or a signed git tag. The HTML shows it at the
top. The PDF does not, because the value includes tool versions, and the PDF
would then differ between computers that otherwise give the same bytes. To print
it anyway, add `lineage-root` to the `#import` line of the paper and write
`#lineage-root()`.

**To check it,** run `bin/audit` on the project or the crate. It works the value
out on its own, reports a problem if the record names another, and prints it:

```
audit: lineage_root 36ee990c0286cae0df96136f73a8a587ea2a5d70a292caa0e6b73888722d9874
```

Compare all of it with the published one. If they are the same, so is the history.

**What it does not cover:** the text of the paper, which is compiled after the
manifest is written, and who made the record or when. The place where you publish
the value can show who and when.

## Determinism notes

* PDF: `SOURCE_DATE_EPOCH=0` and `--creation-timestamp 0` fix the document
  date and ID. `--ignore-system-fonts` with a pinned `--font-path`
  (DejaVu, auto-detected; override with `FONT_DIR=…`) keeps a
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

## Licence

merklepdf is under either of the [Apache License 2.0](LICENSE-APACHE) or the
[MIT licence](LICENSE-MIT), as you prefer. Unless you say otherwise, what you
contribute is under both.

The files that `mpdf init` writes are under
[MIT-0](rust/template/LICENSE): use them in your own work without a notice. Your
paper, data and scripts are yours.

`THIRD-PARTY.html` in each release has the licences of the packages and fonts
inside the program. One of these fonts, `NewCM10-Regular`, is under the GPL with
an exception that lets unchanged copies be part of a program like this one, and of
any document.
