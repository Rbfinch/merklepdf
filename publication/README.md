# The paper about merklepdf

This folder is for the paper about merklepdf, which is made with merklepdf. It is a
project of its own, with its own `mpdf.toml`, `build/` and store.

It is **not** [`manuscript/`](../manuscript). That folder is part of merklepdf: it holds
the sample paper that the tests check. The two projects do not read each other's files.

## Build it

Run `mpdf` in this folder. `TOOLCHAIN` makes it use the pinned tools of the repository,
if you [installed them](../README.md#pinned-toolchain-byte-identical-output-across-machines):

```sh
cd publication
export TOOLCHAIN=../.toolchain
mpdf watch      # write: shows a draft, and checks it after every save
mpdf verify     # build the paper and check it: build/paper.pdf, build/paper.html
mpdf accept     # record the results the paper now shows, once you have reviewed them
```

Until the first `mpdf accept`, `mpdf verify` fails with "no results lock".

| Path | What it holds |
|---|---|
| `text/paper.typ` | The text: only headings so far |
| `mpdf.toml` | The datasets, the steps and the paper. There are no datasets or steps yet |
| `references/references.tsv` | The references, by DOI |
| `references/references.json` | Their metadata from the DOI registry. `mpdf references` writes it |
| `text/paper.authors` | Who must sign the paper, and their public keys |
| `text/mpdf.typ`, `text/style.css` | The helpers and the layout: copies, so that work on merklepdf does not change the paper. Copy them again from `../manuscript/` to update |
| `AGENTS.md` | The rules for an AI agent that helps to write, and how to add values, figures and steps |
| `sources/` | Your own copies of the cited works, named after their key. Git ignores this folder, and `mpdf crate` leaves it out |

## Add a reference

1. Add a line to `references/references.tsv`, with tabs between the columns: key, DOI,
   family name of the first author, year, and some words of the title.
2. Run `mpdf references`. It needs the network, for doi.org.
3. Cite it in `text/paper.typ` with `@key`.

[Verified bibliography](../README.md#verified-bibliography) explains the checks, and what
to do for a work without a DOI.
