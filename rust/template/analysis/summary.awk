# Values for the text, one a line: key, value, unit, description, limits.
# The columns are separated by tabs, and - means none.
BEGIN { FS = ","; OFS = "\t" }
NR == 1 { next }
{
  n++
  sum[$1] += $2
  count[$1]++
  if (n == 1 || $1 < low) low = $1
  if (n == 1 || $1 > high) high = $1
}
END {
  for (dose in count) doses++
  first = sum[low] / count[low]
  last = sum[high] / count[high]
  print "n_readings", n, "-", "Number of readings", "int >=1"
  print "n_doses", doses, "-", "Number of different doses", "int >=2"
  print "mean_lowest", sprintf("%.2f", first), "mm", "Mean response at the lowest dose", "-"
  print "mean_highest", sprintf("%.2f", last), "mm", "Mean response at the highest dose", "-"
  print "rise", sprintf("%.2f", last - first), "mm", "Mean response at the highest dose minus that at the lowest", "-"
}
