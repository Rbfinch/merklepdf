// paper.typ: a sample reproducible manuscript.
//
// Every number and figure below is read from build/provenance.json, which
// mpdf generates from provenance.db. Nothing is typed in by
// hand, so the text cannot drift from the data. `make verify` checks this.

#import "mpdf.typ": metric, estimate, direction, cited, cited-values, verified-bibliography, verified-fig, allow-datasets, claim, literal, computed-by, source, statement, paper, manifest, short

#show: paper.with(
  title: [Linear drift in a #metric("n_sensors", words: true)-sensor array: a reproducible worked example],
  authors: ("merklepdf example",),
  abstract: [
    We characterise slow drift in a small array of #metric("n_sensors")
    co-located sensors sampled for #metric("n_days") days
    (#metric("n_readings") readings in total). Pooled readings average
    #metric("mean", unit: "a.u.") (SD #metric("sd", unit: "a.u.")). Over time the
    pooled reading #direction("slope") by #estimate("slope", unit: "a.u./day"),
    with $R^2 = #metric("r_squared", math: true)$.
    #statement[Every value and figure in this document is bound to a content hash
    in a provenance DAG and checked by a compile-time consistency gate.]
  ],
)

= Introduction

Unattended sensors drift. Before correcting for drift, an analyst needs a
transparent and repeatable estimate of how large it is. This note is a
template for that kind of report. It is deliberately small, but every
quantity it cites is produced by a pipeline step whose inputs, command and
output are recorded by content hash. It follows common rules for
reproducible computational work #cited(<sandve2013>,
  passage: "For Every Result, Keep Track of How It Was Produced", where: "Rule 1"), aims at data that are findable,
accessible, interoperable and reusable @wilkinson2016, and packages its
results as an RO-Crate @soilandreyes2022.

= Data

The dataset is a synthetic CSV with #metric("n_readings") rows, giving #metric("n_replicates", words: true)
replicate readings per sensor per day for #metric("n_sensors") sensors over
#metric("n_days") days. It enters the pipeline once, as the single *dataset
root* of the DAG, with hash #raw(short(manifest.artifacts.dataset.hash, n: 16)).

= Methods

The raw readings come from #source("data/sample_readings.csv"). Daily means
per sensor are computed in SQL (#computed-by("fig1_data", "queries/fig1_summary.sql"))
and plotted with a stateless gnuplot script (#computed-by("fig1", "plots/fig1.gp")). #statement[The pooled drift
is the ordinary least-squares slope of reading $y$ on day $t$:]

$ hat(beta) = (sum_i (t_i - macron(t)) (y_i - macron(y))) / (sum_i (t_i - macron(t))^2),
  quad hat(alpha) = macron(y) - hat(beta) macron(t). $ <eq:ols>

Both estimates in @eq:ols, and the coefficient of determination, are
computed by #computed-by(("intercept", "slope", "r_squared"), "queries/summary_stats.sql"). #statement[The query is a pure function of
the dataset blob, and every float is printed with a fixed precision.]
The confidence interval of the slope is computed by
#computed-by(("slope.low", "slope.high"), "analysis/slope_interval.awk"). #statement[It
takes the deviations from the line as independent.]
Per-sensor slopes and ranges are computed by
#computed-by(("slope_alpha", "slope_beta", "slope_gamma", "range_gamma"), "queries/sensor_stats.sql"),
and the distribution of readings is drawn by #computed-by("fig2", "plots/fig2.gp").

= Results

Across all sensors the readings average #metric("mean", unit: auto) with a
standard deviation of #metric("sd", unit: auto), and the fitted pooled model is

$ hat(y) = #metric("intercept", math: true) + #metric("slope", math: true) dot t, $

which explains $R^2 = #metric("r_squared", math: true)$ of the variance. @fig:trend shows
that #claim("slope_alpha > 0 and slope_beta > 0 and slope_gamma > 0")[the #metric("n_sensors", words: true)
sensors drift in the same direction], at #metric("slope_alpha"),
#metric("slope_beta") and #metric("slope_gamma", unit: "a.u./day") for alpha,
beta and gamma respectively.

#verified-fig(
  "fig1",
  [Daily mean reading per sensor. The colours (Okabe-Ito palette) are paired
   with distinct markers and dash patterns, so the figure can be read without
   colour vision.],
  alt: [Line chart of daily mean readings for sensors alpha, beta and gamma over #metric("n_days") days, all rising.],
) <fig:trend>

@fig:spread shows the distribution of individual readings per sensor;
#claim("slope_gamma > slope_alpha and slope_gamma > slope_beta")[gamma, which
drifts fastest], #claim("range_gamma > range_alpha and range_gamma > range_beta")[spans
the widest range] (#metric("range_gamma", unit: auto)).

#verified-fig(
  "fig2",
  [Distribution of all readings per sensor (box: interquartile range; line:
   median; whiskers: #literal(reason: "the usual whisker length of a box plot")[1.5] IQR).],
  width: 80%,
  alt: "Box plots of all readings for sensors alpha, beta and gamma.",
) <fig:spread>

= Reproducibility statement

This document was compiled from the provenance manifest with DAG root
#raw(short(manifest.dag_root, n: 16)) (#raw(manifest.hash_algo)). @fig:trend is
loaded from the content-addressed object with hash
#raw(short(manifest.artifacts.fig1.hash, n: 16)), produced by action
#raw(short(manifest.artifacts.fig1.action_hash, n: 16)). Running
`make all verify` rebuilds every artifact and fails if any citation is stale,
came from a failed step, or traces back to a different dataset root. The
references below are generated from DOI registry metadata, not typed by hand.

#verified-bibliography()

= Cited values

@tab:values lists every metric cited above, with the unit and description
recorded by the query that computed it.

#cited-values(label: <tab:values>)
