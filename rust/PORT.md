# mpdf: reference, and history of the port

`mpdf` is one Rust program. It replaced a set of shell scripts and Make rules
with the same results. This document has the file format, the live draft and the
tests, and then the history of the port. For everything else, see the
[README](../README.md).

```sh
cd rust && cargo build --release    # rust/target/release/mpdf
```

It needs Rust 1.92 or newer and a C compiler, and takes 5 to 6 minutes the first
time. `--no-default-features` makes a program of about 4 MB in about a minute. It
lacks only `watch`, which needs Typst linked as a library.

## `mpdf.toml`

| Table | Field | Meaning |
|---|---|---|
| `[paper]` | `source` | The Typst document |
| | `inputs` | Other files it reads (published outputs are added by themselves) |
| | `references` | Optional list of DOIs; the snapshot is the `.json` next to it |
| `[dataset.KEY]` | `file`, `out` | The raw file and its working path. `KEY` is the citation key |
| | `schema` | Optional data contract |
| | `type` | Media type, `text/csv` if left out |
| | `sort_rows` | `true` puts the rows in a standard order first, so that their order does not count |
| `[tool.NAME]` | `version` | The command that prints the version |
| | `word` | Keep only this word of it, from 1 |
| `[step.NAME]` | `run` | The command, always as a list. A pipeline is `["sh", "-c", "..."]` |
| | `stdin`, `inputs` | Every file it reads |
| | `tools` | Tools whose versions are recorded |
| | `isolate` | `false` runs it in the project's folder, not in one that holds only its inputs |
| | `params` | Other recorded values, as text: `{ seed = "1" }` |
| | `out` | `{ path, key, type, metrics }`, or a list of them |

An output without `key` is not published. `type` is
`application/octet-stream` if left out, so give figures theirs.
`metrics = true` makes the rows of a table available to `#metric()`. The order
of the steps follows from the paths they read and write.

All mistakes in the file are reported together, before anything runs, each with
its line and the nearest valid name. They are also findings (`config`) in
`build/verify.json`.

## Converting a project

Earlier versions described each step in a `.mk` file. `make` refuses to run while
one is left in `data/`, `queries/`, `plots/` or `analysis/`. For each file:

| In the `.mk` file | In `mpdf.toml` |
|---|---|
| `-s plot:fig2` | `[step."plot:fig2"]` |
| the command after `--` | `run`, one list item per word, without the shell's quotes |
| `-I FILE` | `stdin` |
| each `-i FILE` | `inputs` |
| `-p 'gnuplot=$(GNUPLOT_V)'` | `tools = ["gnuplot"]`, with `[tool.gnuplot]` once |
| other `-p K=V` | `params` |
| `-o PATH -k KEY -m TYPE` | `out = { path, key, type }` |
| `PUBLISHED += PATH` | follows from `key` |
| `METRICS += PATH` | `metrics = true` |
| prerequisites, `$(THIS)`, `$(TOOLS)` | not needed |

The store stays as it is. A converted step whose words, inputs and settings are
the same as before is reported as cached, and does not run again. The exceptions
are the bibliography and the two papers, which run once more.

## Making a release

1. Set the version in `rust/Cargo.toml`, run `cargo build` so that `Cargo.lock`
   follows, and add a section to `CHANGELOG.md`. Merge that.
2. On GitHub, open Actions, Release, Run workflow, and enter the version. The
   workflow builds the three programs, tests each with `init`, `verify` and the
   end-to-end tests, and makes a draft release.
3. Read the draft, try a program from it, and publish it. This makes the tag.
4. For crates.io, open Actions, Publish to crates.io, Run workflow, and enter the same
   version. It tests the package made from the tag and uploads it, which is permanent.
   The token is the secret `CARGO_REGISTRY_TOKEN` of the environment `crates-io`.

`rust/third-party.sh` writes `THIRD-PARTY.html`, and stops when a new package has a
licence that `rust/about.toml` does not list.

The Linux programs are static, so they run on any distribution:
`cargo build --release --target x86_64-unknown-linux-musl`, with `musl-tools`
installed.

## Renaming an older project

Before version 0.1.0 the program was called `prov-pdf` and the project
Provenance PDF. `mpdf` stops when it finds one of these old names:

| Was | Is now |
|---|---|
| `prov.toml` | `mpdf.toml` |
| `manuscript/prov.typ` | `manuscript/mpdf.typ`, from this version |
| `#import "prov.typ"` in the paper | `#import "mpdf.typ"` |
| `"manuscript/prov.typ"` in `inputs` of `[paper]` | `"manuscript/mpdf.typ"` |
| settings such as `PROV_LINT` | `MPDF_LINT`, and so on |

