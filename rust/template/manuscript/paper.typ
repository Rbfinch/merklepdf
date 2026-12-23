// Every number and figure here comes from build/provenance.json, so the text
// cannot drift from the data. `mpdf verify` checks it.
#import "mpdf.typ": claim, computed-by, direction, metric, paper, source, statement, verified-fig

#show: paper.with(
  title: [Response to dose: an example to replace],
  authors: ("Your Name",),
  abstract: [
    We took #metric("n_readings") readings at #metric("n_doses", words: true)
    doses. The mean response #direction("rise") by #metric("rise", unit: "mm").
  ],
)

= Methods

The readings are in #source("data/doses.csv"). #statement[They are invented.] The means are
computed by #computed-by("rise", "analysis/summary.awk"), and the figure is drawn
by #computed-by("response", "analysis/response.gp").

= Results

@fig:response shows every reading. #claim("mean_highest > mean_lowest")[The mean
response was higher at the highest dose (#metric("mean_highest", unit: "mm")) than
at the lowest (#metric("mean_lowest", unit: "mm"))].

#verified-fig(
  "response",
  [Response at each dose. Each point is one reading.],
  alt: "Scatter plot of response against dose. The points rise steadily.",
) <fig:response>
