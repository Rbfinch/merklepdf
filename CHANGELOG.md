# Changes

## 0.5.0

- **A paper can be signed by its authors, and is a draft until it is.** List the authors
  and their SSH keys in `manuscript/paper.authors`. Each runs `mpdf sign --key FILE`,
  which shows what only they can judge and then signs the paper as it is. Any later
  change makes it a draft again. The paper says which under its title and in its footer.
- `mpdf verify` checks the signatures, and `mpdf verify --signed` fails unless every
  listed author has signed. `build/verify.json` has the state in `summary.signatures`.
- `mpdf review` lists what only the author can judge: each claim beside its test, each
  citation beside its passage, interpretations, statements, typed numbers, sentences
  with nothing behind them, and the title, captions and descriptions. To see the title,
  captions and descriptions of an existing paper, copy `manuscript/mpdf.typ` from a
  folder made by `mpdf init`.

A new paper has an author list, still empty, so it says "Draft". An existing paper stays
as it is until you add `authors = "manuscript/paper.authors"` under `[paper]` in
`mpdf.toml`. It also needs the present `manuscript/mpdf.typ` and `manuscript/style.css`.

## 0.4.0

- **Every sentence of the abstract, Methods and Results needs something checked behind
  it**: a metric, a claim, a verified figure, a named file or a reference. If nothing
  can, mark the whole sentence with `#statement[...]` (a definition, a method or another
  plain fact) or `#interpretation[...]` (a judgement). The results lock lists the words of
  each mark. `paper(strict: ...)` chooses the sections, and `MPDF_COVERAGE` relaxes the
  check. `build/verify.json` counts the sentences by class and section.
- `#literal(reason: "...")[1.5]`: a literal needs a reason, which goes in the lock.
- The number and comparison lint covers the title and the description of each figure.
  Both can hold metrics.
- Words that follow from the values: `#direction("slope")` ("rose"), `#comparison("a",
  "b")` ("higher than") and `#change("a", "b")` ("rose by 12%").
- `#estimate("slope")` prints a value with its interval, sample size and test, from rows
  such as `slope.low` and `slope.high` in a metrics table. A value outside its interval
  fails.
- `#cited(<key>, passage: "...", where: "p. 3")` records the text that a citation relies
  on, for the author to compare with the source.
- The number lint no longer rejects the numbers of footnotes and outlines, or of
  headings, lists and figures whose numbering the paper sets itself.
- **The lint covers the text of footnotes.** Before, it did not look there.

Existing papers stay as they are: no new findings, and the same lock. To use the new
checks, copy `manuscript/mpdf.typ`, `manuscript/style.css` and `AGENTS.md` from a folder
made by `mpdf init`, follow `mpdf verify`, then run `mpdf accept` once.

## 0.3.0

- Each step runs in a new folder that holds only its declared inputs, and so does
  the compile of the paper. **A step that reads a file it does not declare now
  fails**, and the message says what to add to `mpdf.toml`. `isolate = false` turns
  this off for one step, which `build/verify.json` then lists.
- `mpdf reproduce` runs every step twice more and names those that do not give the
  same bytes.
- `sort_rows = true` on a dataset puts its rows in a standard order, so that the same
  rows in another order are the same dataset. The original file is kept.
- A paper made with a relaxed check, such as `MPDF_LINT=warn`, says so on every page,
  in `build/verify.json` and in the results lock. **`mpdf verify` with such a setting
  fails until `mpdf accept` is run once with the same setting.**
- `mpdf references` says when the DOI registry is busy. Before, it called the DOI
  mistyped or not registered.
- `AGENTS.md` is a guide for AI agents that help to write a paper: the rules, the
  loop with `mpdf verify`, and what only the author may do. `mpdf init` writes it.
- The checks read the paper with the same fonts and options as the compile. Before,
  a font that only your computer has could hide a warning.
- A step that made something else when it ran again is reused from then on. Before,
  it ran in every build.
- A step whose input changes while it runs is stopped, and nothing is published.

Existing projects keep working, and stored results are used again. Because of that, a
file that a step forgot to declare shows only when the step runs again: **run
`mpdf reproduce` once after upgrading.** To use the guide and the line about relaxed
checks in an older paper, copy `AGENTS.md`, `manuscript/mpdf.typ` and
`manuscript/style.css` from a folder made by `mpdf init`.

## 0.2.0

- `build/provenance.json` has a new value, `lineage_root`: one hash of the results
  and of every step behind them, with its command, settings, tool versions and
  data. `dag_root` covers the results only, and is as before.
- The HTML shows it, `#lineage-root()` prints it in the paper, `mpdf crate` adds it
  to the crate's description, and `bin/audit` works it out on its own.
- A crate now also holds the files of steps behind published results that the paper
  does not use.
- Several `mpdf put` commands started at once in a new project no longer stop with
  "no such table".

Existing projects keep working. The first build writes the manifest again and
compiles the papers again. A paper started with an older version shows and checks
the new value once it has the new `manuscript/mpdf.typ`, `manuscript/style.css` and
`bin/audit`: copy them from a folder made by `mpdf init`.

## 0.1.1

- `cargo install --locked merklepdf` installs `mpdf` from crates.io. The program does
  the same as 0.1.0.

## 0.1.0

The first release. merklepdf builds a paper from data with
[Typst](https://typst.app), as PDF and HTML, and refuses it when a number, a figure
or a statement about the analysis does not match what was computed.

- `mpdf init` starts a paper, `mpdf watch` shows a draft while you write, and
  `mpdf verify` builds and checks the paper.
- Every value and figure is traced to its data and commands by content hash.
- Checks of the prose, the data, the references and known answers, and a lock on
  the paper's results.
- `mpdf crate` packages the paper with its lineage as an RO-Crate, and `bin/audit`
  checks the record without `mpdf`.
- Programs for Linux (Intel and ARM) and macOS (Apple Silicon).

Builds need Typst 0.15.1. Before this release the project was called Provenance
PDF, and its program `prov-pdf`:
[what to rename](https://github.com/Rbfinch/merklepdf/blob/main/rust/PORT.md#renaming-an-older-project).