The store, `provenance.db` and `.cas/`, stays as it is. Only the bibliography and
the two papers are made again.

## The live draft

```sh
mpdf watch                      # http://127.0.0.1:3000 and build/preview/paper.pdf
```

`watch` keeps the paper, the fonts and Typst's results in memory. After every
save it lays the paper out once, and that layout gives both the draft and the
facts for the gate. The browser page shows the paper with the findings above it.

| You change | What happens |
|---|---|
| The text, the styles, the lock or the DOI snapshot | The paper is laid out and checked again |
| Data, a script, `mpdf.toml` or the reference list | The steps that need it, the manifest and the known-answer tests run in the background, then the paper is checked again |
| Nothing (the same text saved again) | Nothing: content decides |

Options: `--port N`, `--no-serve`, `--no-build` (never run a step),
`--claim-marks`, `-j N`, `--data [KEY=]FILE`.

- **A draft is never verified.** It is marked on every page and stays in
  `build/preview/`. The store, `build/verify.json` and the results lock are not
  touched by it. Only `mpdf verify` can verify the paper.
- **When the paper does not compile,** the page keeps the last good draft and
  says that it is older.
- **When the build fails,** its findings are shown, and also an error in the
  text, which `verify` would report only once the build is mended.

### `build/preview/draft.json`

It is replaced in one step after each check:

| Field | Meaning |
|---|---|
| `state` | `checking`, `building` (some results may be old) or `checked` |
| `verified` | Always `false` |
| `current` | Whether the draft PDF and HTML have the last edit |
| `files` | The SHA-256 of every file that matters, or `null` if it is missing |
| `report` | The findings, in the format of `build/verify.json` |

**A program that edits a file should wait** until `state` is `checked` and
`files` has the hash of what it wrote. The report then covers that edit.

### Limits of `watch`

- **The draft can read files that `[paper]` does not declare.** The build cannot, so
  the draft reports them as an error, in other words than `verify`.
- **A Typst package must already be on the computer.** `watch` downloads
  nothing: run `mpdf verify` once after adding a package.
- The draft always uses the pinned fonts. The gate's own evaluation in `verify`
  can also see the system's fonts, so a font that only the system has is a
  warning in the draft alone.
- If the installed `typst` is not the version linked into `mpdf`, `watch`
  says so at the start.
- Network drives may not report changes.

## Tests

```sh
mpdf verify                              # the tests copy the built project
cd rust
cargo test --release -- --include-ignored
GATE_CASE=lock cargo test --release --test gate -- --include-ignored   # some cases
AUDIT_CASE=forged cargo test --release --test audit -- --include-ignored
WATCH_CASE=lock cargo test --release --test watch every_edit -- --include-ignored
cd .. && make test                           # end to end
```

**Saved answers.** `rust/tests/expected/` holds the answers that the shell scripts
gave to every case, before they were deleted. The tests compare the program with
them. After a change that is meant to alter a message or a result:

```sh
make distclean verify                        # a store without earlier runs
cd rust && RECORD=1 cargo test --release -- --include-ignored
git diff tests/expected                      # every line must be intended
```

A changed `manuscript/`, `bin/` or `mpdf.toml` also changes the saved answers for
the RO-Crate, which lists those files.

# History of the port

The scripts are in the git history up to the merge of pull request #3. In this
part, "the shell version" and names such as `cas-put` mean those scripts, and the
commands are those of the time. So are the names: `prov-pdf` is now `mpdf`,
`prov.toml` is `mpdf.toml`, and Provenance PDF is merklepdf.

| Stage | State |
|---|---|
| Trial of Typst as a library | Done |
| 1. The store and `cas-put` | Done |
| 2. A step runner configured by `prov.toml` | Done |
| 3a. The manifest and the gate | Done |
| 3b. Known-answer tests, data contracts, references and RO-Crate | Done |
| 4. Preview and checking in one open process | Done |
| 5. A small, independent shell verifier | Done |
| 6. Retire the scripts | Done |
| 7. Name, licence, downloads and first release | Done |

### Stage 1: the store and `cas-put`

`prov-pdf put` takes the same options as `bin/cas-put` and writes the same
records to the same store. The shell script is still the default. To use the
Rust program:

```sh
cd rust && cargo build --release && cd ..
make ENGINE=rust all verify
```

