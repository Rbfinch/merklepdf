// mpdf.typ: provenance-aware helpers for merklepdf manuscripts.
//
// Every value or figure placed with these helpers emits a `<prov-ref>`
// metadata marker. The gate (mpdf verify) queries those markers after the
// build and fails if any citation is stale, unverified, corrupted, or traces
// back to a different dataset root.
//
//   #metric("mean")                      inline scalar from the manifest
//   #metric("mean", unit: auto)          ... with its recorded unit (or unit: "a.u."
//                                        to fail unless that is the recorded unit)
//   #cited-values()                      table of cited metrics with units and descriptions
//   #verified-bibliography()             bibliography generated from DOI registry metadata
//   #verified-fig("fig1", [Caption])     figure from a CAS-pinned image
//                                        (SVG, PNG, JPEG, GIF, WebP or PDF)
//   #allow-datasets("a", "b")            permit citations from several datasets
//   #claim("slope > 0")[it rises]        a sentence backed by a test on metrics
//   #estimate("slope", unit: auto)       a value with its interval and sample size
//   #direction("slope")                  "rose", "fell" or "did not change", from the
//                                        value; also #comparison("a", "b") for "higher
//                                        than" and #change("a", "b") for "rose by 12%"
//   #cited(<key>, passage: "...")        a citation with the text it relies on
//   #interpretation[...]                 a judgement, which the author vouches for
//   #statement[...]                      a definition, a method or another plain fact
//                                        that the author vouches for
//   #literal(reason: "...")[1.5]         a deliberate constant (exempt from the lint)
//   #computed-by("slope", "queries/x.sql")  a Methods statement: the step that made
//                                        the metric (or artifact) used that file
//   #source("plots/fig1.gp")             a file named in the text, checked to lie
//                                        upstream of something the paper cites
//   #lineage-root()                      the hash of the results' whole history. It
//                                        covers tool versions, so a PDF that shows it
//                                        can differ between computers
//   #show: paper.with(title: ..., ...)   document template (applies the lint)
//
// Prose lint: inside the template, every number in the text records a
// <prov-bare> marker unless it comes from #metric(), #literal[], generated
// numbering (headings, footnotes, equations, figures, lists), a reference, or raw/code.
// In equations, integers (exponents, constants) pass and decimals are
// flagged. Number words ("three", "twice") record <prov-bare-word>: write
// them with #metric(key, words: true). Comparisons and statistical words
// ("fastest", "higher", "similar", "significant", "correlated") record
// <prov-unbacked> unless they are inside a #claim() body. Project file paths
// ("queries/summary_stats.sql", "fig1.gp"), in text or raw, record
// <prov-path> unless named with #source() or #computed-by(). #literal[]
// exempts deliberate text from all of these. The gate fails on the markers
// (MPDF_LINT=warn reports them only, MPDF_LINT=off skips the lint).
//
// Coverage: in the strict sections (`paper(strict: ...)`; Abstract, Methods and
// Results by default) every sentence needs a value, a figure, a claim, a checked
// file or a reference, or one of the two marks above. The template records the
// text of each paragraph in a <prov-block> marker, and the gate classifies its
// sentences (MPDF_COVERAGE=warn reports only, MPDF_COVERAGE=off skips it).
//
// The same source compiles to PDF (paged) and HTML (--features html). In HTML
// the citations carry data-* attributes holding their hashes.

#let manifest = json("/build/provenance.json")

// --- Unknown keys -----------------------------------------------------------
// When the paper names a key that does not exist (a typo, or a key an AI
// draft invented), the error says which key, suggests the closest known one
// and lists them all, so the writer (or an agent reading the verify report)
// can correct it without searching. The format is fixed, because
// the gate reads it back into the finding's expected/actual/hint:
//   mpdf: unknown <what> 'KEY' (<where>); did you mean 'BEST'?; known: A, B, C

// Edit distance between two strings (insertions, deletions, substitutions).
#let _lev(a, b) = {
  let a = a.clusters()
  let b = b.clusters()
  let prev = range(b.len() + 1)
  for i in range(a.len()) {
    let cur = (i + 1,)
    for j in range(b.len()) {
      cur.push(calc.min(prev.at(j + 1) + 1, cur.at(j) + 1, prev.at(j) + if a.at(i) == b.at(j) { 0 } else { 1 }))
    }
    prev = cur
  }
  prev.last()
}

// The closest key, if it is close enough to be a likely typo.
#let _nearest(key, keys) = {
  let best = none
  let bd = 0
  for k in keys.sorted() {
    let d = _lev(lower(key), lower(k))
    if best == none or d < bd { best = k; bd = d }
  }
  if best != none and bd <= calc.max(2, calc.quo(key.clusters().len(), 3)) { best } else { none }
}

#let _unknown(what, key, keys, where: "not in build/provenance.json") = {
  let near = _nearest(key, keys)
  ("mpdf: unknown " + what + " '" + key + "' (" + where + ")"
    + (if near != none { "; did you mean '" + near + "'?" } else { "" })
    + "; known: " + (if keys.len() == 0 { "(none)" } else { keys.sorted().join(", ") }))
}

#let short(h, n: 12) = if h == none or h == "" { "—" } else { h.slice(0, n) }

// The hash of the whole history behind the results: data, commands, settings and
// tool versions. All of it, because a shortened hash is easier to imitate.
#let lineage-root() = {
  let root = manifest.at("lineage_root", default: none)
  assert(root != none, message: "mpdf: build/provenance.json has no lineage_root; it was made by mpdf 0.1, so build again with 0.2 or newer")
  raw(root)
}

// --- Number lint ------------------------------------------------------------
#let _exempt = state("prov-lint-exempt", 0)
#let _in-math = state("prov-lint-math", 0)
#let _NUM = regex("\d+(?:[.,]\d+)*")

// Content whose digits are not prose numbers (values, numbering, hashes).
#let _quiet(body) = {
  _exempt.update(n => n + 1)
  body
  _exempt.update(n => n - 1)
}

