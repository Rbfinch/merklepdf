# fig2.gp: distribution of all readings per sensor (box plot).
#
# Input:  the raw dataset CSV on stdin (header: sensor,day,value).
# Output: an SVG written to the path in the variable `out`, which cas-put
#         fills in through its {out} placeholder:
#           gnuplot -e "out='{out}'" plots/fig2.gp
# Deterministic: fixed size, pinned font, no timestamps, paths or JS.

set terminal svg size 720,360 fixed font "DejaVu Sans,11" background rgb "white"
set output out

data = system("cat")
set print $D
print data
unset print

set datafile separator comma
set datafile columnheaders
set style data boxplot
set style boxplot outliers pointtype 7 sorted
set style fill solid 0.35 border lt -1
set boxwidth 0.5
set border 3 lw 1
set tics nomirror out
set grid ytics lc rgb "#d9d9d9" lw 1 dt 1
set ylabel "Reading (a.u.)"
set xlabel "Sensor"
unset key

# One box per sensor, in order of first appearance; Okabe-Ito blue.
plot $D using (1):3:(0.5):1 lc rgb "#0072B2" lw 1.5
