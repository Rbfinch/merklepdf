# Provenance PDF (`prov-pdf`)

A small reproducibility engine for scientific publishing. It compiles a Typst
manuscript into a **deterministic PDF and HTML5** pair. Every number and
figure in the manuscript is bound to a content hash in a provenance DAG
stored in SQLite, and the build **fails** when a citation is stale, comes
from a failed step, is corrupted, or traces back to a different dataset.

The pipeline is POSIX `sh`, a Makefile, `sqlite3`, `jq`, `gnuplot` and
`typst`. There are no Python or Node toolchains and no daemons.

```sh
make doctor        # check tools, fonts and the store's hash algorithm
make               # data -> TSV -> SVG -> manifest -> build/paper.pdf + build/paper.html
make verify        # consistency gate on the manuscript's <prov-ref> citations
make watch         # rebuild + verify on every save (entr)
make watch-paper   # fast loop for prose, CSS and layout edits only
make crate         # RO-Crate 1.1 package in dist/crate/
make test          # end-to-end tests (determinism, drift, corruption, ...)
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
     └─ queries/summary_stats.sql ─▶ build/summary_stats.tsv ────────────────────────────┤
                                                                                         ▼
                              bin/emit-manifest ──▶ build/provenance.json ──▶ typst ──▶ paper.pdf / paper.html
                                                                                         │
                                                                bin/verify-manuscript ◀──┘ (<prov-ref> markers)
```

* **`bin/cas-put`** runs one step. It hashes every declared input, then derives
  `action_hash = H(step, argv, input hashes, params)`. It runs the command
  with stdout captured and stores the output read-only (`chmod 444`) at
  `.cas/objects/<2 hex>/<hash>`. The working path in `build/` becomes a
  relative symlink to that object. Finally it records the execution, edges,
  params and ref in a single SQLite transaction. An action that already
  succeeded is relinked from the CAS without running again. A failed command
  is recorded with its exit code and publishes nothing.
* **`schema/init.sql`** defines the store (`provenance.db`, WAL mode, `WITHOUT
  ROWID` tables keyed by 32-byte BLOB hashes): `artifacts`, `executions`,
  `edges` (`in`: artifact→execution, `out`: execution→artifact), `params`,
  `refs`, `metrics`, plus the recursive views `v_lineage`, `v_roots` and
  `v_upstream_exec`.
* **Hash algorithm**: chosen once per store and pinned in `meta.hash_algo`.
  The default is BLAKE3 when `b3sum` is installed and SHA-256 otherwise
  (`sha256sum` or `shasum -a 256`). Set `PROV_HASH=sha256` before the first
  build to choose SHA-256 explicitly. One store never mixes algorithms, and
  if the pinned tool is missing the tools refuse to run.
* **`bin/emit-manifest`** writes `build/provenance.json`. It maps logical keys
  (`fig1`, `summary_stats`, ...) to hash, action hash, CAS path and dataset
  root, and holds every scalar metric. Keys are sorted and there are no
  timestamps, so the file is byte-identical whenever the DAG is.
* **`manuscript/prov.typ`** provides `#metric("key")`,
  `#verified-fig("key", [caption])` and the `paper` template. Each helper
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
  - all citations share **one** dataset root;
  - every image figure carries a marker.
* **`bin/build-crate`** (`make crate`) copies the papers, the manifest, a
  `.backup` snapshot of the store, the sources, and every intermediate blob
  into `dist/crate/`. It also writes `ro-crate-metadata.json`, with one
  `CreateAction` (instrument, object, result) per current step.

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