// A deliberate constant in the prose, with the reason why nothing computes it:
//   whiskers at #literal(reason: "whisker length of a box plot")[1.5] IQR
// Recorded as <prov-literal> so reviewers can list every exemption.
#let literal(body, reason: none) = {
  let t = if type(body) == str { body } else if body.has("text") { body.text } else { repr(body) }
  [#metadata((text: t, reason: reason))<prov-literal>]
  _quiet(body)
  [#metadata(none)<prov-literal-end>]
}

// Number words ("three", "twice") are numbers too: they go stale when the
// data changes. "one" is left out (too common as a pronoun).
#let _NUMWORD = regex("(?i)\\b(two|three|four|five|six|seven|eight|nine|ten|eleven|twelve|thirteen|fourteen|fifteen|sixteen|seventeen|eighteen|nineteen|twenty|thirty|forty|fifty|sixty|seventy|eighty|ninety|hundred|thousand|million|billion|twice|thrice|dozen)\\b")

// Comparisons and statistical language: a claim about the data that a
// #claim() test should back.
#let _COMPARE = regex("(?i)\\b((fast|slow|high|low|larg|small|wid|narrow|great|strong|weak|steep|shallow)(er|est)|similar(ly)?|comparabl[ey]|significant(ly)?|correlat[a-z]*|outperform[a-z]*|exceed[a-z]*|doubled|halved)\\b")
#let _claimed = state("prov-lint-claimed", 0)

// A project file named in the prose: a path under a project directory, or a
// file name with a script or data extension.
#let _PATH = regex("\\b(?:(?:bin|queries|plots|analysis|data|kat|schema|manuscript|tests)/[\\w.-]+(?:/[\\w.-]+)*|[\\w-]+(?:/[\\w.-]+)*\\.(?:sql|gp|sh|awk|py|R|r|jl|csv|tsv|typ|mk))\\b")

// --- The text as the gate reads it -------------------------------------------
// Typst can take content apart before it is laid out, except what a `context`
// makes. So a helper that uses one says before it what it shows:
//   kind "text": the text `value`
//   kind "claim", "mark": `body`, inside a claim or a mark
//   kind "figure": a figure or table of checked values, labelled `value`
#let _said(kind, value, body: none) = [#metadata((kind: kind, value: value, body: body))<prov-said>]

#let _sequence = [*a* b].func()
#let _styled = { set text(red); [a] }.func()
#let _space = [ ].func()
#let _context = (context none).func()
#let _label-of(it) = if it.has("label") { str(it.label) } else { "" }
#let _is-said(it) = type(it) == content and it.func() == metadata and _label-of(it) == "prov-said"

// Every marker with one of these labels, anywhere in some content.
#let _find(it, labels) = {
  if type(it) == array { return it.map(x => _find(x, labels)).flatten() }
  if type(it) != content { return () }
  if it.func() == metadata {
    if _label-of(it) in labels { return (it,) }
    return if _is-said(it) { _find(it.value.body, labels) } else { () }
  }
  it.fields().values().map(x => _find(x, labels)).flatten()
}

// The symbols of an equation in a row, without their arrangement.
#let _formula(it) = {
  if type(it) == str { return it }
  if type(it) == symbol { return str(it) }
  if type(it) == array { return it.map(_formula).join(default: "") }
  if type(it) != content or it.func() == _context { return "" }
  if it.func() == _space { return " " }
  if it.func() == metadata {
    return if _is-said(it) and it.value.kind == "text" { it.value.value } else { "" }
  }
  if it.has("text") { return _formula(it.text) }
  it.fields().values().map(_formula).join(default: "")
}

// The text and the markers of some content, in order, as pairs of kind and value:
//   t text typed by the author    s text that a helper shows     x raw text
//   a something checked           r a reference or citation      e an equation
//   f the label of a figure with checked content                 h a heading
//   ? text that only the layout knows                            b a break
//   item, claim, mark, lit, note  the start of such a part; `end` ends it
#let _BREAK = (("b", ""),)
#let _tokens(it) = {
  if type(it) == str { return (("t", it),) }
  if type(it) != content { return () }
  let f = it.func()
  if f == _sequence {
    let all = ()
    let said = false
    for c in it.children {
      if said and c.func() == _context { said = false; continue }
      if _is-said(c) { said = true }
      all += _tokens(c)
    }
    return all
  }
  if f == _styled { return _tokens(it.child) }
  if f == _space or f == linebreak or f == h { return (("t", " "),) }
  if f == raw { return if it.at("block", default: false) { _BREAK } else { (("x", it.text),) } }
  if f == smartquote { return (("t", if it.at("double", default: true) { "\"" } else { "'" }),) }
  if f == metadata {
    let label = _label-of(it)
    if label == "prov-ref" or label == "prov-method" { return (("a", it.value.kind),) }
    if label == "prov-literal" { return (("lit", ""),) }
    if label == "prov-literal-end" { return (("end", "lit"),) }
    if label != "prov-said" { return () }
    let (kind, value, body) = it.value
    if kind == "text" { return (("s", value),) }
    if kind == "cite" { return (("r", value),) }
    if kind == "figure" { return _BREAK + (("f", value),) + _BREAK }
    return ((kind, value),) + _tokens(body) + (("end", kind),)
  }
  if f == ref { return (("r", str(it.target)),) }
  if f == cite { return (("r", str(it.key)),) }
  if f == math.equation {
    return (("e", _formula(it.body)),) + if _find(it.body, ("prov-ref",)).len() > 0 { (("a", "metric"),) }
  }
  if f == figure {
    let checked = _find(it, ("prov-ref",)).len() > 0
    return _BREAK + if checked { (("f", _label-of(it)),) + _BREAK }
  }
  if f == heading {
    let depth = if type(it.at("level", default: auto)) == int { it.level } else { it.at("depth", default: 1) }
    let words = _tokens(it.body).filter(t => t.first() in ("t", "s", "x")).map(t => t.last()).join()
    return _BREAK + (("h", str(depth) + " " + if words != none { words }),) + _BREAK
  }
  if f == footnote { return (("note", ""),) + _tokens(it.body) + (("end", "note"),) }
  if f == list.item or f == enum.item { return _BREAK + (("item", ""),) + _tokens(it.body) + _BREAK }
  if f == terms.item {
    return _BREAK + (("item", ""),) + _tokens(it.term) + (("t", ": "),) + _tokens(it.description) + _BREAK
  }
  if f == _context or f == layout { return (("?", ""),) }
  if f in (parbreak, pagebreak, colbreak, v, table, grid, image, bibliography, outline) { return _BREAK }
  if it.has("text") { return _tokens(it.text) }
  if it.has("children") { return it.children.map(_tokens).join(default: ()) }
  if it.has("body") {
    let inner = _tokens(it.body)
    return if f in (block, align, pad, columns, rect, place, quote) { _BREAK + inner + _BREAK } else { inner }
  }
  ()
}

// The words of a title, caption or description, for `mpdf review`.
#let _wording-of(what, key, it) = {
  let shown = _tokens(it).map(((kind, value)) => {
    if kind in ("t", "s", "x") { value } else if kind == "r" { "@" + value } else if kind == "e" { "$" + value + "$" } else { "" }
  })
  [#metadata((what: what, key: key, text: shown.join(default: "").trim()))<prov-wording>]
}

