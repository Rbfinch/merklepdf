// paper.typ: a sample reproducible manuscript.
//
// Every number and figure below is read from build/provenance.json, which
// bin/emit-manifest generates from provenance.db. Nothing is typed in by
// hand, so the text cannot drift from the data. `make verify` checks this.

#import "prov.typ": metric, verified-fig, allow-datasets, paper, manifest, short

#show: paper.with(
  title: [Linear drift in a three-sensor array: a reproducible worked example],
  authors: ("Provenance PDF example",),
  abstract: [
    We characterise slow drift in a small array of #metric("n_sensors")
    co-located sensors sampled for #metric("n_days") days
    (#metric("n_readings") readings in total). Pooled readings average
    #metric("mean") a.u. (SD #metric("sd")) and rise by
    #metric("slope") a.u. per day ($R^2 = #metric("r_squared", math: true)$).
    Every value and figure in this document is bound to a content hash in a
    provenance DAG and checked by a compile-time consistency gate.
  ],
)

= Introduction

Unattended sensors drift. Before correcting for drift, an analyst needs a
transparent and repeatable estimate of how large it is. This note is a
template for that kind of report. It is deliberately small, but every
quantity it cites is produced by a pipeline step whose inputs, command and
output are recorded by content hash.

= Data

The dataset is a synthetic CSV with #metric("n_readings") rows, giving three
replicate readings per sensor per day for #metric("n_sensors") sensors over
#metric("n_days") days. It enters the pipeline once, as the single *dataset
root* of the DAG, with hash #raw(short(manifest.artifacts.dataset.hash, n: 16)).

= Methods

Daily means per sensor are computed in SQL (`queries/fig1_summary.sql`) and
plotted with a stateless gnuplot script (`plots/fig1.gp`). The pooled drift
is the ordinary least-squares slope of reading $y$ on day $t$:

$ hat(beta) = (sum_i (t_i - macron(t)) (y_i - macron(y))) / (sum_i (t_i - macron(t))^2),
  quad hat(alpha) = macron(y) - hat(beta) macron(t). $ <eq:ols>

Both estimates in @eq:ols, and the coefficient of determination, are
computed by `queries/summary_stats.sql`. The query is a pure function of
the dataset blob, and every float is printed with a fixed precision.

= Results

Across all sensors the readings average #metric("mean") a.u. with a standard
deviation of #metric("sd") a.u. The fitted pooled model is

$ hat(y) = #metric("intercept", math: true) + #metric("slope", math: true) dot t, $

which explains $R^2 = #metric("r_squared", math: true)$ of the variance. @fig:trend shows
that the three sensors drift in the same direction at different rates.

#verified-fig(
  "fig1",
  [Daily mean reading per sensor. The colours (Okabe-Ito palette) are paired
   with distinct markers and dash patterns, so the figure can be read without
   colour vision.],
  alt: "Line chart of daily mean readings for sensors alpha, beta and gamma over 14 days, all rising.",
) <fig:trend>

@fig:spread shows the distribution of individual readings per sensor; gamma,
which drifts fastest, spans the widest range.

#verified-fig(
  "fig2",
  [Distribution of all readings per sensor (box: interquartile range; line:
   median; whiskers: 1.5 IQR).],
  width: 80%,
  alt: "Box plots of all readings for sensors alpha, beta and gamma.",
) <fig:spread>

= Reproducibility statement

This document was compiled from the provenance manifest with DAG root
#raw(short(manifest.dag_root, n: 16)) (#manifest.hash_algo). The figure is
loaded from the content-addressed object with hash
#raw(short(manifest.artifacts.fig1.hash, n: 16)), produced by action
#raw(short(manifest.artifacts.fig1.action_hash, n: 16)). Running
`make all verify` rebuilds every artifact and fails if any citation is stale,
came from a failed step, or traces back to a different dataset root.
