// The paper about merklepdf. Values, figures and references come from the build, not
// from typing: AGENTS.md lists the helpers, and `mpdf verify` checks the text.
#import "mpdf.typ": paper, verified-bibliography

#show: paper.with(
  title: [merklepdf (working title)],
  authors: (),
  abstract: [],
)

= Introduction

= Methods

= Results

= Discussion

// `full: true` prints the whole list while nothing is cited yet. Remove it once the
// text cites its references, so that `mpdf verify` warns about those left unused.
#verified-bibliography(full: true)