#let _plain(it) = {
  let words = _tokens(it).filter(t => t.first() in ("t", "s", "x")).map(t => t.last())
  words.join(default: "").trim()
}

// A marker for each paragraph, heading, list item and figure in the tokens.
#let _block-markers(tokens) = {
  let one = ()
  for token in tokens + _BREAK {
    if token.first() != "b" { one.push(token) } else if one.any(t => t.first() != "t" or t.last().trim() != "") {
      [#metadata(one)<prov-block>]
      one = ()
    } else { one = () }
  }
}

// The same content with such a marker before each paragraph, so that it has the
// page. Nothing goes between the items of a list: that would make several lists.
#let _with-blocks(it) = {
  if type(it) != content { return it }
  if it.func() == _styled { return _styled(_with-blocks(it.child), it.styles) }
  if it.func() != _sequence { return _block-markers(_tokens(it)) + it }
  let out = ()
  let run = ()
  let tokens = ()
  let said = false
  let in-list = false
  for c in it.children {
    let f = c.func()
    if said and f == _context { said = false; run.push(c); continue }
    if _is-said(c) { said = true }
    let item = f in (list.item, enum.item, terms.item)
    let t = _tokens(c)
    let breaks = t.any(x => x.first() == "b")
    let nested = breaks and f in (_sequence, _styled)
    if nested or (item != in-list and f != _space and f != parbreak) {
      out += (_block-markers(tokens), ..run)
      (run, tokens) = ((), ())
      in-list = item
    }
    if nested { out.push(_with-blocks(c)); continue }
    run.push(c)
    tokens += t
    if breaks and not in-list {
      out += (_block-markers(tokens), ..run)
      (run, tokens) = ((), ())
    }
  }
  (out + (_block-markers(tokens), ..run)).join()
}