Add `--no-default-features` to the build for a much
smaller build of about 4 MB, made in about a minute. It lacks only `watch`
and the trial's commands, which need Typst linked as a library.

Either version can reuse what the other stored, so switching rebuilds nothing.

#### How it was checked

- **Side by side.** The same steps run under both versions, and the tests
  compare every table (without timestamps), the objects and their modes, the
  links, messages, exit codes and findings. The cases include odd file names,
  failures, SHA-256 stores and older stores. Each version then repeats the
  other's steps, and must find them cached.
- **Under load.** 16 processes, half of each version, create and fill one
  store together.
- **Whole project.** All 171 end-to-end tests pass with either engine. The
  PDF, HTML and manifest are byte-identical.

#### Speed

Medians on 4 cores, on the sample project:

| | Shell | Rust |
|---|---|---|
| A step that is cached | 45 ms | 4 ms |
| A new step that does almost nothing | 74 ms | 6 ms |
| `make -B all` with every step cached | 435 ms | 275 ms |

This is the cost around a step. The step's own work, such as a long analysis,
takes as long as before.

#### Differences from the shell version

Better in the Rust version:

- The recorded hash of an input always describes the stored copy, even if the
  file changes while it is read.
- A run and the working paths it publishes are recorded in one transaction.
- Links are correct for absolute paths, and for paths with `.` or `..` inside.
- An input whose name starts with `-` works.
- Two processes cannot both update an older store.
- Input names with a tab or a newline are refused, because the hashed text
  uses those characters as separators.

Different:

- **Shell built-ins.** The shell script runs its own `echo`, `printf` and `:`.
  The Rust program runs the programs of that name on `PATH`. `echo` with
  backslashes can print different text, and `:` alone is not found. Use
  `sh -c '...'` when a step needs shell behaviour.
- Arguments must be valid UTF-8.
- A command ended by a signal is not followed by the shell's own message, such
  as "Killed". The exit code is the same.

Kept as it was at first, and corrected after version 0.2.0:

- A step that is not repeatable, once rerun because an object was lost, was
  never cached again. Now its new outputs replace the old ones in the record.
- An input that changed while the step ran was not noticed. Now the step fails
  and nothing is published. An input is read again only when its size, its times or
  its place on the disk changed.

While the shell scripts share the store, a new store uses BLAKE3 only where
`b3sum` is installed, although the Rust program does not need it.

Not tested: macOS.

### Stage 2: the step runner

`prov-pdf build` and `prov-pdf verify` replace `make` and `make verify` for
daily work. They read `prov.toml` and need no Make. From the project's root:

```sh
prov-pdf build                      # everything, up to the PDF and HTML
prov-pdf build build/fig1.svg       # one output and what it needs
prov-pdf verify                     # build, known-answer tests and the full gate
prov-pdf list steps                 # or: published, metrics
```

Options: `-j N`, `--data [KEY=]FILE`, `--claim-marks`. Exit code 1 means the
build or the gate failed, and 2 that the command was wrong.

#### How it differs from Make

- **Content decides, not file times.** Touching a file or editing a comment in
  `prov.toml` runs no step again. The data contracts and known-answer
  tests are skipped when nothing they read has changed.
- **Independent steps finish after a failure,** so one run reports every
  failing step. The paper is not made.
- **Output appears step by step, when each step ends.** It is also in
  `build/build.log`. A long step shows nothing while it runs.
- **Known-answer tests** also run again when a tool version changes. With
  several datasets, they replace the first one in the file.
- Two runs in one project take turns. This does not include `make`, so do not
  run both at once.

#### How it was checked

- **Same as Make.** Built by one, every step is up to date for the other, in
  both directions. The references, PDF, HTML, manifest, `kat.json` and
  `verify.json` are identical. This was repeated with claim marks, another
  dataset and a pinned toolchain. The same test fails when `prov.toml` and the
  `.mk` files describe different steps. `make test` does not run it.
- **The runner.** What reruns after each kind of change, failures and their
  findings, several outputs and datasets, one worker against eight, two runs at
  once, and a run that was killed.

#### Speed

Medians on 4 cores, on the sample project:

| | `make` | `make ENGINE=rust` | `prov-pdf` |
|---|---|---|---|
| Build, nothing to do | 32 ms | 32 ms | 27 ms |
| Build after editing a query | 1.44 s | 1.14 s | 1.20 s |
| Build from scratch | 1.66 s | 1.18 s | 1.14 s |
| Verify, no change | 1.30 s | 1.34 s | 1.18 s |

