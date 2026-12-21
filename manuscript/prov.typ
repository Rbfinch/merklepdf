// prov.typ: provenance-aware helpers for Provenance PDF manuscripts.
//
// Every value or figure placed with these helpers emits a `<prov-ref>`
// metadata marker. bin/verify-manuscript queries those markers after the
// build and fails if any citation is stale, unverified, corrupted, or traces
// back to a different dataset root.
//
//   #metric("mean")                      inline scalar from the manifest
//   #verified-fig("fig1", [Caption])     figure from a CAS-pinned image
//                                        (SVG, PNG, JPEG, GIF, WebP or PDF)
//   #allow-datasets("a", "b")            permit citations from several datasets
//   #show: paper.with(title: ..., ...)   document template
//
// The same source compiles to PDF (paged) and HTML (--features html). In HTML
// the citations carry data-* attributes holding their hashes.

#let manifest = json("/build/provenance.json")

#let short(h, n: 12) = if h == none or h == "" { "—" } else { h.slice(0, n) }

// The marker verify-manuscript collects. `ref` names the manifest artifact
// whose hash is cited (for metrics: the TSV the value came from).
#let _marker(kind, key, ref, entry) = [#metadata((
  kind: kind,
  key: key,
  ref: ref,
  hash: entry.hash,
  action_hash: entry.action_hash,
  dataset_root: entry.dataset_root,
))<prov-ref>]

// Declare the registered datasets (keys given to `cas-put -r -k`) that this
// paper may cite. Without it, verify-manuscript requires every citation to
// trace back to one single dataset root. With it, a citation may combine
// several datasets, but each of its roots must be one of those listed.
#let allow-datasets(..keys) = {
  assert(keys.pos().len() > 0, message: "prov: allow-datasets needs at least one dataset key")
  [#metadata((keys: keys.pos()))<prov-datasets>]
}

#let _badge(hash) = context {
  if target() == "html" {
    html.elem("code", attrs: ("class": "prov-hash", "title": hash), "#" + short(hash))
  } else {
    text(size: 0.78em, fill: luma(90), raw("#" + short(hash)))
  }
}

// Inline scalar metric, e.g. `#metric("slope")`. Inside an equation, pass
// `math: true`: the <prov-ref> marker is still emitted, but HTML gets a plain
// value, because a <span> is not allowed inside MathML.
#let metric(key, field: "value", math: false) = {
  let m = manifest.metrics.at(key, default: none)
  assert(m != none, message: "prov: unknown metric '" + key + "' (not in build/provenance.json)")
  let v = str(m.at(field))
  _marker("metric", key, m.source, m)
  context if target() == "html" and not math {
    html.elem("span", attrs: (
      "class": "prov-metric",
      "data-key": key,
      "data-hash": m.hash,
      "data-action-hash": m.action_hash,
      "data-dataset-root": m.dataset_root,
      "title": m.source + " #" + short(m.hash),
    ), v)
  } else {
    v
  }
}

// Figure whose image is read from the CAS object named in the manifest, so
// the picture always matches the hash that is cited. Returns a single figure
// element, so a label can follow it: #verified-fig(...) <fig:trend>
// The image format comes from the media type recorded by `cas-put -m`
// (CAS objects have no file extension); pass `format:` to override it.
#let _image-formats = (
  "image/svg+xml": "svg",
  "image/png": "png",
  "image/jpeg": "jpg",
  "image/gif": "gif",
  "image/webp": "webp",
  "application/pdf": "pdf",
)

#let verified-fig(key, caption, width: 100%, alt: none, format: auto) = {
  let a = manifest.artifacts.at(key, default: none)
  assert(a != none, message: "prov: unknown artifact '" + key + "' (not in build/provenance.json)")
  let fmt = if format != auto { format } else {
    let f = _image-formats.at(a.media_type, default: none)
    assert(f != none, message: "prov: artifact '" + key + "' has media type '" + a.media_type
      + "', which is not an image format Typst can embed (give the step -m image/svg+xml, "
      + "image/png, image/jpeg, image/gif, image/webp or application/pdf, or pass format:)")
    f
  }
  let img = image("/" + a.cas_path, format: fmt, width: width, alt: alt)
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
      } else { img }#_marker("figure", key, key, a)],
    caption: [#caption #_badge(a.hash)],
  )
}

// Document template.
#let paper(title: none, authors: (), abstract: none, body) = {
  set document(title: title, author: authors, date: none)
  set heading(numbering: "1.")
  set math.equation(numbering: "(1)")
  let dag = manifest.dag_root
  let byline = authors.join(", ")

  context if target() == "html" {
    html.elem("style", read("style.css"))
    html.elem("header", attrs: ("class": "prov-header"), {
      html.elem("h1", title)
      html.elem("p", attrs: ("class": "byline"), byline)
      html.elem("p", attrs: ("class": "prov-dag", "data-dag-root": dag, "data-hash-algo": manifest.hash_algo),
        [Provenance DAG root #html.elem("code", short(dag, n: 16)) (#manifest.hash_algo)])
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
      footer: context {
        set text(size: 7.5pt, fill: luma(90))
        [Provenance DAG root #raw(short(dag, n: 16)) · #manifest.hash_algo]
        h(1fr)
        counter(page).display("1 / 1", both: true)
      },
    )
    align(center)[
      #text(size: 17pt, weight: "bold", title)
      #v(0.4em)
      #text(size: 11pt, byline)
    ]
    if abstract != none {
      v(0.8em)
      pad(x: 1.5cm)[
        #set text(size: 9.5pt)
        *Abstract.* #abstract
      ]
      v(0.6em)
    }
    body
  }
}