// The lint for text that Typst does not lay out: the description of an image.
#let _lint-plain(it) = context {
  let page = here().page()
  let literal = 0
  let claimed = 0
  for (kind, value) in _tokens(it) {
    if kind == "lit" { literal += 1 }
    if kind == "claim" { claimed += 1 }
    if kind == "end" and value == "lit" { literal -= 1 }
    if kind == "end" and value == "claim" { claimed -= 1 }
    if kind != "t" or literal > 0 { continue }
    for m in value.matches(_PATH) { [#metadata((text: m.text, page: page))<prov-path>] }
    let rest = value.replace(_PATH, " ")
    for m in rest.matches(_NUM) { [#metadata((text: m.text, page: page))<prov-bare>] }
    for m in rest.matches(_NUMWORD) { [#metadata((text: m.text, page: page))<prov-bare-word>] }
    if claimed == 0 {
      for m in rest.matches(_COMPARE) { [#metadata((text: m.text, page: page))<prov-unbacked>] }
    }
  }
}

// Numbering patterns that do not trip the lint.
#let _numbering(pattern) = (..n) => _quiet(numbering(pattern, ..n))

// Content that begins with its own number, such as a heading. That number passes
// the lint, and what follows does not: `_to-come` counts the numbers of the lint
// that the generated text holds.
#let _to-come = state("prov-to-come", 0)
#let _numbered(it, pattern, count, of) = {
  if pattern == none { return it }
  context {
    let shown = numbering(pattern, ..count.at(of.location()))
    let text = if type(shown) == str { shown } else { _plain(shown) }
    _to-come.update(text.matches(_NUM).len())
  }
  it
  _to-come.update(0)
}

#let lint-numbers(body) = {
  show raw: it => {
    context if not it.block and _exempt.get() == 0 and it.text.match(_PATH) != none {
      [#metadata((text: it.text, page: here().page()))<prov-path>]
    }
    _quiet(it)
  }
  show _PATH: it => context {
    if _exempt.get() > 0 or _in-math.get() > 0 { it } else {
      [#metadata((text: it.text, page: here().page()))<prov-path>]
      it
    }
  }
  show ref: it => _quiet(it)
  show cite: it => _quiet(it)
  show math.equation: it => {
    _in-math.update(n => n + 1)
    it
    _in-math.update(n => n - 1)
  }
  // Numbers that Typst makes, also when the paper sets a pattern of its own.
  show heading: it => _numbered(it, it.numbering, counter(heading), it)
  show figure.caption: it => _numbered(it, it.numbering, it.counter, it)
  show outline: it => _quiet(it)
  show enum: it => if type(it.numbering) != str { it } else {
    let (children, numbering, ..rest) = it.fields()
    let _ = rest.remove("label", default: none)
    enum(..rest, numbering: _numbering(numbering), ..children)
  }
  show footnote: it => _quiet(it)
  show footnote.entry: it => _numbered(it, it.note.numbering, counter(footnote), it.note)
  show _NUM: it => context {
    if _to-come.get() > 0 {
      _to-come.update(n => n - 1)
      it
    } else if _exempt.get() > 0 or (_in-math.get() > 0 and not it.text.contains(".")) {
      it
    } else {
      [#metadata((text: it.text, page: here().page()))<prov-bare>]
      it
    }
  }
  show _NUMWORD: it => context {
    if _exempt.get() > 0 or _in-math.get() > 0 { it } else {
      [#metadata((text: it.text, page: here().page()))<prov-bare-word>]
      it
    }
  }
  show _COMPARE: it => context {
    if _exempt.get() > 0 or _claimed.get() > 0 or _in-math.get() > 0 { it } else {
      [#metadata((text: it.text, page: here().page()))<prov-unbacked>]
      it
    }
  }
  [#metadata(true)<prov-lint-active>]
  body
}

// The marker the gate collects. `ref` names the manifest artifact
// whose hash is cited (for metrics: the TSV the value came from).
#let _marker(kind, key, ref, entry) = [#metadata((
  kind: kind,
  key: key,
  ref: ref,
  hash: entry.hash,
  action_hash: entry.action_hash,
  dataset_root: entry.dataset_root,
))<prov-ref>]

// Declare the registered datasets (their keys in mpdf.toml) that this
// paper may cite. Without it, the gate requires every citation to
// trace back to one single dataset root. With it, a citation may combine
// several datasets, but each of its roots must be one of those listed.
#let allow-datasets(..keys) = {
  assert(keys.pos().len() > 0, message: "mpdf: allow-datasets needs at least one dataset key")
  [#metadata((keys: keys.pos()))<prov-datasets>]
}

// `title` is the HTML tooltip; it defaults to the full hash.
#let _badge(hash, title: none) = _quiet(context {
  if target() == "html" {
    html.elem("code", attrs: ("class": "prov-hash", "title": if title == none { hash } else { title }), "#" + short(hash))
  } else {
    text(size: 0.78em, fill: luma(90), raw("#" + short(hash)))
  }
})

// Inline scalar metric, e.g. `#metric("slope")`. Inside an equation, pass
// `math: true`: the <prov-ref> marker is still emitted, but HTML gets a plain
// value, because a <span> is not allowed inside MathML.
//
// Units come from the metrics table (optional third column):
//   #metric("mean")                   value only
//   #metric("mean", unit: auto)       value and its recorded unit ("14.79 a.u.")
//   #metric("mean", unit: "a.u.")     the same, but the compile fails unless
//                                     the recorded unit is "a.u.": the author
//                                     states what the value is measured in
// The description (fourth column) appears in the HTML tooltip and in
// #cited-values().
#let _unit-of(key, m, unit) = {
  if unit == none or unit == false { return none }
  let u = m.at("unit", default: "")
  if unit == auto {
    assert(u != "", message: "mpdf: metric '" + key + "' has no unit in " + m.source + " (add one, or drop unit: auto)")
  } else {
    assert(type(unit) == str, message: "mpdf: metric unit: expects auto or a string")
    assert(u == unit, message: "mpdf: metric '" + key + "' is in '" + (if u == "" { "(no unit)" } else { u }) + "', not '" + unit + "' (" + m.source + ")")
  }
  u
}

#let _tooltip(key, m) = {
  let d = m.at("description", default: "")
  let u = m.at("unit", default: "")
  let l = m.at("limits", default: "")
  ((if d != "" { d + " · " } else { "" }) + (if u != "" { "unit " + u + " · " } else { "" })
    + (if l != "" { "limits " + l + " · " } else { "" }) + m.source + " #" + short(m.hash))
}

// An integer from 0 to 99 in English words ("three", "twenty-one").
#let _words(key, v) = {
  assert(v.match(regex("^\\d{1,2}$")) != none,
    message: "mpdf: metric '" + key + "' = '" + v + "' cannot be written as a word (words: needs an integer from 0 to 99)")
  let n = int(v)
  let ones = ("zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen")
  let tens = ("", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety")
  if n < 20 { ones.at(n) } else {
    tens.at(calc.quo(n, 10)) + if calc.rem(n, 10) > 0 { "-" + ones.at(calc.rem(n, 10)) } else { "" }
  }
}

// `words: true` writes an integer metric as a word ("three"); `words: "cap"`
// capitalises it for the start of a sentence.
#let metric(key, field: "value", math: false, unit: none, words: false) = {
  let m = manifest.metrics.at(key, default: none)
  assert(m != none, message: _unknown("metric", key, manifest.metrics.keys()))
  assert(field in m, message: _unknown("field", field, m.keys(), where: "metric '" + key + "' has no such field"))
  assert(words in (false, true, "cap"), message: "mpdf: metric words: expects false, true or \"cap\"")
  assert(words == false or unit == none, message: "mpdf: metric '" + key + "': use words: or unit:, not both")
  let u = _unit-of(key, m, unit)
  let shown = if words != false {
    let w = _words(key, str(m.at(field)))
    if words == "cap" { upper(w.first()) + w.slice(1) } else { w }
  } else {
    str(m.at(field)) + if u != none { "\u{202F}" + u } else { "" }
  }
  let v = _quiet(if math and u != none { text(shown) } else { shown })
  _marker("metric", key, m.source, m)
  _said("text", shown)
  context if target() == "html" and not math {
    html.elem("span", attrs: (
      "class": "prov-metric",
      "data-key": key,
      "data-hash": m.hash,
      "data-action-hash": m.action_hash,
      "data-dataset-root": m.dataset_root,
      "data-unit": m.at("unit", default: ""),
      "title": _tooltip(key, m),
    ), v)
  } else {
    v
  }
}

#let _numeric = regex("^[-+]?(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?$")

// --- Estimates and phrases ---------------------------------------------------
// What belongs to a value has the value's key, a dot and one of these names, in
// any metrics table: slope.low, slope.high, slope.level (in percent), slope.n,
// slope.p and slope.test.
#let _metric-of(key) = {
  let m = manifest.metrics.at(key, default: none)
  assert(m != none, message: _unknown("metric", key, manifest.metrics.keys()))
  m
}
#let _number-of(helper, key) = {
  let m = _metric-of(key)
  assert(m.value.match(_numeric) != none, message: "mpdf: " + helper + ": metric '" + key + "' = '" + m.value + "' is not a number")
  float(m.value)
}
#let _with-unit(m) = m.value + if m.at("unit", default: "") != "" { " " + m.unit } else { "" }

// `#estimate("slope", unit: auto)`: "0.346 a.u./day (95% CI 0.29 to 0.40, n = 126)".
// It shows what the tables have and cites all of it. `interval` names the kind of
// interval, e.g. "credible interval". `unit` is that of #metric().
#let estimate(key, unit: none, interval: "CI") = {
  let m = _metric-of(key)
  let has(part) = key + "." + part in manifest.metrics
  let parts = ("low", "high", "level", "n", "test", "p").filter(has)
  assert(parts.len() > 0, message: "mpdf: estimate: nothing belongs to metric '" + key
    + "'; add rows such as '" + key + ".low' and '" + key + ".high' to a metrics table, or use #metric()")
  assert(has("low") == has("high"), message: "mpdf: estimate: metric '" + key + "' needs both '" + key + ".low' and '" + key + ".high'")
  let part(name) = metric(key + "." + name)
  let shown = ()
  if has("low") {
    shown.push([#if has("level") [#part("level")% ]#interval #part("low") to #part("high")])
  }
  if has("n") { shown.push([#emph[n] = #part("n")]) }
  if has("test") { shown.push(part("test")) }
  // A table can say "<0.001".
  if has("p") { shown.push([#emph[p] #if not manifest.metrics.at(key + ".p").value.starts-with("<") { "= " }#part("p")]) }
  [#metric(key, unit: unit) (#shown.join[, ])]
}

// Words that follow from values, so they cannot contradict them. The values are
// the printed ones: what looks equal to the reader is called equal.
#let _phrase(kind, keys, shown) = {
  for key in keys {
    let m = _metric-of(key)
    _marker("metric", key, m.source, m)
  }
  [#metadata((kind: kind, keys: keys, shown: shown))<prov-phrase>]
  _said("text", shown)
  let tip = "from the values: " + keys.map(key => key + " = " + _with-unit(_metric-of(key))).join(", ")
  context if target() == "html" {
    html.elem("span", attrs: ("class": "prov-phrase", "title": tip), _quiet(shown))
  } else { _quiet(shown) }
}
#let _wording(helper, words, from, to) = assert(
  type(words) == array and words.len() >= from and words.len() <= to and words.all(w => type(w) == str and w.trim() != ""),
  message: "mpdf: " + helper + " words: expects " + str(from) + (if to > from { " or " + str(to) }) + " texts",
)

// `#direction("slope")`: the sign of a slope or a difference. With an interval
// (slope.low and slope.high) that includes zero it says "did not clearly change".
// `words:` gives other wording in the same order; without a fourth text the third
// also stands for "not clearly".
#let direction(key, words: ("rose", "fell", "did not change", "did not clearly change")) = {
  _wording("direction", words, 3, 4)
  let v = _number-of("direction", key)
  let ends = (key + ".low", key + ".high").filter(k => k in manifest.metrics)
  let unclear = if ends.len() == 2 {
    let (low, high) = ends.map(k => _number-of("direction", k))
    low <= 0 and high >= 0
  } else { false }
  _phrase("direction", (key,) + if ends.len() == 2 { ends },
    if v == 0 { words.at(2) } else if unclear { words.last() } else if v > 0 { words.at(0) } else { words.at(1) })
}

#let _same-unit(helper, a, b) = {
  let (one, other) = (a, b).map(key => _metric-of(key).at("unit", default: ""))
  assert(one == other, message: "mpdf: " + helper + ": metric '" + a + "' is in '" + one + "' and '" + b + "' in '" + other + "'")
  one
}

// `#comparison("a", "b")`: whether a is "higher than", "lower than" or "the same as" b.
#let comparison(a, b, words: ("higher than", "lower than", "the same as")) = {
  _wording("comparison", words, 3, 3)
  let (x, y) = (a, b).map(key => _number-of("comparison", key))
  let _ = _same-unit("comparison", a, b)
  _phrase("comparison", (a, b), if x > y { words.at(0) } else if x < y { words.at(1) } else { words.at(2) })
}

// A number with a fixed count of decimals.
#let _fixed(value, digits) = {
  let text = str(calc.round(value, digits: digits))
  if digits == 0 { return text.split(".").first() }
  let (whole, ..rest) = text.split(".")
  let decimals = rest.at(0, default: "")
  whole + "." + decimals + "0" * (digits - decimals.len())
}

// `#change("before", "after")`: "rose by 12%", from the first value to the second.
// `percent: false` gives the difference in the values' unit. It is worked out from the
// printed values; `digits` are its decimals.
#let change(a, b, percent: true, digits: auto, words: ("rose by", "fell by", "did not change")) = {
  _wording("change", words, 3, 3)
  assert(type(percent) == bool, message: "mpdf: change percent: expects true or false")
  assert(digits == auto or (type(digits) == int and digits >= 0), message: "mpdf: change digits: expects a count of decimals")
  let (x, y) = (a, b).map(key => _number-of("change", key))
  let unit = _same-unit("change", a, b)
  assert(not percent or (x > 0 and y >= 0), message: "mpdf: change: a percentage needs a first value above zero and no negative value ('"
    + a + "' = " + _metric-of(a).value + ", '" + b + "' = " + _metric-of(b).value + "); use percent: false")
  let decimals(key) = {
    let v = _metric-of(key).value
    if v.contains(regex("[eE]")) { 2 } else { v.split(".").at(1, default: "").len() }
  }
  let digits = if digits != auto { digits } else if percent { 0 } else { calc.max(decimals(a), decimals(b)) }
  let size = calc.abs(y - x) * if percent { 100 / x } else { 1 }
  // A small change must not read as "by 0%".
  let least = calc.pow(10.0, -digits)
  let shown = if calc.round(size, digits: digits) == 0 { "less than " + _fixed(least, digits) } else { _fixed(size, digits) }
  let unit = if percent { "%" } else if unit == "%" { " percentage points" } else if unit != "" { "\u{202F}" + unit }
  _phrase("change", (a, b), if x == y { words.at(2) } else { words.at(if y > x { 0 } else { 1 }) + " " + shown + unit })
}

// A citation with the passage it relies on, word for word, and where it stands:
//   #cited(<doe2020>, passage: "The sensors drifted.", where: "p. 3")
// The passage is not printed. The author sees it in the HTML, in build/verify.json
// and in the results lock. Nothing compares it with the source.
#let cited(key, passage: none, where: none) = {
  assert(type(key) in (label, str), message: "mpdf: cited expects a reference key, e.g. #cited(<doe2020>, passage: \"...\")")
  let name = str(key)
  assert(type(passage) == str and passage.trim() != "", message: "mpdf: cited: '" + name
    + "' needs passage: \"...\", the text of the source it relies on; without one, write @" + name)
  assert(where == none or type(where) == str, message: "mpdf: cited where: expects a text, e.g. \"p. 3\"")
  [#metadata((key: name, passage: passage, where: where))<prov-passage>]
  _said("cite", name)
  let citation = cite(label(name), supplement: where)
  context if target() == "html" {
    html.elem("span", attrs: ("class": "prov-passage", "title": "relies on: \u{201C}" + passage + "\u{201D}"
      + if where != none { " (" + where + ")" } else { "" }), citation)
  } else { citation }
}

// A table of every metric the document cites (directly or through a claim),
// with value, unit, description and source, for reviewers. Place it in an
// appendix: #cited-values().
// `label:` labels the table so the text can reference it (the output
// hygiene check requires every figure and table to be referenced).
#let cited-values(caption: [Values cited in this document.], label: none) = _said(
  "figure", if label == none { "" } else { str(label) },
) + context {
  let keys = query(<prov-ref>).map(it => it.value).filter(v => v.kind == "metric").map(v => v.key).dedup().sorted()
  let rows = keys.map(k => {
    let m = manifest.metrics.at(k)
    let u = m.at("unit", default: "")
    let d = m.at("description", default: "")
    (raw(k), m.value, if u == "" { [—] } else { u }, if d == "" { emph[no description] } else { d }, raw(m.source))
  })
  let f = figure(
    kind: table,
    caption: caption,
    table(
      columns: (auto, auto, auto, 1fr, auto),
      align: (left, right, left, left, left),
      stroke: none,
      inset: (x: 0.45em, y: 0.3em),
      table.hline(),
      table.header([*Key*], [*Value*], [*Unit*], [*Description*], [*Source*]),
      table.hline(stroke: 0.5pt),
      ..rows.flatten(),
      table.hline(),
    ),
  )
  _quiet(if label == none { f } else { [#f#label] })
}

// --- Verified bibliography ------------------------------------------------
// The bibliography generated by mpdf from DOI registry
// metadata (manuscript/references.tsv + references.json). Cite entries with
// @key as usual. It emits a <prov-ref> marker, so the gate checks the
// generated file like any other artifact, and requires every bibliography in
// the document to be this one.
//
// `extra` adds a hand-written Hayagriva or BibTeX file (root-relative path,
// e.g. "/manuscript/extra.yml") for works without a DOI. Its entries are not
// verified: make verify counts and lists them (MPDF_UNVERIFIED_REFS=error
// fails instead).
#let verified-bibliography(title: auto, style: "ieee", full: false, extra: none) = {
  let a = manifest.artifacts.at("references", default: none)
  assert(a != none, message: "mpdf: no verified bibliography in the manifest (add manuscript/references.tsv, then run mpdf references and mpdf build)")
  _marker("bibliography", "references", "references", a)
  let sources = ("/" + a.path,) + if extra == none { () } else { (extra,) }
  [#metadata((extra: extra != none, full: full))<prov-bibliography>]
  _quiet(bibliography(sources, title: title, style: style, full: full))
}

// --- Claims -----------------------------------------------------------------
// A sentence backed by a test on metrics, e.g.
//   #claim("slope_gamma > slope_alpha and slope_gamma > slope_beta")[gamma drifts fastest]
// `expr` is Typst code evaluated with every numeric metric in scope as a
// float (keys with '.' are not usable). It must name at least one metric and
// yield a boolean. Each named metric is cited (<prov-ref>), so the gate checks
// its provenance, and the gate fails when the claim is false.
// Claim markers are a compile option: `typst compile --input claim-marks=on`
// (`make CLAIM_MARKS=on`). With them, each claim is followed by a tick, or by
// a cross if its test fails (verify also fails then). Off by default.
#let _claim-marks = {
  let v = sys.inputs.at("claim-marks", default: "off")
  assert(v in ("on", "off"), message: "mpdf: claim-marks must be on or off, not '" + v + "'")
  v == "on"
}
// A preview (`mpdf watch`, outside the provenance store) is a
// draft view, not a verified build. `--input preview=on` marks every page
// and the HTML so a preview is never mistaken for the verified paper.
#let _preview = {
  let v = sys.inputs.at("preview", default: "off")
  assert(v in ("on", "off"), message: "mpdf: preview must be on or off, not '" + v + "'")
  v == "on"
}
#let _preview-note = [Preview: not verified (run make verify)]
#let _preview-fill = rgb("#9E3A00")  // dark vermillion: 6:1 on white
// `--input relaxed=TEXT` names the checks that were relaxed for this build, for
// example with MPDF_LINT=warn. The paper shows it on every page.
#let _relaxed = sys.inputs.at("relaxed", default: "")
#let _relaxed-note = _quiet[Relaxed checks: #_relaxed]
// `--input signed=JSON` is the state of the paper's signatures, which mpdf has checked.
// A paper without an author list has none, and shows nothing.
#let _signed = {
  let v = sys.inputs.at("signed", default: "")
  if v == "" { none } else { json(bytes(v)) }
}
#let _signed-date(date) = {
  let (year, month, day) = date.split("-").map(int)
  datetime(year: year, month: month, day: day).display("[day padding:none] [month repr:long] [year]")
}
#let _signed-note = if _signed != none {
  let authors = if _signed.authors > 1 { "authors" } else { "author" }
  _quiet(if _signed.state == "signed" {
    [Signed by #_signed.by.map(s => [#s.name, #_signed-date(s.date)]).join("; ")]
  } else if _signed.state == "partly" {
    [Draft: signed by #_signed.by.len() of #_signed.authors authors]
  } else if _signed.state == "changed" {
    [Draft: changed since it was signed]
  } else {
    [Draft: not signed by its #authors]
  })
}
#let _is-signed = _signed != none and _signed.state == "signed"
#let _claim-tick = rgb("#009E73")   // Okabe-Ito bluish green
#let _claim-cross = rgb("#D55E00")  // Okabe-Ito vermillion

#let _claim-mark(expr, holds, tip) = context {
  let (glyph, fill) = if holds { ("\u{2713}", _claim-tick) } else { ("\u{2717}", _claim-cross) }
  if target() == "html" {
    html.elem("sup", attrs: (
      "class": "prov-mark " + if holds { "holds" } else { "fails" },
      "title": tip,
    ), glyph)
  } else {
    super(text(font: "DejaVu Sans", fill: fill, weight: "bold", glyph))
  }
}

#let claim(expr, body) = {
  assert(type(expr) == str, message: "mpdf: claim expects its test as a string, e.g. \"slope > 0\"")
  let scope = (:)
  for (k, m) in manifest.metrics {
    if not k.contains(".") and m.value.match(_numeric) != none { scope.insert(k, float(m.value)) }
  }
  // Every name in the test must be a numeric metric (or Typst syntax), so a
  // mistyped key is reported with the known keys, not as "unknown variable".
  let syntax = ("and", "or", "not", "in", "true", "false", "none", "calc", "if", "else", "let")
  for m in expr.matches(regex("[A-Za-z_][A-Za-z0-9_-]*")) {
    let before = if m.start == 0 { "" } else { expr.slice(m.start - 1, m.start) }
    let after = expr.slice(m.end).trim(at: start)
    if before.match(regex("[A-Za-z0-9_.]")) != none or after.starts-with("(") or m.text in syntax { continue }
    if m.text in scope { continue }
    let mm = manifest.metrics.at(m.text, default: none)
    if mm != none {
      assert(false, message: "mpdf: claim \"" + expr + "\": metric '" + m.text + "' = '" + str(mm.value) + "' is not a number, so a test cannot use it")
    }
    assert(false, message: _unknown("metric", m.text, scope.keys(), where: "in claim \"" + expr + "\"; only numeric metrics can be tested"))
  }
  let used = scope.keys().filter(k => expr.match(regex("(^|[^A-Za-z0-9_-])" + k + "($|[^A-Za-z0-9_-])")) != none)
  assert(used.len() > 0, message: "mpdf: claim \"" + expr + "\" names no numeric metric; known: " + scope.keys().sorted().join(", "))
  let holds = eval(expr, scope: scope)
  assert(type(holds) == bool, message: "mpdf: claim \"" + expr + "\" is not a boolean test")
  for k in used {
    let m = manifest.metrics.at(k)
    _marker("metric", k, m.source, m)
  }
  [#metadata((
    expr: expr,
    holds: holds,
    values: used.map(k => {
      let m = manifest.metrics.at(k)
      k + "=" + m.value + if m.at("unit", default: "") != "" { " " + m.unit } else { "" }
    }).join(", "),
  ))<prov-claim>]
  // Tooltip: the test, whether it holds, and the values it was evaluated on.
  let tip = "claim " + (if holds { "holds" } else { "FAILS" }) + ": " + expr + " · " + used.map(k => {
    let m = manifest.metrics.at(k)
    k + " = " + m.value + if m.at("unit", default: "") != "" { " " + m.unit } else { "" }
  }).join(", ")
  _said("claim", expr, body: body)
  // Comparisons inside the body are backed by this test (the prose lint
  // skips them); numbers and number words still need #metric().
  let backed = {
    _claimed.update(n => n + 1)
    body
    _claimed.update(n => n - 1)
  }
  context if target() == "html" {
    html.elem("span", attrs: (
      "class": "prov-claim",
      "data-expr": expr,
      "data-holds": if holds { "true" } else { "false" },
      "title": tip,
    ), {
      backed
      if _claim-marks { _claim-mark(expr, holds, tip) }
    })
  } else {
    backed
    if _claim-marks { _claim-mark(expr, holds, tip) }
  }
}

