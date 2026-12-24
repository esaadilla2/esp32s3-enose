# Masukan: hasil/dat/latensi_cdf.dat | kolom: 1 latensi_ms 2 proporsi_kumulatif
load 'gnuplot/umum.gp'
set terminal pdfcairo font 'Arial,10' size 12cm,8cm
set termoption noenhanced
set output 'hasil/gbr/latensi_cdf.pdf'
set xlabel 'Latensi ujung ke ujung (ms)'
set ylabel 'Proporsi kumulatif'
set yrange [0:1]
set xrange [0:*]
set key off
plot 'hasil/dat/latensi_cdf.dat' using 1:2 with steps lc rgb '#265C91' lw 2