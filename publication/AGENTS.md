# Guide for AI agents: the paper about merklepdf

Run every command in this folder, `publication/`. The names of metrics, steps and scripts
in the examples below are made up: the paper has no data yet. `../manuscript/` is the
sample paper of merklepdf, not this one.

This paper is made with merklepdf. Its numbers, figures and references come from
recorded steps, and `mpdf verify` refuses the paper when the text and the results
do not match. Your work is done when `mpdf verify` passes and the author has seen
what only they can judge.

## Rules

1. **Never type a result.** Cite it with `#metric("key")`. This includes numbers
   written as words.
2. **Never state a comparison without its test.** Put it in
   `#claim("test")[sentence]`. The test must say what the sentence says: a test
   that is true for another reason is an error that no program finds.
3. **Never invent a reference.** Add it by DOI, and read the work, or tell the
   author that you have not: the checks prove that it exists, not that it
   supports your sentence.
4. **Never use `#literal()`, `#statement[]` or `#interpretation[]` to silence a
   finding.** First look for what can back the sentence. They are for what nothing can
   compute, the author has to approve each one, and a literal needs its true reason.
5. **Never run `mpdf accept`.** It records the results as approved, and that is the
   author's decision. Show them the changes that `mpdf verify` lists.
6. **Never run `mpdf sign`,** and never edit `text/paper.authors`,
   `text/paper.review` or `text/paper.signatures/`. A signature says that a
   person has read the paper and stands behind it. Never ask for a key or a passphrase.
7. **Never relax a check:** set no `MPDF_` variable, and do not loosen a `.schema`
   file, a metric's limits or a known answer to make a finding go away. If one of
   them is wrong, say so and let the author decide.
8. **Never edit what is generated:** `build/`, `.cas/`, `provenance.db`,
   `text/paper.lock` and `references/references.json`. Leave
   `text/mpdf.typ` and `../bin/` alone too.

If the data do not support a sentence, change the sentence. Do not change the
analysis until it does.

## The loop

```sh
mpdf verify          # build, check, and write build/verify.json
```

Read `build/verify.json`. While `ok` is `false`, take each item of `findings` whose
`severity` is `error`:

| Field | Meaning |
|---|---|
| `check` | The kind of problem |
| `key` | What to fix: a metric, a figure, a test, or `file:line:column` |
| `page` | Where it is in the paper |
| `expected`, `actual` | What was wanted and what was found. For an unknown key, `expected` lists the valid ones |
| `hint` | How to fix it |

Fix the cause, then run `mpdf verify` again. Read the warnings and notes as well.

**The finding `lock` is different.** It says that a result, claim, reference,
literal, marked sentence or named script is not what the author last accepted. If you did not mean
to change it, find out why it changed. If you did, stop there and report the
change. In a new paper, "no results lock" means that nothing has been accepted
yet. When `lock` findings are the only errors left, your part is done.

**The finding `unsigned` is not yours to fix.** It says that the paper is a draft, or has
changed since an author signed it. Tell the author. A finding `signature` is for them too.

## Where things are