// --- What the author vouches for ----------------------------------------------
// Sentences that no result can back. The words go in the results lock, so the
// author sees each new one before accepting it. The lint still applies inside:
// a mark does not excuse a number or a comparison without a source.
#let _INTERPRETATION = ("interpretation", "the author's judgement", "\u{25C7}")
#let _STATEMENT = ("statement", "stated by the author, not computed", "\u{25CB}")
#let _marked(what, body) = {
  let (kind, note, glyph) = what
  _said("mark", kind, body: body)
  context if target() == "html" {
    let blocks = _tokens(body).any(t => t.first() == "b")
    html.elem(if blocks { "div" } else { "span" }, attrs: ("class": "prov-" + kind, "title": note), {
      body
      if _claim-marks { html.elem("sup", attrs: ("class": "prov-mark", "title": note), glyph) }
    })
  } else {
    body
    if _claim-marks { super(text(font: "DejaVu Sans", fill: luma(90), glyph)) }
  }
}
// A judgement: what a result means, or what should follow from it.
#let interpretation(body) = _marked(_INTERPRETATION, body)
// A definition, a method or another plain fact.
#let statement(body) = _marked(_STATEMENT, body)

// Figure whose image is read from the CAS object named in the manifest, so
// the picture always matches the hash that is cited. Returns a single figure
// element, so a label can follow it: #verified-fig(...) <fig:trend>
// The image format comes from the media type recorded with the artifact
// (CAS objects have no file extension); pass `format:` to override it.
#let _image-formats = (
  "image/svg+xml": "svg",
  "image/png": "png",
  "image/jpeg": "jpg",
  "image/gif": "gif",
  "image/webp": "webp",
  "application/pdf": "pdf",
)

