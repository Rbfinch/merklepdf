# Changes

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
