# Port to Rust: progress

| Stage | State |
|---|---|
| Trial ([TRIAL.md](TRIAL.md)) | Done |
| 1. The store and `cas-put` | Done, opt-in |
| 2. A step runner configured by `prov.toml` | Not started |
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

Add `--no-default-features` to the build for the store and `put` only. That
is about 3 MB, builds in about a minute, and does not include Typst.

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

## Tests

```sh
make verify                                  # the comparison needs a built project
cd rust
cargo test --release -- --include-ignored
cd .. && ENGINE=rust sh tests/test_e2e.sh
```
