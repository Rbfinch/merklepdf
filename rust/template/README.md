# A paper made with merklepdf

```sh
mpdf verify     # build the paper and check it: build/paper.pdf, build/paper.html
mpdf watch      # write: shows a draft, and checks it after every save
mpdf review     # list what only you can judge, each with what stands behind it
mpdf accept     # record the results the paper now shows, once you have reviewed them
mpdf sign --key FILE     # sign the paper as its author; until then it is a draft
```

| File | What it is |
|---|---|
| `mpdf.toml` | The datasets, the steps and the paper |
| `data/`, `analysis/` | The data with its contract, and the scripts |
| `manuscript/paper.typ` | The paper |
| `manuscript/paper.lock` | The accepted results. `mpdf accept` writes it |
| `manuscript/paper.authors` | Who must sign the paper, and their public keys. It explains itself |
| `manuscript/mpdf.typ`, `style.css` | The helpers and the layout |
| `kat/` | A small dataset with answers worked out by hand |
| `bin/toolchain`, `toolchain.lock` | Install the pinned tools, and check them |
| `AGENTS.md` | The rules for an AI agent that helps to write the paper |
| `bin/audit` | Checks the record without mpdf |

To start your own paper, replace the data, its schema, the scripts and the text.
`build/`, `.cas/` and `provenance.db` are made again from the rest.

The files that `mpdf init` wrote are under the MIT-0 licence: use them as you
like, without a notice.
