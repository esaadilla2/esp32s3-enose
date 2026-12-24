# Masukan: hasil/dat/inferensi.dat | kolom: 1 label_idx 2 label 3 jumlah 4 persen
load 'gnuplot/umum.gp'
set terminal pdfcairo font 'Arial,10' size 16cm,9cm
set termoption noenhanced
set output 'hasil/gbr/inferensi.pdf'
stats 'hasil/dat/inferensi.dat' using 1 nooutput
set xlabel 'Label klasifikasi'
set ylabel 'Jumlah inferensi (kejadian)'
set style fill solid 0.8 border rgb '#444444'
set boxwidth 0.7
set xtics rotate by -45
set xrange [-0.7:STATS_max+0.7]
set offsets 0, 0, graph 0.06, 0
set yrange [0:*]
set key off
plot 'hasil/dat/inferensi.dat' using 1:3:xtic(2) with boxes lc rgb '#2c7fb8', '' using 1:3:3 with labels offset 0,0.7 font 'Arial,7'