# oracle.awk: an independent implementation of every metric the pipeline
# computes (queries/summary_stats.sql and queries/sensor_stats.sql), in plain
# awk with textbook two-pass formulas. prov-pdf kat runs it on each known-answer
# fixture and on the paper's dataset, and requires the pipeline to agree
# with it to the precision the pipeline prints.
#
# Usage: awk -F, -f oracle.awk data.csv   (columns: sensor,day,value)
# It avoids ^ and sqrt(), which awks built without libm (some BusyBox
# builds) lack; the square root is Newton's method.
# Output: key<TAB>value, full precision.
function root(v,   g, i) {
  if (v <= 0) return 0
  g = v > 1 ? v : 1
  for (i = 0; i < 100; i++) g = (g + v / g) / 2
  return g
}
NR == 1 { next }
NF >= 3 {
  n++; s[n] = $1; d[n] = $2 + 0; x[n] = $3 + 0
  sx += x[n]; sd_ += d[n]
  if (!($1 in ns)) { ns[$1] = 0; nsens++ }
  ns[$1]++; ssx[$1] += x[n]; ssd[$1] += d[n]
  if (!(($2 + 0) in days)) { days[$2 + 0] = 1; ndays++ }
  rep[$1 SUBSEP ($2 + 0)]++
  if (!($1 in lo) || x[n] < lo[$1]) lo[$1] = x[n]
  if (!($1 in hi) || x[n] > hi[$1]) hi[$1] = x[n]
}
END {
  mx = sx / n; md = sd_ / n
  for (i = 1; i <= n; i++) {
    sxx += (x[i] - mx) * (x[i] - mx); sdd += (d[i] - md) * (d[i] - md); sdx += (d[i] - md) * (x[i] - mx)
    k = s[i]; m = ssx[k] / ns[k]; mdd = ssd[k] / ns[k]
    tdx[k] += (d[i] - mdd) * (x[i] - m); tdd[k] += (d[i] - mdd) * (d[i] - mdd)
  }
  printf "n_readings\t%d\nn_sensors\t%d\nn_days\t%d\n", n, nsens, ndays
  r = ""
  for (k in rep) { if (r == "") r = rep[k]; else if (rep[k] != r) r = "varies" }
  printf "n_replicates\t%s\n", r
  printf "mean\t%.10g\nsd\t%.10g\n", mx, root(sxx / (n - 1))
  printf "slope\t%.10g\nintercept\t%.10g\n", sdx / sdd, mx - sdx / sdd * md
  printf "r_squared\t%.10g\n", sdx * sdx / (sdd * sxx)
  for (k in ns) printf "slope_%s\t%.10g\nrange_%s\t%.10g\n", k, tdx[k] / tdd[k], k, hi[k] - lo[k]
}