// Tooltip for a figure badge: the step that made it, its inputs, and hashes.
#let _artifact-tooltip(key, a) = {
  let step = a.at("step", default: "")
  let inputs = a.at("inputs", default: ())
  ((if step == "" { key + " (registered input)" } else { "made by step " + step })
    + (if inputs.len() > 0 { " from " + inputs.join(", ") } else { "" })
    + (if a.action_hash != "" { " · action #" + short(a.action_hash) } else { "" })
    + " · file #" + short(a.hash))
}

#let verified-fig(key, caption, width: 100%, alt: none, format: auto) = {
  let a = manifest.artifacts.at(key, default: none)
  assert(a != none, message: _unknown("artifact", key, manifest.artifacts.keys()))
  let fmt = if format != auto { format } else {
    let f = _image-formats.at(a.media_type, default: none)
    assert(f != none, message: "mpdf: artifact '" + key + "' has media type '" + a.media_type
      + "', which is not an image format Typst can embed (give the step -m image/svg+xml, "
      + "image/png, image/jpeg, image/gif, image/webp or application/pdf, or pass format:)")
    f
  }
  // The description can hold #metric(). It is linted like the text.
  let described = if alt == none { none } else { _plain(alt) }
  let img = image("/" + a.cas_path, format: fmt, width: width, alt: described)
  figure(
    kind: image,
    [#context if target() == "html" {
        html.elem("div", attrs: (
          "class": "prov-figure",
          "data-key": key,
          "data-hash": a.hash,
          "data-action-hash": a.action_hash,
          "data-dataset-root": a.dataset_root,
        ), img)
      } else { img }#_marker("figure", key, key, a)#_find(alt, ("prov-ref", "prov-claim", "prov-literal")).join()#_lint-plain(alt)#_wording-of("caption", key, caption)#if alt != none { _wording-of("description", key, alt) }],
    caption: [#caption #_badge(a.hash, title: _artifact-tooltip(key, a))],
  )
}

