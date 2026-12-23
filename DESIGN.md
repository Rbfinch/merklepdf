# merklepdf: design

This document explains how merklepdf works and why it is
built this way. For commands, options and worked examples, see
[README.md](README.md).

## Purpose

A paper's numbers and figures are usually copied into it by hand, so they can
drift from the analysis, or never have come from it. merklepdf removes the
copying step. The manuscript names a result by key, the build inserts the
value, and a gate fails when the result cannot be traced through successful
steps to a registered dataset.

This matters most when an AI agent drafts the text. An invented key does not
compile, a bare number fails the lint, and each failure is reported in a form
the agent can act on.

**Goals**

- Every cited value and figure traces back to a dataset.
- The same inputs and the same pinned tools give the same PDF and HTML bytes.
- Every failure says what is wrong, where, and how to fix it.
- The record can be read and audited with ordinary command-line tools.

**Non-goals**

- Judging whether an analysis is appropriate, or whether prose interprets a
  result fairly.
- Sandboxing steps, or scheduling them across machines.

## Overview

```mermaid
flowchart TB
  data[("Dataset")] --> contract["Check the data contract"]
  contract --> register["Register the dataset root"]
  register --> steps["Run the analysis steps<br/>mpdf.toml"]
  code["Analysis code and<br/>DOI reference snapshot"] --> steps
  steps --> manifest["Publish keys, values and hashes<br/>build/provenance.json"]
  manifest --> typst["Compile and evaluate the paper<br/>typst"]
  paper["Manuscript<br/>paper.typ + mpdf.typ"] --> typst
  typst --> verify{"Do all checks pass?<br/>the gate"}
  expected["Known-answer tests<br/>and results lock"] --> verify
  verify -->|yes| good["Verified paper<br/>PDF + HTML"]
  verify -->|no| findings["Findings: what, where, how to fix<br/>build/verify.json"]
  findings -.->|author or agent edits| paper

  steps -.->|record| store[("Provenance store<br/>.cas + provenance.db")]
  store -.->|lineage and hashes| verify
```

Solid arrows are the flow of the build. Dotted arrows show what is recorded in
and read from the store, and the feedback to the author. To keep the diagram
readable, it leaves out three details:

- Registering a dataset and compiling the paper are recorded in the store too.
- A failure at any earlier stage, such as a broken data contract, also ends in
  `build/verify.json` when the build is run by `mpdf verify`.
- The PDF and HTML are written before the gate runs. Passing the gate is what
  makes them verified.

## Components

| Component | Responsibility |
|---|---|
| `mpdf.toml` | Describes the project: the paper, its datasets, tools and steps. The order follows from the paths each step reads and writes. |
| `manuscript/mpdf.typ` | Provides the citation helpers and the prose lint, and leaves a marker for each citation. |
| `kat/` | Small datasets with answers worked out by hand, and a second implementation of the metrics in awk. |
| `bin/audit` | Checks a project or a crate independently. Shares no code with `mpdf`. |
| `bin/toolchain` | Installs the pinned tools and fonts, and compares them with `toolchain.lock`. |
| `Makefile` | Short names for the commands. Optional. |

Everything else is one program, `mpdf`. Its parts are in `rust/src/`:

| Part | Responsibility |
|---|---|
| `config.rs`, `runner.rs` | Read `mpdf.toml`, and decide what runs and when. |
| `contract.rs` | Checks a CSV against its contract before it is registered. |
| `put.rs`, `action.rs` | Run a step in a folder of its own, store its outputs by hash and record the execution. The only way into the store for datasets and steps. |
| `store.rs`, `../schema.sql` | The store, its tables and lineage views. |
| `manifest.rs` | Writes the published keys, values and hashes to `build/provenance.json`. |
| `gate/` | Compares the document's markers with the store, and runs every other check of the paper. |
| `review.rs`, `gate/review.rs` | List what only the author can judge, each with what stands behind it, and make the record to sign. |
| `signatures.rs`, `sign.rs`, `gate/signatures.rs` | Decide whether a paper is a draft or signed, sign it, and check both. `ssh-keygen` does the cryptography. |
| `reproduce.rs` | Runs every step twice more and compares the bytes with the stored results. |
| `known.rs` | Runs the real pipeline on the datasets in `kat/` and compares it with the answers. |
| `references.rs`, `bibliography.rs` | Save DOI metadata (needs the network), then make the bibliography from it (offline). |
| `watch.rs`, `world.rs`, `compile.rs` | Keep the paper open in memory, with Typst as a library, and check it after every save. |
| `crate_.rs` | Packages the paper and its lineage as an RO-Crate. |

