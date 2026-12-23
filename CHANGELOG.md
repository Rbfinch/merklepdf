# Changes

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