// --- Checkable Methods statements ------------------------------------------
// The Methods section names scripts as text, and nothing used to check them.
// These helpers name a file and record a <prov-method> marker, so the claim
// "computed by queries/summary_stats.sql" is checked against the provenance
// graph, like a citation:
//
//   #computed-by("slope", "queries/summary_stats.sql")
//   #computed-by(("slope", "intercept"), "queries/summary_stats.sql")
//   #computed-by("fig1", "plots/fig1.gp")      a figure (or any artifact) key
//   #source("data/sample_readings.csv")
//
// computed-by: at compile time, the file must exist and be one of the inputs
// the manifest records for the step that made the metric's table (or the
// artifact). The gate then checks in provenance.db that the step
// ran successfully with this file as an input, and that the file has not
// changed since it ran.
// source: the file must exist; the gate checks that its current
// content lies upstream of at least one thing the paper cites.
// Both print the path in monospace; in HTML a <code class="prov-source">
// whose tooltip says what was checked.
#let _source-text(path, kind, tip) = _quiet(_said("text", path) + context {
  if target() == "html" {
    html.elem("code", attrs: ("class": "prov-source", "data-path": path, "data-check": kind, "title": tip), path)
  } else {
    raw(path)
  }
})

#let _exists(path, who) = {
  assert(type(path) == str and path != "" and not path.starts-with("/"),
    message: "mpdf: " + who + " needs a project-relative path, e.g. \"queries/summary_stats.sql\"")
  let _ = read("/" + path, encoding: none)  // fails the compile if the file does not exist
}