## The provenance store

The store has two parts:

- **`.cas/objects/`** holds file contents, each named by its hash and made
  read-only. Paths in `build/` are symlinks to these objects. It also holds
  each step's action text, named by its action hash, so that `bin/audit` can
  compute the hash again and notice an edited database.
- **`provenance.db`** (SQLite) holds the graph that links them.

| Table | Holds |
|---|---|
| `artifacts` | One row per distinct content: `dataset`, `source` or `derived` |
| `executions` | One row per distinct action, with its command and exit code |
| `edges` | Artifact to execution (`in`) and execution to artifact (`out`) |
| `params` | Parameters of an action, such as tool versions |
| `refs` | The current content of each working path, like a git ref |
| `metrics` | Scalar values, with unit, description and limits |
| `meta` | The hash algorithm, the schema version, and which file each sorted dataset was made from |

Artifacts are never changed. Only `refs` moves when a result changes, which is
how the gate recognises a stale citation. Recursive views walk the edges to
find an artifact's dataset roots and every execution upstream of it.

Two hashes in the manifest stand for the whole. `dag_root` covers the published
results. `lineage_root` also covers every step behind them, back to the data, by
its action hash and outputs. It is not in the PDF by default, because it includes
tool versions and the PDF should be the same on every computer. Neither is a Merkle
tree: they are one hash of a sorted list, which is enough to compare two records.

The store uses BLAKE3, or SHA-256 if asked for when it is created, and never
mixes them.
The results lock always uses SHA-256, so it reads the same with either.

## Running a step

```mermaid
flowchart LR
  inputs["Hash declared inputs"] --> action["Action hash:<br/>step, arguments, output paths,<br/>input hashes, parameters"]
  action --> known{"Already succeeded,<br/>outputs still stored?"}
  known -->|yes| link["Update refs and<br/>link into build/"]
  known -->|no| run["Run the command in a new folder<br/>that holds only its inputs"]
  run --> ok{"Exit 0 and<br/>outputs written?"}
  ok -->|yes| record["Store outputs,<br/>record execution and edges"]
  record --> link
  ok -->|no| failed["Record the failure,<br/>publish nothing"]
```

The action hash depends on content, not on timestamps. Changing an input and
changing it back therefore reuses the earlier result. Tool versions are
parameters, so upgrading a tool reruns the steps that declare it.

The folder is under `.cas/tmp`. Results are links to the read-only objects, and
sources are copies, so a step reads exactly the bytes that were hashed and cannot
change them. It is not part of the action hash, because it does not change what a
correct step makes. The paper is compiled the same way. A file that `#source` or
`#computed-by` names is there as a placeholder that cannot be read as text, since
the compile needs only its name. `mpdf put` used by itself runs where it is called.

## From manuscript to gate

Authors use helpers instead of typing results:

| Helper | Binds |
|---|---|
| `#metric("key")` | A value to the table it was read from |
| `#verified-fig("key", ...)` | A figure to its stored object |
| `#estimate("key")` | A value to its interval, sample size and test |
| `#direction()`, `#comparison()`, `#change()` | Words to the values they follow from |
| `#cited(<key>, passage: "...")` | A citation to the text it relies on, for the author to compare |
| `#claim("test")[...]` | A sentence to a test on metrics |
| `#computed-by(...)`, `#source(...)` | A file named in the Methods to the graph |
| `#verified-bibliography()` | References to DOI registry metadata |
| `#literal(reason: "...")[...]` | Nothing: it marks a deliberate constant, which the lock records with its reason |
| `#statement[...]`, `#interpretation[...]` | Nothing: they mark a sentence that the author vouches for, and the lock records its words |

Each helper leaves a hidden marker in the document. The gate evaluates the
document once, collects the markers and checks them in these groups:

- **Provenance:** the cited content is known, current and uncorrupted, comes
  only from successful steps, and shares one dataset root (or the declared
  ones).
- **Prose:** claims hold, and no number, comparison or file path bypasses the
  helpers. In the strict sections every sentence has an anchor or a mark. The
  template records each paragraph as a list of text and markers before the layout,
  and the gate splits and classifies the sentences.
- **Correctness:** known answers match, and metrics are within their limits and
  their intervals.
