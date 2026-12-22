# Provenance PDF: roadmap

This document lists what Provenance cannot do today, then sets out a
prioritised plan to address it. [README.md](README.md) covers what exists now,
and [DESIGN.md](DESIGN.md) covers how it works.

Everything under [Roadmap](#roadmap) is planned, not built. Names of new
commands, helpers and options are proposals.

## Objective

Provenance is for manuscripts that AI agents help to write and a human author
is responsible for. It should drive a loop in which each round of agent work
is checked, and each failure tells the agent how to improve.

The wording an AI model produces is not deterministic, and no tool can make it
so. What Provenance can do is make sure every statement is **deterministic,
anchored to something deterministic, or openly marked as the author's
judgement**:

| Class | Examples | Who vouches for it |
|---|---|---|
| Deterministic | Values, figures, tables, the bibliography | The pipeline |
| Anchored | A sentence tied to a claim test, metric, figure or reference | A check on the anchor |
| Interpretation | Discussion, implications, recommendations | The author, by signing |

Two rules follow:

- No statement in a checked section may be left unclassified.
- An agent's own label is never proof. Anchors are checked by the pipeline,
  and interpretation is approved by a person.

## Current limitations

The last column shows the roadmap phase that addresses each one.

### Prose

| Limitation | Consequence | Phase |
|---|---|---|
| The prose lint is a list of number and comparison words, in English only | "The sensors are safe for clinical use" passes with no anchor | 2 |
| A claim's test is not compared with its sentence | `#claim("slope_alpha > 0")[Alpha is slower than every other sensor]` passes | 2, 3 |
| `#literal[]` needs no reason | An invented number can be wrapped and accepted | 2, 3 |
| The title is outside the lint | A number typed in the title is not checked | 2 |
| References are checked for existence and retraction, not support | A real paper can be cited for something it does not say | 2, 3 |

### Responsibility

| Limitation | Consequence | Phase |
|---|---|---|
| Anyone, including an agent, can run `make accept` | Changed results can be accepted without the author knowing | 3 |
| Nothing records who approved what | The author's responsibility is assumed, not shown | 3 |
| Environment variables such as `PROV_LINT=off` relax checks | The gate still reports success, and the paper does not show that a check was off | 1 |

### Pipeline integrity

| Limitation | Consequence | Phase |
|---|---|---|
| Undeclared inputs are not detected | If a step reads a file it does not declare, a change to that file is ignored and the old result is reused | 1 |
| Steps are trusted to be deterministic | A step that varies between runs is noticed only after a clean rebuild | 1 |
| The same records in another order count as different data | Multi-threaded tools cause false changes | 1, 5 |
| A known-answer oracle that crashes is not a failure | The independent check disappears with only a message. The gate still fails if a cited metric is left untested | 1 |
| The gate evaluates the paper without the compile's font and option flags | Page numbers or warnings could differ from the published PDF | 0 |
| Nothing in the store is signed | Someone who controls the repository can rebuild the whole history | 3, 7 |

### Data

| Limitation | Consequence | Phase |
|---|---|---|
| Built-in reading, data contracts and test fixtures are CSV only | Other formats can be tracked, but not checked, and need a hand-written step | 4–6 |
| A quote that is never closed in a CSV hides the rows after it | A contract without a row count can pass with rows missing | 1 |
| Contracts reject every empty value | Data with legitimate gaps cannot have a contract | 4 |
| A dataset is a single file | Paired reads, indexed files and Zarr directories do not fit | 5, 6 |
| Every dataset is copied whole into `.cas/` | Very large data doubles its disk use | 6 |

### Statistics

| Limitation | Consequence | Phase |
|---|---|---|
| A metric is one value, with no link to its uncertainty or sample size | An estimate can be cited without its interval, or beside the wrong one | 2 |

### Practicalities

| Limitation | Consequence | Phase |
|---|---|---|
| There is no continuous integration | The test suites run only when someone remembers | 0 |
| There is no agent guide | Each agent must work out the rules from the README | 0 |
| There is no licence | Others cannot safely reuse the project | 0 |
| The manuscript's path is fixed in the Makefile | One repository holds one paper | 7 |
| The store is never cleaned up | `.cas/` only grows | 7 |
| HTML export is still experimental in Typst | HTML output may change with a Typst upgrade | Outside our control |

## Roadmap

**Priority:** P1 is needed for the objective, P2 adds clear value, and P3 is
useful later. **Size:** S, M or L is relative effort, not a time estimate.

```mermaid
flowchart LR
  p0["0. Foundations"] --> p1["1. Trustworthy<br/>steps"]
  p1 --> p2["2. Anchored<br/>prose"]
  p2 --> p3["3. Human<br/>sign-off"]
  p1 --> p4["4. Tabular<br/>data"]
  p4 --> p5["5. Bioinformatics<br/>data"]
  p4 --> p6["6. Arrays, imaging,<br/>geospatial data"]
  p3 --> p7["7. Scale and<br/>sharing"]
```

There are two tracks after phase 1. **Phases 2 and 3 come first when effort is
limited**, because they serve the objective directly. Phase 4 needs only phase
1, so it can run alongside them.

### Phase 0: Foundations

**Goal:** make it safe to change Provenance, and easy for agents to use it.

| Item | Priority | Size |
|---|---|---|
| Run the standard and BusyBox test suites on every push | P1 | S |
| `AGENTS.md`: the rules, the `verify --json` loop, and what agents must not do | P1 | S |
| Give the gate's evaluation the same fonts and options as the compile | P1 | S |
| Choose and add a licence (the owner's decision) | P1 | S |

**Done when:** a change that breaks a test is blocked before merging, and an
agent given only `AGENTS.md` can add a metric and reach a passing gate.

### Phase 1: Trustworthy steps

**Goal:** the deterministic base that prose is anchored to must itself be
sound.

| Item | Priority | Size |
|---|---|---|
| Cache a step again after it was rerun with a different result. Today a step that is not repeatable, once rerun because an object was lost, always runs again | P2 | S |
| Notice an input that changes while its step is running | P2 | S |
| Detect undeclared inputs: run each step in a directory that holds only its declared inputs | P1 | M |
| `make reproduce`: run every step twice without the cache and compare the bytes | P1 | M |
| Canonicaliser option, `cas-put -c`: store records in a standard order and keep the original file's hash | P1 | M |
| Strict profile: record every relaxed check in `verify.json` and the results lock, and mark the paper | P1 | S |

An isolated directory does not stop a step from using an absolute path or the
network. Where the platform offers stronger isolation it can be used, and the
documentation must say which protection is active.

**Done when:** tests show that an undeclared input fails the build, a step
with varying output is named, a reordered dataset gives the same results and
dataset root, and a paper built with a relaxed check says so.

### Phase 2: Anchored prose

**Goal:** no unclassified statement in a checked section.

| Item | Priority | Size |
|---|---|---|
| `#interpretation[...]`: marks a sentence as judgement for the author to approve | P1 | S |
| Sentence coverage: in strict sections, every sentence needs an anchor or an interpretation mark, and the rest are findings | P1 | L |
| A required reason on `#literal[...]` | P1 | S |
| Lint the title and other metadata | P1 | S |
| Generated phrases for direction, comparison and size of change, so the wording comes from the values | P1 | M |
| Linked metrics: an estimate carries its interval, sample size and test, and is cited with them | P2 | M |
| Supporting passage: each citation may quote the text it relies on, which the author sees at review | P2 | M |
| Word lists for other languages | P3 | M |

An anchor inside a sentence shows that the sentence has a checked element. It
does not show that every word follows from it. Generated phrases close that
gap where they are used, and the author's review covers the rest.

**Done when:** adding an unanchored sentence to a strict section fails with a
finding that lists the ways to fix it, and the report gives coverage by class.

### Phase 3: Human sign-off

**Goal:** the author's responsibility is explicit, and an agent cannot stand
in for it.

| Item | Priority | Size |
|---|---|---|
| `make review`: show what needs judgement since the last signature, with each claim beside its test, and each literal, interpretation and citation | P1 | M |
| `make sign`: sign that record, the lock and the paper's hashes with the author's SSH or GPG key | P1 | M |
| Check signatures in the gate, against a list of authors | P1 | M |
| Show the state in the paper: draft, or signed by whom | P1 | S |
| Several authors, each signing the whole paper or a section | P2 | M |

`make accept` keeps its role for results. A signature is a separate and
stronger statement, and any later change to what was signed makes it stale.
This works only if the agent cannot reach the key, so the setup guide should
recommend a key that needs a passphrase or a hardware touch. The list of
authors needs protection too, for example by review rules on the repository.

**Done when:** an unsigned or changed paper is always marked as a draft, and
tests show that a wrong key, or a change after signing, is rejected.

### Data adapters (phases 4 to 6)

The core stays POSIX `sh` and SQLite. Each format is an optional adapter, and
its tool is needed only when that format is used. An adapter is one executable
in `adapters/` that can:

1. **describe** a file: its columns or fields, types and record count;
2. **canonicalise** it: write it in one standard order and encoding;
3. **export** it, or part of it, to a form that SQL steps can read;
4. report its **tool and version**, which becomes part of the action hash.

If a tool is missing, the build stops with a finding that says how to install
it. Each adapter ships with a fixture, a known-answer test and a broken file
that must be rejected.

The tools below are candidates to evaluate. None has been tested with
Provenance yet.

| Format | Candidate tool | Standard form | Main risk |
|---|---|---|---|
| TSV, compressed CSV | SQLite, `gzip` | Sorted records, decompressed | Quoting rules |
| JSON Lines | `jq` | Sorted keys, sorted records | Large or high-precision numbers |
| SQLite | SQLite | Sorted dump of the declared tables | File bytes change without a data change |
| Parquet | DuckDB | Sorted export | Types with no CSV equivalent |
| Excel | To be chosen | One declared sheet, values only | Dates, formulas, gene names already altered by Excel |
| FASTA, FASTQ | `awk` | Records sorted by full content | Pairs must stay in step |
| BED, GFF | `sort` | Sorted lines, headers kept | Mixed coordinate conventions |
| VCF, BCF | `bcftools` | Sorted and normalised, volatile headers removed | Needs the matching reference genome |
| SAM, BAM, CRAM | `samtools` | Sorted on the full record, volatile headers removed | Size; CRAM needs its reference |
| HDF5, NetCDF, AnnData | HDF5 and NetCDF tools | Hash of each declared array and its attributes | File bytes vary with compression and layout |
| Zarr | To be chosen | Hash of each declared array | A dataset is a directory |
| TIFF, OME-TIFF, GeoTIFF | libtiff, GDAL | Decoded pixels plus declared metadata | Lossy compression, very large files |
| GeoPackage | GDAL | Sorted features, fixed coordinate precision | Coordinate reference systems |
| DICOM | DCMTK | Decoded pixels plus declared tags | Patient identifiers |

Sorting is always a choice made for each dataset, never a default. It would
hide a real difference where order carries meaning.

### Phase 4: Tabular data

**Goal:** the common table formats work as easily as CSV does now.

| Item | Priority | Size |
|---|---|---|
| The adapter interface, with CSV moved onto it first | P1 | M |
| Contracts that apply to any table, and allow declared missing values | P1 | M |
| TSV, compressed CSV, JSON Lines and SQLite | P1 | M |
| Parquet | P1 | M |
| Excel | P2 | M |

**Done when:** the sample dataset, saved in each supported format, passes the
same contract and gives the same metrics and figures.

### Phase 5: Bioinformatics data

**Goal:** sequence data with an identity that does not depend on thread order.

| Item | Priority | Size |
|---|---|---|
| Datasets made of several files: paired reads, indexes, reference genomes | P1 | M |
| FASTA, FASTQ, BED and GFF | P1 | M |
| VCF and BCF | P1 | M |
| SAM, BAM and CRAM | P2 | L |
| Contracts for sequence data: read counts, lengths, allowed contigs, matching pairs | P2 | M |

**Done when:** the same records produced with 1 thread and with 8 give the
same dataset root, and a file with one changed record does not.

### Phase 6: Arrays, imaging and geospatial data

**Goal:** large and binary data, without copying all of it.

| Item | Priority | Size |
|---|---|---|
| Datasets stored by reference: hash and location recorded, file left in place | P1 | M |
| HDF5, NetCDF and AnnData | P1 | L |
| Zarr | P2 | M |
| TIFF, OME-TIFF, GeoTIFF and GeoPackage | P2 | L |
| DICOM, which must fail when patient identifiers are present | P3 | L |

**Done when:** a dataset larger than the free disk space can be registered,
verified and cited, and rewriting an array file with different compression
does not change its identity.

### Phase 7: Scale and sharing

**Goal:** long-lived projects and independent checking.

| Item | Priority | Size |
|---|---|---|
| Signed RO-Crates that a reader can verify without rebuilding | P2 | M |
| Several manuscripts in one repository | P2 | M |
| Store clean-up that keeps everything a paper or signature needs | P2 | M |
| Optional pinned container for each step | P3 | L |

**Done when:** someone with only the crate and the author's public key can
confirm what was signed and trace any value to its dataset.

## The loop once phases 0 to 3 are done

1. The agent drafts or edits the paper, using keys from the manifest.
2. The gate returns findings, including any sentence that has no class.
3. The agent fixes each one: it anchors the sentence, uses a generated phrase,
   marks it as interpretation or removes it.
4. Steps 2 and 3 repeat until nothing is unclassified.
5. The author reviews what needs judgement, and sends work back or signs.
6. A later change to the data or text makes the signature stale, and the loop
   starts again.

Each round leaves less for the author to check by hand, and what remains is
what needs a person.

## Measuring progress

- **Coverage:** share of sentences in each class, and the number unclassified.
- **Detection:** share of planted errors that are caught, such as a wrong
  number, an invented key, a mismatched claim, a reordered file or an
  undeclared input.
- **Agent recovery:** share of findings an agent fixes without human help, and
  the number of rounds it takes.
- **Author effort:** number of items the author must review before signing.
- **Speed:** time from an edit to a result, now about 1 second on the sample
  paper.

Coverage alone can be gamed by marking everything as interpretation, so it
should always be reported together with author effort.

## Not planned

- **An AI model as a pass or fail check.** Its answers are not deterministic.
  A model may suggest problems for the author to consider, outside the gate.
- **Judging scientific merit,** or whether an analysis suits the question.
- **A hosted service.** Provenance stays a set of files that can be run and
  read locally.

## Open questions

These need a decision from the project's owner:

1. Which licence should the project use?
2. Which sections should be strict by default? Abstract, Methods and Results
   are the likely choice, with Introduction and Discussion optional.
3. Must every co-author sign, or only the corresponding author?
4. Above what size should a dataset be stored by reference?
