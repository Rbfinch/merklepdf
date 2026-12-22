# Every reading against its dose. Reads the dataset on stdin.
set terminal svg size 480,320 font "DejaVu Sans,12"
set output out
set datafile separator ","
set key off
set xlabel "Dose (mg)"
set ylabel "Response (mm)"
set xrange [-0.5:3.5]
set yrange [0:6]
set xtics 1
plot "/dev/stdin" using 1:2 every ::1 with points pt 7 ps 0.6 lc rgb "#1f5fa8"
