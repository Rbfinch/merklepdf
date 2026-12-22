# Port to Rust: progress

| Stage | State |
|---|---|
| Trial ([TRIAL.md](TRIAL.md)) | Done |
| 1. The store and `cas-put` | Done, opt-in |
| 2. A step runner configured by `prov.toml` | Done, opt-in |
| 3. The remaining checks, known-answer tests, references, lock and RO-Crate | Not started |
| 4. Preview and checking in one open process | Not started |
| 5. A small, independent shell verifier | Not started |
| 6. Retire the scripts | Not started |
| 7. Documents, licence and release | Not started |

## Stage 1: the store and `cas-put`

`prov-pdf put` takes the same options as `bin/cas-put` and writes the same
records to the same store. The shell script is still the default. To use the
Rust program:

```sh
cd rust && cargo build --release && cd ..
make ENGINE=rust all verify
```

Add `--no-default-features` to the build for the store, `put` and the step
runner only. That is about 4 MB, builds in about a minute, and does not include Typst.

Either version can reuse what the other stored, so switching rebuilds nothing.

### How it was checked

- **Side by side.** The same steps run under both versions, and the tests
  compare every table (without timestamps), the objects and their modes, the
  links, messages, exit codes and findings. The cases include odd file names,
  failures, SHA-256 stores and older stores. Each version then repeats the
  other's steps, and must find them cached.
- **Under load.** 16 processes, half of each version, create and fill one
  store together.
- **Whole project.** All 171 end-to-end tests pass with either engine. The
  PDF, HTML and manifest are byte-identical.

### Speed

Medians on 4 cores, on the sample project:

| | Shell | Rust |
|---|---|---|
| A step that is cached | 45 ms | 4 ms |
| A new step that does almost nothing | 74 ms | 6 ms |
| `make -B all` with every step cached | 435 ms | 275 ms |

This is the cost around a step. The step's own work, such as a long analysis,
takes as long as before.

### Differences from the shell version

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

Kept as it was, and listed in the roadmap's phase 1:

- A step that is not repeatable, once rerun because an object was lost, is
  never cached again.
- An input that changes while the step runs is not noticed.

While the shell scripts share the store, a new store uses BLAKE3 only where
`b3sum` is installed, although the Rust program does not need it.

Not tested: macOS.

## Stage 2: the step runner

`prov-pdf build` and `prov-pdf verify` replace `make` and `make verify` for
daily work. They read `prov.toml` and need no Make. From the project's root:

```sh
prov-pdf build                      # everything, up to the PDF and HTML
prov-pdf build build/fig1.svg       # one output and what it needs
prov-pdf verify                     # build, known-answer tests and the full gate
prov-pdf list steps                 # or: published, metrics
```

Options: `-j N`, `--data [KEY=]FILE`, `--claim-marks`. Exit code 1 means the
build or the gate failed, and 2 that the command was wrong. Accept, watch,
preview, crate and references stay with `make`.

### `prov.toml`

| Table | Field | Meaning |
|---|---|---|
| `[paper]` | `source` | The Typst document |
| | `inputs` | Other files it reads (published outputs are added by themselves) |
| | `references` | Optional list of DOIs; the snapshot is the `.json` next to it |
| `[dataset.KEY]` | `file`, `out` | The raw file and its working path. `KEY` is the citation key |
| | `schema` | Optional data contract |
| | `type` | Media type, `text/csv` if left out |
| `[tool.NAME]` | `version` | The command that prints the version |
| | `word` | Keep only this word of it, from 1 |
| `[step.NAME]` | `run` | The command, always as a list. A pipeline is `["sh", "-c", "..."]` |
| | `stdin`, `inputs` | Every file it reads |
| | `tools` | Tools whose versions are recorded |
| | `params` | Other recorded values, as text: `{ seed = "1" }` |
| | `out` | `{ path, key, type, metrics }`, or a list of them |

An output without `key` is not published. `type` is
`application/octet-stream` if left out, so give figures theirs.
`metrics = true` makes the rows of a table available to `#metric()`. The order
of the steps follows from the paths they read and write.

All mistakes in the file are reported together, before anything runs, each with
its line and the nearest valid name. They are also findings (`config`) in
`build/verify.json`.

### Converting a `.mk` file

| In the `.mk` file | In `prov.toml` |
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

Then run `make` and `prov-pdf build`. If the two agree, the step is reported as
up to date.

### How it differs from Make

- **Content decides, not file times.** Touching a file or editing a comment in
  `prov.toml` runs no step again. The data contract, manifest and known-answer
  scripts are skipped when nothing they read has changed.
- **Independent steps finish after a failure,** so one run reports every
  failing step. The paper is not made.
- **Output appears step by step, when each step ends.** It is also in
  `build/build.log`. A long step shows nothing while it runs.
- **Known-answer tests** also run again when a tool version changes. With
  several datasets, they replace the first one in the file.
- Two runs in one project take turns. This does not include `make`, so do not
  run both at once.

### How it was checked

- **Same as Make.** Built by one, every step is up to date for the other, in
  both directions. The references, PDF, HTML, manifest, `kat.json` and
  `verify.json` are identical. This was repeated with claim marks, another
  dataset and a pinned toolchain. The same test fails when `prov.toml` and the
  `.mk` files describe different steps. `make test` does not run it.
- **The runner.** What reruns after each kind of change, failures and their
  findings, several outputs and datasets, one worker against eight, two runs at
  once, and a run that was killed.

### Speed

Medians on 4 cores, on the sample project:

| | `make` | `make ENGINE=rust` | `prov-pdf` |
|---|---|---|---|
| Build, nothing to do | 32 ms | 32 ms | 27 ms |
| Build after editing a query | 1.44 s | 1.14 s | 1.20 s |
| Build from scratch | 1.66 s | 1.18 s | 1.14 s |
| Verify, no change | 1.30 s | 1.34 s | 1.18 s |

Most of the remaining time is Typst and the gate, which later stages replace.

## Tests

```sh
make verify                                  # the comparison needs a built project
cd rust
cargo test --release -- --include-ignored
cd .. && ENGINE=rust sh tests/test_e2e.sh
```
