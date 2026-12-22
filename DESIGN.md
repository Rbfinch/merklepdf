# Provenance PDF: design

This document explains how Provenance PDF (`prov-pdf`) works and why it is
built this way. For commands, options and worked examples, see
[README.md](README.md).

## Purpose

A paper's numbers and figures are usually copied into it by hand, so they can
drift from the analysis, or never have come from it. Provenance removes the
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
- The pipeline can be read and audited with ordinary command-line tools.

**Non-goals**

- Judging whether an analysis is appropriate, or whether prose interprets a
  result fairly.
- Sandboxing steps, or scheduling them across machines.

## Overview

```mermaid
flowchart TB
  data[("Dataset")] --> contract["Check the data contract<br/>check-data"]
  contract --> register["Register the dataset root<br/>cas-put -r"]
  register --> steps["Run the analysis steps<br/>cas-put"]
  code["Analysis code and<br/>DOI reference snapshot"] --> steps
  steps --> manifest["Publish keys, values and hashes<br/>build/provenance.json"]
  manifest --> typst["Compile and evaluate the paper<br/>typst"]
  paper["Manuscript<br/>paper.typ + prov.typ"] --> typst
  typst --> verify{"Do all checks pass?<br/>verify-manuscript"}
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
  `build/verify.json` when the build is run by `make verify`.
- The PDF and HTML are written before the gate runs. Passing the gate is what
  makes them verified.

## Components

| Component | Responsibility |
|---|---|
| `Makefile`, `*/*.mk` | Decide what runs and in what order. Each step is one small rule file that adds its outputs to `PUBLISHED`. |
| `prov.toml` | The same steps in one file, for the optional Rust runner (`prov-pdf build` and `prov-pdf verify`). |
| `bin/check-data` | Checks a CSV against its `.schema` before it is registered. |
| `bin/cas-put` | Runs a step, stores its outputs by hash and records the execution. The only way into the store for datasets and steps. |
| `schema/init.sql` | Defines the store's tables and lineage views. |
| `bin/emit-manifest` | Writes the published keys, values and hashes to `build/provenance.json`. |
| `manuscript/prov.typ` | Provides the citation helpers and the prose lint, and leaves a marker for each citation. |
| `bin/verify-manuscript` | The gate: compares the document's markers with the store. |
| `rust/src/manifest.rs`, `rust/src/gate/` | The same manifest and gate in Rust, used by `prov-pdf`; `make` uses them with `ENGINE=rust` and `GATE=rust`. |
| `rust/src/contract.rs`, `known.rs`, `references.rs`, `crate_.rs` | Data contracts, known-answer tests, DOI snapshots and the RO-Crate in Rust, used by `prov-pdf` and by `make ENGINE=rust`. |
| `bin/verify-facts.jq` | Turns the evaluated document and the manifest into the values the gate needs. |
| `bin/kat` | Runs the real pipeline on fixtures and compares it with answers worked out separately. |
| `bin/fetch-references`, `bin/make-bibliography` | Snapshot DOI metadata (needs the network), then build the bibliography from it (offline). |
| `bin/build-crate` | Packages the paper and its lineage as an RO-Crate. |
| `bin/audit` | Checks a project or a crate independently. Shares no code with anything above. |
| `bin/toolchain` | Compares the installed tools and fonts with `toolchain.lock`. |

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
| `meta` | The hash algorithm and the schema version |

Artifacts are never changed. Only `refs` moves when a result changes, which is
how the gate recognises a stale citation. Recursive views walk the edges to
find an artifact's dataset roots and every execution upstream of it.

The store uses BLAKE3 or SHA-256, chosen when it is created and never mixed.
The results lock always uses SHA-256, so it reads the same with either.

## Running a step

```mermaid
flowchart LR
  inputs["Hash declared inputs"] --> action["Action hash:<br/>step, arguments, output paths,<br/>input hashes, parameters"]
  action --> known{"Already succeeded,<br/>outputs still stored?"}
  known -->|yes| link["Update refs and<br/>link into build/"]
  known -->|no| run["Run the command"]
  run --> ok{"Exit 0 and<br/>outputs written?"}
  ok -->|yes| record["Store outputs,<br/>record execution and edges"]
  record --> link
  ok -->|no| failed["Record the failure,<br/>publish nothing"]
```

The action hash depends on content, not on timestamps. Changing an input and
changing it back therefore reuses the earlier result. Tool versions are
parameters, so upgrading a tool reruns the steps that declare it.

## From manuscript to gate

Authors use helpers instead of typing results:

| Helper | Binds |
|---|---|
| `#metric("key")` | A value to the table it was read from |
| `#verified-fig("key", ...)` | A figure to its stored object |
| `#claim("test")[...]` | A sentence to a test on metrics |
| `#computed-by(...)`, `#source(...)` | A file named in the Methods to the graph |
| `#verified-bibliography()` | References to DOI registry metadata |
| `#literal[...]` | Nothing: it marks a deliberate constant, which the lock records |

Each helper leaves a hidden marker in the document. The gate evaluates the
document once, collects the markers and checks them in these groups:

- **Provenance:** the cited content is known, current and uncorrupted, comes
  only from successful steps, and shares one dataset root (or the declared
  ones).
- **Prose:** claims hold, and no number, comparison or file path bypasses the
  helpers.
- **Correctness:** known answers match and metrics are within their limits.
- **References:** entries come from DOI metadata, and none is retracted.
- **Output:** no Typst warnings, missing alt text, unreferenced figures or
  unembedded fonts.
- **Results lock:** what the reader sees is what was last accepted with
  `make accept`.

Findings from the build and the gate go to `build/verify.json`. Each has a
stable check id and a message and, where they apply, a key, page, expected and
actual values, and a hint. An unknown key also lists the valid keys.

## Two loops

| | `make preview` | `make verify` |
|---|---|---|
| Purpose | Fast feedback while writing | The authoritative result |
| Runs | `typst watch` | The build, known-answer tests and every check |
| Recorded in the store | No | Yes |
| Output | Marked "Preview: not verified" | `build/paper.pdf`, `build/paper.html` |

`prov-pdf watch`, in the optional Rust version, joins them for writing: one open
process shows the marked draft and runs every check of the gate after each save.
It records nothing for the draft, so `verify` stays the only authority.

## Design decisions

| Decision | Reason | Cost |
|---|---|---|
| POSIX `sh`, Make and SQLite | Portable, and easy to audit | Starting processes is slow, so calls are batched |
| Content hashes for identity | Detects any change, and allows results to be reused | The same records in another order count as different data |
| Make for order, `cas-put` for identity | Make stays simple, while the store decides whether work is needed | Two mechanisms to understand |
| Manifest between store and Typst | Typst reads one plain JSON file and needs no database access | One more generated file to keep current |
| Checks after compiling, as well as during it | Typst cannot query the store or hash objects | The document is evaluated once more, in parallel with the compile |
| Network only in `make references` | Builds work offline and do not change with a registry | Retractions are found only when the snapshot is refreshed |
| A separate `make accept` | A person confirms that changed results are intended | An extra step after a real change |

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

- **Undeclared inputs are not detected.** Steps are not sandboxed. A step that
  reads a file it does not declare will not rerun when that file changes.
- **Steps are trusted to be deterministic.** A step whose output order varies,
  as with some multi-threaded tools, should sort its output before storing it.
- **Traceable does not mean correct.** A flawed analysis can be perfectly
  traceable. Known-answer tests and limits reduce this risk but do not remove
  it.
- **Claims are only as good as their tests.** The gate checks the test, not
  whether the sentence says the same thing.
- **References are checked for existence and status,** not for whether they
  support the sentence that cites them.
- **The store is not tamper-proof.** Hashes reveal corruption and accidental
  edits, but someone who controls the repository can rebuild the whole store.
  Nothing is signed.
- **Data contracts cover CSV only.** Other formats can be registered and
  tracked as single files.

## Extending it

- **Add a step:** write one `.mk` file next to its script. See "Adding an
  analysis step" in the README. If you also use the Rust runner, add the step
  to `prov.toml`.
- **Add a dataset:** register it with `cas-put -r` and its own key. If the
  paper cites more than one dataset, declare them with `#allow-datasets(...)`.
- **Add a check:** collect what it needs in the evaluation query, call
  `report` in `bin/verify-manuscript` with a new check id and a hint, and add
  a case to `tests/test_e2e.sh` that makes it fail. Then do the same in
  `rust/src/gate/`, with a case in `rust/tests/gate.rs`: that test fails while
  only one of the two gates has the check.