#let computed-by(keys, path) = {
  let keys = if type(keys) == str { (keys,) } else { keys }
  assert(type(keys) == array and keys.len() > 0, message: "mpdf: computed-by needs a metric or artifact key, or a list of them")
  _exists(path, "computed-by")
  let steps = ()
  for key in keys {
    let m = manifest.metrics.at(key, default: none)
    let ref = if m != none { m.source } else { key }
    let a = manifest.artifacts.at(ref, default: none)
    assert(a != none, message: _unknown("metric or artifact", key, (manifest.metrics + manifest.artifacts).keys()))
    let step = a.at("step", default: "")
    assert(step != "", message: "mpdf: computed-by: '" + key + "' is a registered input, not computed by a step")
    let inputs = a.at("inputs", default: ())
    assert(path in inputs, message: "mpdf: '" + key + "' was not computed by " + path + ": its step "
      + step + " used " + (if inputs.len() == 0 { "no recorded inputs" } else { inputs.join(", ") }))
    [#metadata((kind: "computed-by", key: key, path: path, ref: ref, step: step,
      hash: a.hash, action_hash: a.action_hash))<prov-method>]
    steps.push(step)
  }
  _source-text(path, "computed-by", "checked: input of step " + steps.dedup().join(", ")
    + " for " + keys.join(", "))
}

#let source(path) = {
  _exists(path, "source")
  [#metadata((kind: "source", key: "", path: path))<prov-method>]
  _source-text(path, "source", "checked: upstream of results cited in this document")
}

// Document template. In the sections named in `strict`, and their subsections,
// every sentence needs an anchor or a mark. A name stands for each heading that
// contains it: "Methods" also for "Materials and methods".
#let paper(title: none, authors: (), abstract: none, strict: ("Abstract", "Methods", "Results"), body) = {
  assert(type(strict) == array and strict.all(name => type(name) == str and name.trim() != ""),
    message: "mpdf: paper strict: expects a list of section names, e.g. (\"Methods\", \"Results\")")
  set document(title: if title == none { none } else { _plain(title) }, author: authors, date: none)
  // Typst lays footnotes out with the page, where the rules of the text do not reach.
  show footnote.entry: it => lint-numbers(it)
  set heading(numbering: _numbering("1."))
  set math.equation(numbering: _numbering("(1)"))
  set figure(numbering: _numbering("1"))
  set enum(numbering: _numbering("1."))
  let plain-title = title
  let title = if title != none { lint-numbers(title) }
  let plain-abstract = abstract
  let plain-body = body
  let abstract = if abstract != none { lint-numbers(abstract) }
  let body = lint-numbers(body)
  let dag = manifest.dag_root
  let lineage = manifest.at("lineage_root", default: none)
  let byline = authors.join(", ")

  context if target() == "html" {
    html.elem("style", read("style.css"))
    if _preview { html.elem("p", attrs: ("class": "prov-preview", "role": "status"), _preview-note) }
    if _relaxed != "" {
      html.elem("p", attrs: ("class": "prov-relaxed"), [#metadata(_relaxed)<prov-relaxed>#_relaxed-note])
    }
    html.elem("header", attrs: ("class": "prov-header"), {
      html.elem("h1", title)
      html.elem("p", attrs: ("class": "byline"), byline)
      if _signed != none {
        html.elem("p", attrs: ("class": "prov-signed", "data-state": _signed.state), {
          [#metadata(sys.inputs.signed)<prov-signed>#_signed-note]
          // Of a changed paper they would say nothing.
          for s in if _signed.state == "changed" { () } else { _signed.by } {
            html.elem("span", attrs: ("class": "key"), [#s.name: key #html.elem("code", s.key)])
          }
        })
      }
      html.elem("p", attrs: ("class": "prov-dag", "data-dag-root": dag, "data-hash-algo": manifest.hash_algo),
        [Provenance DAG root #html.elem("code", short(dag, n: 16)) (#manifest.hash_algo)])
      if lineage != none {
        html.elem("p", attrs: ("class": "prov-lineage", "data-lineage-root": lineage),
          [Lineage root #html.elem("code", lineage)])
      }
    })
    if abstract != none {
      html.elem("section", attrs: ("class": "abstract"), [*Abstract.* #abstract])
    }
    body
  } else {
    set text(font: "Libertinus Serif", size: 10.5pt, lang: "en")
    set par(justify: true, leading: 0.62em)
    show heading: set block(above: 1.3em, below: 0.7em)
    show figure.caption: set text(size: 0.9em)
    set page(
      paper: "a4",
      margin: (x: 2.3cm, top: 2.4cm, bottom: 2.6cm),
      header: if _preview or _relaxed != "" {
        set text(size: 8pt, fill: _preview-fill, weight: "bold")
        align(center, {
          if _preview { _preview-note }
          if _preview and _relaxed != "" { linebreak() }
          if _relaxed != "" { _relaxed-note }
        })
      },
      // After #pagebreak() or #set page() in the text, the lint covers the
      // footer too. Its page numbers are not prose.
      footer: _quiet(context {
        set text(size: 7.5pt, fill: luma(90))
        if _signed != none [#if _is-signed [Signed] else { text(fill: _preview-fill, weight: "bold")[Draft] } · ]
        [Provenance DAG root #raw(short(dag, n: 16)) · #manifest.hash_algo]
        if _claim-marks [ · #text(font: "DejaVu Sans", fill: _claim-tick, "\u{2713}") checked claim · #text(font: "DejaVu Sans", _INTERPRETATION.last()) interpretation · #text(font: "DejaVu Sans", _STATEMENT.last()) statement]
        h(1fr)
        counter(page).display("1 / 1", both: true)
      }),
    )
    if _relaxed != "" [#metadata(_relaxed)<prov-relaxed>]
    if _signed != none [#metadata(sys.inputs.signed)<prov-signed>]
    [#metadata(strict)<prov-strict>]
    if plain-title != none { _wording-of("title", "", plain-title) }
    align(center)[
      #text(size: 17pt, weight: "bold", title)
      #v(0.4em)
      #text(size: 11pt, byline)
      #if _signed != none {
        v(0.3em)
        text(size: 9pt, fill: if _is-signed { luma(60) } else { _preview-fill },
          weight: if _is-signed { "regular" } else { "bold" }, _signed-note)
      }
    ]
    if abstract != none {
      v(0.8em)
      pad(x: 1.5cm)[
        #set text(size: 9.5pt)
        *Abstract.* #_block-markers((("h", "1 Abstract"),))#lint-numbers(_with-blocks(plain-abstract))
      ]
      v(0.6em)
    }
    _block-markers((("h", "1 "),))
    lint-numbers(_with-blocks(plain-body))
  }
}
