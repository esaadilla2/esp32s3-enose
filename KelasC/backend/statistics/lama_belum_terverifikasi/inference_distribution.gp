set encoding utf8
set datafile separator whitespace

set title "Distribusi Hasil Inferensi"
set xlabel "Klasifikasi"
set ylabel "Jumlah Inferensi"
set style data histograms
set style fill solid 0.7 border -1
set boxwidth 0.8
set xtics rotate by -45 right
set grid ytics
set key off

set terminal pdfcairo size 12,7 font "Arial,10"
set output "statistics/inference_distribution.pdf"
plot "statistics/inference_distribution.dat" using 2:xtic(1) with boxes title "Jumlah"

set terminal pngcairo size 1600,900 enhanced font "Arial,12"
set output "statistics/inference_distribution.png"
replot

set output