- **References:** entries come from DOI metadata, and none is retracted.
- **Output:** no Typst warnings, missing alt text, unreferenced figures or
  unembedded fonts.
- **Results lock:** what the reader sees is what was last accepted with
  `mpdf accept`.

Findings from the build and the gate go to `build/verify.json`. Each has a
stable check id and a message and, where they apply, a key, page, expected and
actual values, and a hint. An unknown key also lists the valid keys.

## Two loops

| | `mpdf watch` | `mpdf verify` |
|---|---|---|
| Purpose | Fast feedback while writing | The authoritative result |
| Runs | One open process: a draft and every check after each save | The build, known-answer tests and every check |
| Recorded in the store | Only steps that ran again | Yes |
| Output | Marked "Preview: not verified" | `build/paper.pdf`, `build/paper.html` |

The draft itself leaves no trace in the record, so `verify` stays the only
authority.

## Design decisions

| Decision | Reason | Cost |
|---|---|---|
| A plain folder for each step, not a sandbox | Works the same on Linux and macOS, and finds forgotten inputs | Absolute paths and the network stay open |
| One compiled program, and SQLite | Fast, and it behaves the same everywhere | It must be compiled, and is harder to read than a script. `bin/audit` stays a script that anyone can read |
| Content hashes for identity | Detects any change, and allows results to be reused | The same records in another order count as different data, unless the dataset has `sort_rows` |
| Signatures with SSH keys, checked by `ssh-keygen` | Many authors have a key, hardware keys work, and anyone can check without `mpdf` | OpenSSH 8.2 or newer is needed for signed papers |
| A signature covers source files and results, not tool versions | Every author can sign on their own computer | It does not show which tools made the results. `lineage_root` does |
| One description, `mpdf.toml` | Mistakes are found before anything runs, and the order cannot disagree with the paths | Less freedom than a general build language |
| Manifest between store and Typst | Typst reads one plain JSON file and needs no database access | One more generated file to keep current |
| Checks after compiling, as well as during it | Typst cannot query the store or hash objects | The document is evaluated once more, in parallel with the compile |
| Network only in `mpdf references` | Builds work offline and do not change with a registry | Retractions are found only when the snapshot is refreshed |
| A separate `mpdf accept` | A person confirms that changed results are intended | An extra step after a real change |

## Determinism

- Timestamps are fixed and never enter an output, and the locale and time zone
  are pinned.
- The compile ignores system fonts. `toolchain.lock` pins Typst, gnuplot and
  the fonts.
- The supplied queries sort their rows and print fixed-precision numbers.
- The manifest has sorted keys.

`provenance.db` itself is not reproducible, because it records when each step
ran. Identical bytes on another machine need the pinned toolchain.

## Limits

These are the main ones. [ROADMAP.md](ROADMAP.md) has the full list, and the
plan for addressing them.

- **A step's folder is not a sandbox.** A forgotten input fails the step, but an
  absolute path or the network still works, and is not recorded.
- **A step that varies is found only by `mpdf reproduce`,** and only if it varies
  on one computer within a few seconds.
- **Traceable does not mean correct.** A flawed analysis can be perfectly
  traceable. Known-answer tests and limits reduce this risk but do not remove
  it.
- **Claims are only as good as their tests.** The gate checks the test, not
  whether the sentence says the same thing.
- **An anchor covers its sentence, not each word of it,** and a marked sentence
  rests on the author's word.
- **References are checked for existence and status,** not for whether they
  support the sentence that cites them. A recorded passage is not compared with
  its source.
- **The store is not tamper-proof.** Hashes reveal corruption and accidental
  edits, but someone who controls the repository can rebuild the whole store.
  Nothing is signed.
- **Data contracts cover CSV only.** Other formats can be registered and
  tracked as single files.

## Extending it

- **Add a step:** add an entry to `mpdf.toml`. See "Adding an analysis step" in
  the README.
- **Add a dataset:** add a `[dataset.KEY]` table. If the paper cites more than
  one dataset, declare them with `#allow-datasets(...)`.
- **Add a check:** collect what it needs in `rust/src/gate/facts.typ`, add the
  check in `rust/src/gate/` with an id and a hint in `report.rs`, and a case to
  `rust/tests/gate.rs` that makes it fail. That test fails while an id has no
  case. `RECORD=1` saves the new answer; see "Tests" in
  [rust/PORT.md](rust/PORT.md#tests).
