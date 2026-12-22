# Rust trial: results

The trial asked whether Provenance can be ported to Rust with Typst linked as
a library. The trial's code reads an existing project and never writes to its
store. The shell version is still the real gate.

The port has since started: see [PORT.md](PORT.md). The results below are
those of the trial.

**Recommendation: go.** All five criteria were met, and the largest risk,
different PDF bytes, has a known cause and a tested fix.

## Results

| Criterion | Result |
|---|---|
| PDF and HTML bytes | Identical to the official Typst 0.15.1 build, with claim marks off and on |
| Findings | Identical in every field, on all 17 cases compared |
| Edit to result, process kept open | 44 ms for the checks, 68 ms with PDF and HTML (target: under 300 ms) |
| Sentence experiment | Correct on the Results section, checked by hand |
| Cost | Builds with stock Cargo in 5 to 6 minutes; all licences allow open-source release |

### One layout instead of three

`make verify` lays the paper out for the PDF, again for the checks, and again
for HTML. Here one layout gives the PDF, the facts, the page numbers and
Typst's warnings. HTML still needs its own, because Typst lays it out
differently.

### Speed

Medians on the sample paper, 4 cores, with a different edit before each run
so that no cache could answer. Each figure is from 7 runs, or 30 for the open
process.

| | Shell version | Rust, new process | Rust, open process |
|---|---|---|---|
| Lay out the paper and collect facts | 0.94 s | | |
| Lay out, collect facts, run the trial's checks | | 0.46 s | 0.044 s |
| Write PDF | 0.94 s | | 0.007 s, from the same layout |
| Write HTML | 0.75 s | | 0.018 s |
| PDF and HTML together | | 0.62 s | |
| Full gate (`make verify`) | 1.64 s | not built | not built |

**The full gate is not a like-for-like comparison.** It also runs the lint,
Methods, reference, lock and font checks and the build itself, which the trial
does not. The rows above it are the fair ones. The biggest gain comes from
staying open, not from the language: a new process spends most of its time on
the first layout.

### Findings

These cases were compared: a clean paper, an unknown metric (with and without
a close match), an unknown reference, a syntax error, a false claim, a stale
citation, a missing path, a corrupted object, a missing object, a failed step,
an unknown artifact, mixed datasets, a dataset outside the allowed list, an
unknown allowed dataset, an unverified figure and a Typst warning. The clean
paper was also compared on its bytes and facts.

The trial covers the citation, figure, claim and Typst warning checks only.
Its report uses its own schema name and lists the checks it ran, so it cannot
be mistaken for the full gate.

### Sentences

Typst's syntax tree makes the roadmap's sentence coverage practical. On the
sample paper, 15 of the 28 sentences are anchored, 1 has only a `#literal`, and
12 have no anchor. All 3 sentences in Results are anchored. Among the 12 are
real statements of fact, such as "every float is printed with a fixed
precision", which today's lint accepts.

Limits of the experiment:

- Helpers are recognised by name, so a renamed import would be missed.
- Sentence ends are found by simple rules and a short list of English
  abbreviations.
- An anchor shows that part of a sentence is checked, not all of it.

### Cost

- 303 crates in the build. All are under permissive licences except
  `option-ext` (MPL-2.0), which can be used unchanged.
- The program is 52 MB without debug symbols. The official `typst` binary is
  56 MB, and would no longer be needed.
- The Typst calls sit in four files (`world`, `compile`, `facts` and
  `sentences`), so an upgrade should touch little else.

## Problems met

1. **PDF bytes first differed.** The content was the same, but two streams were
   compressed by newer libraries than Typst's official build uses. Three
   exact versions in `Cargo.toml` fix this. They were tested with every other
   dependency at its newest version. Each Typst upgrade must repeat the test.
2. **Typst's own messages count columns from 0** and lines from 1. The trial
   copies this, to match the shell version.
3. **Displayed equations** split a sentence across blank lines, and needed a
   special rule.

## What the trial does not show

- Only one short paper was tested, on Linux x86-64. macOS, Windows, ARM and
  long papers are untested.
- Writing to the store, running steps, and the other checks were not built.
- gnuplot and the analysis tools stay external, so steps would still be
  slowed by them.

## If the port goes ahead

Each stage should leave the project working, and keep the shell version until
its replacement agrees with it.

1. The store and `cas-put`, reading existing stores without migration.
2. A step runner configured by `prov.toml`, with a guide for converting `.mk`
   files. A step can still be any command.
3. The remaining checks, known-answer tests, references, lock and RO-Crate.
4. Preview and checking in one open process.
5. A small shell verifier, independent of the Rust code, that checks hashes
   and lineage.
6. The 171 end-to-end tests run against both versions. The scripts are retired
   when the two agree.
7. Updated documents, a licence, and a release as `prov-pdf`, a name that was
   free on crates.io when checked.

The roadmap's phases would then be built in Rust.

## Run it

From the repository root, after `make verify`:

```sh
cd rust
cargo build --release
target/release/prov-pdf trial --root .. verify
target/release/prov-pdf trial --root .. sentences
target/release/prov-pdf trial --root .. bench 30
cargo test --release -- --include-ignored
```
