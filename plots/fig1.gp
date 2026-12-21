# fig1.gp: a pure, stateless function from a TSV on stdin to an SVG on stdout.
#
# Input: a TSV with a header row; column 1 is the day, and each further column
#        is one series whose header becomes its legend title.
# Output: a fixed-size SVG with pinned fonts that is byte-identical on every
#        run with the same gnuplot version (no timestamps, paths or JS).
#
# Colours come from the Okabe-Ito palette (blue / orange / bluish green), which
# stays distinct under the common forms of colour blindness. Every series also
# has its own point shape and dash pattern, so no information is carried by
# colour alone.

set terminal svg size 720,450 fixed font "DejaVu Sans,11" background rgb "white"

# Read all of stdin into a datablock so it can be plotted several times.
data = system("cat")
set print $D
print data
unset print

set datafile separator tab
set key top left autotitle columnheader box opaque width 1.5 spacing 1.15
set border 3 lw 1
set tics nomirror out
set grid ytics lc rgb "#d9d9d9" lw 1 dt 1
set xlabel "Day"
set ylabel "Daily mean reading (a.u.)"
set autoscale xfix
set offsets 0.5, 0.5, 0.5, 0.5

array C[3] = ["#0072B2", "#E69F00", "#009E73"]
array P[3] = [7, 5, 9]
array T[3] = [1, 2, 4]

stats $D using 1 nooutput
ncol = STATS_columns

plot for [i=2:ncol] $D using 1:i with linespoints \
     lc rgb C[(i-2)%3+1] pt P[(i-2)%3+1] dt T[(i-2)%3+1] lw 2 ps 0.9