These were measured before stage 3a, which has newer figures.

### Stage 3a: the manifest and the gate

`prov-pdf build` writes the manifest itself, and `prov-pdf verify` decides with
the Rust gate. `make verify` still uses the scripts unless you ask otherwise:

```sh
prov-pdf verify                       # the Rust gate decides
prov-pdf verify --both                # also run the shell gate; fail if they differ
prov-pdf accept                       # as make accept: record what the paper shows
make ENGINE=rust GATE=rust verify     # the Rust steps, manifest and gate under make
```

Use `--both` before you submit a paper, for as long as the scripts exist. If
the gates differ, the paper fails with a `gate` finding that shows the first
difference. The shell version's report is in `build/verify.shell.json`.

`prov-pdf manifest` and `prov-pdf gate` take the options of `bin/emit-manifest`
and `bin/verify-manuscript`. All settings (`PROV_LINT`, `PROV_KAT` and so on)
work as before. The gate still calls `typst` to evaluate the document and
`pdffonts` to list its fonts, but needs no `jq`, `sqlite3` or hash tool.

#### How it was checked

- **Every check, seen failing.** Each of 114 cases breaks a copy of the project
  in one way, or changes a setting. Both gates must then give the same report,
  messages, lock file and exit code, byte for byte. The test fails if any check
  id in the shell gate's list was never triggered.
- **The manifest.** The file, the `metrics` table, the messages and the
  findings are compared for the sample project, odd characters and every kind
  of mistake.
- **`--both`.** Agreement on good papers, bad papers and failed builds. A shell
  gate altered to miss a problem, or to invent one, is noticed.
- **Whole project.** All 172 end-to-end tests pass with the shell version, with
  `ENGINE=rust GATE=rust`, and with BusyBox.

These comparisons cannot find a fault that both gates share. They did find one
in the shell gate, now fixed: a long `#literal[...]` with formatting or an
apostrophe never matched its results lock, even straight after `make accept`.

#### Speed

Medians of 9 runs on 4 cores, on the sample project:

| | Shell | Rust |
|---|---|---|
| The manifest | 144 ms | 7 ms |
| The gate, with the document already evaluated | 218 ms | 20 ms |
| Verify, no change: `make`, then with `ENGINE=rust GATE=rust` | 1.12 s | 0.87 s |
| Verify, no change: `prov-pdf verify` | | 0.81 s |
| Verify, no change: `prov-pdf verify --both` | | 1.10 s |

Most of what remains is Typst evaluating the document.

#### Differences from the shell version

- The control character U+0001 in a metric's description or unit is kept. The
  shell version writes the text `u0001`.
- When the store, the manifest or a report is damaged, the message is this
  program's own, not one from `jq` or `sqlite3`.
- If `typst` is missing, that is a finding in the report. The shell version
  stops without one.

### Stage 3b: contracts, known answers, references and RO-Crate

`prov-pdf build` and `prov-pdf verify` now check data contracts and run the
known-answer tests themselves. Two commands are new:

```sh
prov-pdf references             # ask the DOI registry about new references
prov-pdf references --refresh   # about all of them: new retractions, corrections
prov-pdf crate                  # build, then write the RO-Crate to dist/crate
```

`make ENGINE=rust` uses all four parts as well. `prov-pdf check-data`, `kat`,
`references` and `crate --no-build` take the arguments of the scripts they
replace.

What `prov-pdf` still needs, besides the tools of your own steps:

| Tool | For |
|---|---|
| `typst`, `pdffonts` | The paper, and its fonts |
| `awk` | `kat/oracle.awk`, which must stay independent of this program |
| `curl` | `prov-pdf references` only |
| `jq` | The bibliography, when it is first built or its list changes |

The bibliography is a recorded step that runs `bin/make-bibliography`. Making it
in Rust would change its action hash, so `make` and `prov-pdf` would no longer
share results. That waits for stage 6.

#### How it was checked

Each part is compared with its script: files, messages, findings and exit code.

- **Contracts.** Every rule and every mistake in a schema, up to 130 problems
  in one file, odd line endings and quotes, and 600 generated CSV files.
- **Known answers.** Right and wrong answers of each kind, a pipeline that
  fails, and copies built by `make` and by `prov-pdf`.
- **References.** 32 kinds of answer from the registry, good and bad. The
  answers are local files, so no test uses the network.
- **RO-Crate.** Every file, with BLAKE3 and SHA-256 stores. The copy of the
  database is compared by its content.
