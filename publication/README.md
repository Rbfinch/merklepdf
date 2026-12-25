# The paper about merklepdf

This folder is for the paper that will be written about merklepdf, and for the
references it cites.

It is **not** [`manuscript/`](../manuscript). That folder is part of merklepdf: it holds
the sample paper that `mpdf` builds and the tests check. `mpdf`, the `Makefile` and the
tests do not read anything in `publication/`, so nothing here can change them.

| Path | What it holds |
|---|---|
| `references/references.bib` | The references, in BibTeX. Typst, LaTeX and Pandoc can all read it |
| `references/*.pdf` | Your own copies of the cited works. Git ignores them, because most may not be redistributed in a public repository |

Add the text of the paper to this folder, and its figures to `figures/`, once the journal
and its format are chosen.

## Adding a reference

1. Add an entry to `references/references.bib`. For a work with a DOI, take the entry
   from the registry rather than typing it:

   ```sh
   curl -LH "Accept: application/x-bibtex" https://doi.org/10.1371/journal.pcbi.1003285
   ```

2. Name it by first author and year, such as `sandve2013`, with `a`, `b` and so on when
   two would be the same.
3. Put braces around words in the title that must keep their capitals: `{FAIR}`.
4. If you keep a copy of the work, name it after the key: `references/sandve2013.pdf`.
