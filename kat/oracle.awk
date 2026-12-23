# oracle.awk: an independent implementation of every metric the pipeline
# computes (queries/*.sql and analysis/slope_interval.awk), in plain
# awk with textbook two-pass formulas. mpdf kat runs it on each known-answer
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
# The angle whose tangent is v: half the angle until the series is quick.
function atan(v,   k, i, sum, term) {
  for (k = 1; v > 0.01; k *= 2) v = v / (1 + root(1 + v * v))
  term = v
  for (i = 1; i < 20; i += 2) { sum += term / i; term *= -v * v }
  return k * sum
}
# The probability that Student's t lies between -t and t, from its exact finite
# series in the angle a with tan(a) = t / sqrt(v). (slope_interval.awk adds up the
# area under the curve.)
function within(t, v,   c, s, term, sum, i) {
  c = root(v / (v + t * t)); s = t / root(v + t * t)
  if (v % 2 == 0) {
    term = sum = 1
    for (i = 2; i < v; i += 2) { term *= c * c * (i - 1) / i; sum += term }
    return s * sum
  }
  term = c; sum = v > 1 ? c : 0
  for (i = 3; i < v; i += 2) { term *= c * c * (i - 1) / i; sum += term }
  return (atan(t / root(v)) + s * sum) * 2 / (4 * atan(1))
}
function t95(v,   low, high, i) {
  low = 0; high = 20
  for (i = 0; i < 60; i++) if (within((low + high) / 2, v) < 0.95) low = (low + high) / 2; else high = (low + high) / 2
  return low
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
  # The residuals themselves, not sxx - sdx^2 / sdd.
  for (i = 1; i <= n; i++) { e = x[i] - mx - sdx / sdd * (d[i] - md); see += e * e }
  half = t95(n - 2) * root(see / (n - 2) / sdd)
  printf "slope.low\t%.10g\nslope.high\t%.10g\nslope.level\t95\nslope.n\t%d\n", sdx / sdd - half, sdx / sdd + half, n
  printf "r_squared\t%.10g\n", sdx * sdx / (sdd * sxx)
  for (k in ns) printf "slope_%s\t%.10g\nrange_%s\t%.10g\n", k, tdx[k] / tdd[k], k, hi[k] - lo[k]
}