- **Without the tools.** `prov-pdf verify` passes, with contracts and
  known-answer tests run again, when `jq` and the hash tools cannot be used.
- **Whole project.** All 189 end-to-end tests pass with the shell version, with
  `ENGINE=rust GATE=rust`, and with BusyBox.

#### Speed

Medians of 5 runs on 4 cores, on the sample project:

| | Shell | Rust |
|---|---|---|
| The data contract | 89 ms | 7 ms |
| Known-answer tests, built by `prov-pdf` | 356 ms | 55 ms |
| Known-answer tests, built by `make` (with `ENGINE=rust` for Rust) | 781 ms | 210 ms |
| References, nothing new | 55 ms | 5 ms |
| RO-Crate | 125 ms | 15 ms |

A whole verify changes little: 0.75 s with `prov-pdf`, 0.80 s with
`make ENGINE=rust GATE=rust` and 1.03 s with `make`. Typst takes most of it, and
the known-answer tests run beside it.

#### Differences from the shell version

- **The RO-Crate does not delete other files.** It replaces its folder only if
  that is empty or holds an earlier crate. A failure leaves the earlier crate as
  it was. The script deletes the folder first, whatever is in it.
- An expected text with a backslash is compared as it is written. The script
  lets `awk` interpret it.
- Several known-answer tests run at once when `prov-pdf` builds them.
- A new build of the program repeats the contracts and known-answer tests once.
- Messages that come from `sqlite3` or `jq` themselves are worded differently.

#### Faults found in the scripts

The comparison, and reading the scripts closely, found four. All are fixed in
both versions, and each let a real mistake pass:

- SQLite drops extra fields in a CSV row, so `14,72` could be read as 14.
- A quote that was never closed, or not doubled, took the rows after it into one
  value, and the contract could pass without them.
- A `kat/oracle.awk` that stopped with an error, or printed nothing, checked
  nothing, and the known-answer tests passed.
- An infinite expected answer such as `1/0` matched any number with some
  versions of `awk`.

One limit remains in both:

- After a value that contains a line break, the line numbers of most contract
  problems are too low.

### Stage 4: preview and checking in one open process

```sh
prov-pdf watch                      # http://127.0.0.1:3000 and build/preview/paper.pdf
```

`watch` keeps the paper, the fonts and Typst's results in memory. After every
save it lays the paper out once, and that layout gives both the draft and the
facts for the gate. The browser page shows the paper with the findings above it.

