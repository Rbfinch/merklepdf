# slope_interval.awk: the 95% confidence interval of the pooled least-squares slope.
#
#   slope +- t * s / sqrt(Sdd),   s^2 = (Sxx - Sdx^2 / Sdd) / (n - 2)
#
# where t is the 97.5% point of Student's t distribution with n - 2 degrees of
# freedom. As usual, this takes the deviations from the line as independent.
#
# Usage: awk -F, -f slope_interval.awk data.csv   (columns: sensor,day,value)
# Output: key, value, unit, description, limits, with tabs between them.
# It avoids ^, sqrt() and the other functions of libm, which some awks lack.

# Newton's method. From above, each step is smaller until it is exact.
function root(v,   g, before) {
  if (v <= 0) return 0
  g = v > 1 ? v : 1
  do { before = g; g = (g + v / g) / 2 } while (g < before)
  return before
}

# (1 + x^2 / v) to the power -(v + 1) / 2, by squaring
function curve(x, v,   base, square, p, k) {
  base = 1 / (1 + x * x / v)
  square = base
  p = 1
  for (k = int((v + 1) / 2); k > 0; k = int(k / 2)) {
    if (k % 2) p *= square
    square *= square
  }
  return (v + 1) % 2 ? p * root(base) : p
}

# The factor that makes the area under the curve 1:
# gamma((v + 1) / 2) / (sqrt(v * pi) * gamma(v / 2)), two degrees at a time.
function factor(v,   k, c) {
  c = v % 2 ? 1 / root(PI) : root(PI) / 2
  for (k = v % 2 ? 1 : 2; k < v; k += 2) c *= (k + 1) / k
  return c / root(v * PI)
}

# The area from 0 to t, by Simpson's rule.
function area(t, v,   m, h, sum, i) {
  m = 400
  h = t / m
  sum = curve(0, v) + curve(t, v)
  for (i = 1; i < m; i++) sum += (i % 2 ? 4 : 2) * curve(i * h, v)
  return factor(v) * sum * h / 3
}

# The t with this area between 0 and t, by halving.
function quantile(wanted, v,   low, high, middle, i) {
  low = 0
  high = 13
  for (i = 0; i < 40; i++) {
    middle = (low + high) / 2
    if (area(middle, v) < wanted) low = middle
    else high = middle
  }
  return middle
}

BEGIN { PI = 3.14159265358979323846; OFS = "\t" }
NR == 1 { next }
{ n++; d[n] = $2; x[n] = $3; sum_d += $2; sum_x += $3 }
END {
  if (n < 3) { print "slope_interval: needs three readings or more" > "/dev/stderr"; exit 1 }
  mean_d = sum_d / n
  mean_x = sum_x / n
  for (i = 1; i <= n; i++) {
    sdd += (d[i] - mean_d) * (d[i] - mean_d)
    sdx += (d[i] - mean_d) * (x[i] - mean_x)
    sxx += (x[i] - mean_x) * (x[i] - mean_x)
  }
  slope = sdx / sdd
  half = quantile(0.475, n - 2) * root((sxx - sdx * sdx / sdd) / (n - 2) / sdd)
  about = "of the 95% confidence interval of the pooled slope"
  print "slope.high", sprintf("%.3f", slope + half), "a.u./day", "Upper end " about, "-"
  print "slope.level", 95, "%", "Level of the confidence interval of the pooled slope", "[0,100]"
  print "slope.low", sprintf("%.3f", slope - half), "a.u./day", "Lower end " about, "-"
  print "slope.n", n, "-", "Number of readings behind the pooled slope", "int >=3"
}