| File | What it holds |
|---|---|
| `mpdf.toml` | The datasets, tools and steps, and the paper's own files |
| `text/paper.typ` | The text, in [Typst](https://typst.app/docs) |
| `data/` | The datasets, each with a `.schema` that says what it must look like |
| `kat/` | Small datasets with answers worked out by hand |
| `build/provenance.json` | Every metric and artifact, with its value and its step. Made by the build |

The scripts of the steps are where `mpdf.toml` says. `mpdf list metrics` shows the
tables that hold metrics.

## Writing

Import what you use at the top of the paper:
`#import "mpdf.typ": claim, computed-by, direction, metric, paper, source, verified-fig`

| To write | Use |
|---|---|
| A value | `#metric("rise")` |
| A value with its unit | `#metric("rise", unit: "mm")`. It fails if the recorded unit differs |
| A small count as a word | `#metric("n_doses", words: true)` |
| A value with its interval | `#estimate("rise", unit: auto)`, if the table has `rise.low` and `rise.high` |
| Up or down | `The response #direction("rise")`: "rose", "fell" or "did not change" |
| More or less | `#comparison("a", "b")`: "higher than"; `#change("a", "b")`: "rose by 12%" |
| Another comparison or trend | `#claim("mean_highest > mean_lowest")[The response rose]` |
| A figure | `#verified-fig("response", [Caption.], alt: "What it shows") <fig:response>`, and `@fig:response` in the text |
| The script behind a result | `#computed-by("rise", "analysis/summary.awk")` |
| A dataset or another source file | `#source("data/doses.csv")` |
| A reference | `@key`, with `#verified-bibliography()` at the end |
| A reference with the text it relies on | `#cited(<key>, passage: "...", where: "p. 3")` |
| A definition, a method or another plain fact that nothing computes | `#statement[We define drift as the slope over time.]` |
| A judgement | `#interpretation[A drift this small rarely matters in practice.]` |
| A fixed number that nothing computes | `#literal(reason: "whisker length of a box plot")[1.5]` |

Prefer the phrases that follow from the values: they cannot contradict them. A passage
must be copied word for word from the work itself. If you have not read it there, write
`@key` and tell the author.

A claim's test is Typst code. It can use every numeric metric by its key, with
`>`, `<`, `==`, `and`, `or`, `not` and `calc.abs()`.

Words such as "largest", "higher" and "similar" count as comparisons wherever they
stand, also when the metric is itself a maximum. Test what the sentence compares, or
say it another way: "the readings went up to" instead of "the largest reading was".

### Every sentence needs something behind it

In the abstract, Methods and Results, or the sections in `paper(strict: ...)`, each
sentence needs a metric, a claim, a verified figure, a named file or a reference. The
finding `coverage` lists those that have none. For each, in this order:

1. Back it, if a result, a file or a reference can. Add the metric if it is missing.
2. Remove it, if nothing supports it and the paper does not need it.
3. Otherwise mark the whole sentence with `#statement[]` or `#interpretation[]`.

An anchor must support the sentence. Do not add an unrelated metric or reference to make
the finding go away, and do not shorten the list of strict sections.

## Adding a value

1. Find the step whose table has `metrics = true` in `mpdf.toml`, or add a step.
2. Let its script print one more line, with tabs between the columns:
   `key`, value, unit, description, limits. `-` means none. Limits look like
   `int >=1`, `>=0` or `[0,1]`.
3. Work out the answer by hand for the small dataset, in `kat/<name>/metrics.tsv`:
   the key, a tab and the answer. Show the working in a comment, which starts with
   `#`. Do not copy the program's output: that would test nothing.
4. Cite it in the paper and run `mpdf verify`.

## Adding a figure or another step

Add a table to `mpdf.toml`:

```toml
[step.response]
run = ["gnuplot", "-e", "out='{out}'", "analysis/response.gp"]
stdin = "build/data.csv"
inputs = ["analysis/response.gp"]
tools = ["gnuplot"]
out = { path = "build/response.svg", key = "response", type = "image/svg+xml" }
```

- **List every file that the step reads** in `inputs` or `stdin`, its own script
  too. The step runs in a folder that holds only these, so it fails if one is
  missing, and the finding names it. Do not turn that off with `isolate = false`:
  leave that to the author.
- `{out}` becomes the path to write to. Without it, what the command prints is the
  output.
- Name each program in `tools`, with a `[tool.NAME]` table that says how to ask for
  its version.
- The same input must always give the same bytes: write no dates, set the seed of
  random numbers, and sort what has no order of its own. `mpdf reproduce` runs every
  step twice more and names those that vary.

## Adding a reference

1. Add a line to `references/references.tsv`, with tabs between the columns: key, DOI, family name of
   the first author, year, and some words of the title.
2. Run `mpdf references`. It asks doi.org, so it needs the network. If it does not
   agree with your line, you may have the wrong work: look it up again rather than
   copying what the registry says.
3. Cite it with `@key`.

## What to tell the author

Once no errors are left, or only `lock`, `mpdf review` lists every sentence with what stands behind it.
Read it as the author will, and first correct each sentence that says more than its
test, passage or value. When you hand the paper back, ask the author to run it, and list:

- each `lock` change, with the old and the new value;
- each `#literal()` you added and why;
- each `#statement[]` and `#interpretation[]` you added or changed, word for word;
- each new `#claim`, with its test beside its sentence;
- each new reference, whether you read it, and each passage you quoted;
- sentences outside the strict sections that are your interpretation;
- whether the paper was signed before, and so needs new signatures;
- the warnings and notes that are left.