The section [The live draft](#the-live-draft) above describes it.

#### How it was checked

- **Same findings.** 37 kinds of edit are saved while `watch` is open: to the
  text, lock, references, data, queries, contract and `prov.toml`. Each report
  equals that of `prov-pdf verify` in every field, and undoing the edit gives a
  clean draft again.
- **Ways of saving.** In place, by replacing the file, with a backup, after
  deleting it, through a link, and with the whole folder replaced.
- **Builds.** Writing goes on during a slow step, changes made meanwhile cause
  one more build, lost results are put back, and Ctrl-C during a step leaves a
  project that verifies.
- **The page,** in Chromium: it reloads, keeps its place, and shows HTML in a
  finding as text.
- **500 edits in one session.** Memory levels off at about 145 MB, and the last
  findings are right.
- The PDF and HTML of `make verify` are byte-identical to before.

#### Speed

Medians of 30 edits on 4 cores, on the sample project, from the moment of
saving. They include the 40 ms that `watch` waits for an editor to finish
writing.

| | Time |
|---|---|
| Draft PDF written | 89 ms |
| Every check done, `draft.json` written | 125 ms |

The browser needs about 0.2 s more to show the new page. A `prov-pdf verify`
takes 0.75 s, and `make verify` 1.03 s.

#### Differences and limits

- **A Typst package must already be on the computer.** `watch` downloads
  nothing: run `prov-pdf verify` once after adding a package.
- The draft always uses the pinned fonts. The gate's own evaluation in `verify`
  can also see the system's fonts, so a font that only the system has is a
  warning in the draft alone.
- If the installed `typst` is not the version linked into `prov-pdf`, `watch`
  says so at the start.
- Do not run `make preview` at the same time: both write
  `build/preview/paper.pdf`.
- Only Linux was tested. Network drives may not report changes.
- Nine more packages are in the full build. The small build has none of them.

#### Faults found in the scripts

Building this stage showed two older faults. Both are fixed in both versions:

- **A step whose output was identical to one of its inputs** made a loop in the
  lineage, and the build never ended. The view `v_lineage` counted depth, so it
  never closed a loop. It no longer does. This is schema v5; an older store is
  updated the next time a step runs. Versions from before the fix then refuse
  the store, with a message.
- **After `#pagebreak()` or `#set page()` in the paper,** the number lint also
  read the page numbers in the footer, and reported them as bare numbers.

### Stage 5: a small, independent shell verifier

`bin/audit` checks a project or a crate, and shares no code with either version.
When the scripts are retired, it stays. The [README](../README.md) says what it
checks and what it cannot show.

**Action texts.** Both versions now keep the text behind each action hash in the
store, as an object named by that hash. No hash, result or table changed. The
crate includes these texts, so its contents and metadata did change. A store
from before this is completed by the next `prov-pdf build` or `make -B all`.

#### How it was checked

- **Both versions, both hashes.** Projects and crates made by the scripts and by
  `prov-pdf`, with BLAKE3 and with SHA-256, are accepted.
- **Tampering.** 31 changes, each in a project and in a crate: damaged and
  missing files, every kind of edit to the database, and forgeries that also
  correct the hashes. Each is found, and no unrelated problem is reported.
- **A complete forgery passes.** A test rebuilds everything from changed data
  and expects success, to record that limit.
- **Hostile crates.** Paths and links that leave the folder, views in place of
  tables, bad hashes, and text aimed at the shell, SQL and the terminal.
- **Few tools.** It runs with only `sh`, `awk`, `sed`, `grep`, `sqlite3` and the
  hash tool, on a read-only crate, and with BusyBox.

It takes about 90 ms on the sample paper. Keeping the text makes a cached step of
the shell version about 3 ms slower (47 to 50 ms).

#### Limits

- It reads the marks in the exact form Typst 0.15 writes them. If it finds none,
  it reports that as a problem.
- Two settings with one name (`-p a=1 -p a=2`) are reported as a difference,
  because the database keeps only one of them.
- The script is about 310 lines, more than the 250 that were planned.
- macOS was not tested.

#### Fault found in the scripts

Fixed in both versions:

- **A file that a step read before it was registered as a dataset** stayed a
  plain source in the store. Results were then not traced back to it, and the
  gate rejected them. Registering it now makes it a dataset. An existing store
  is corrected when the file is registered again, as `make -B all` does.

### Stage 6: retire the scripts

`prov-pdf` is now the only program that builds and checks a paper, and
`prov.toml` the only description of it. `make` calls it. `bin/audit` stays, as a
check that shares no code with it.

**What changed in results, once:**

- The bibliography is made by `prov-pdf` itself. That step has a new action hash,
  so it and the two papers run again. The bibliography, the PDF and the HTML of
  the sample paper keep their bytes.
- A new store always uses BLAKE3. Before, that depended on whether `b3sum` was
  installed, so two computers could print different hashes in the same paper.
- Crates no longer hold the scripts, the `.mk` files or the schema.
- Messages name the parts of `prov-pdf`: `put:`, `manifest:`, `gate:`,
  `references:`, `bibliography:` and `crate:`.

**What went:** `ENGINE`, `GATE`, `--both`, `PREVIEW`, `PUBLISHED`, `METRICS`,
`DATA_SCHEMA`, `make manifest`, and the commands of the trial.

#### How it was checked

- **The scripts' answers were saved first,** for all cases of the comparisons in
  stages 1 to 5 and for 150 generated reference lists. With one fault planted in
  each of nine parts of the program, the test of each part failed.
- **Older stores.** Two stores made by the scripts, with BLAKE3 and with SHA-256,
  are opened as schema versions 2 to 5. Nothing in them runs again.
- **Whole project.** 190 end-to-end tests pass, also with BusyBox. Four of the 189
  before went with what they tested (`PREVIEW`, twice, and a function of a
  deleted script, twice). Five are new, for the `Makefile`.
- **Without the old tools.** A clean copy builds and verifies the sample paper
  with the same bytes when `make`, `jq`, `entr` and `b3sum` are missing.

#### Limits

- There is no second version to compare with any more. `bin/audit` and
  `kat/oracle.awk` are independent, but they do not repeat the checks of the
  prose.
- Only Linux is tested.

### Stage 7: licence, downloads and first release

The project got its present name, a licence, `init`, tests of every pull request
and programs to download. The port ends here. Later changes are in
[CHANGELOG.md](../CHANGELOG.md), and plans in [ROADMAP.md](../ROADMAP.md).
