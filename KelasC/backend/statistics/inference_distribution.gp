set datafile separator whitespace
set terminal pdfcairo font 'Arial,9' size 18cm,10cm
set output 'inference_distribution.pdf'
set title 'Distribusi Klasifikasi Inference - ESP32-001 (n=1553, synthetic=false)'
set xlabel 'Label klasifikasi'
set ylabel 'Jumlah inference'
set style fill solid 0.8 border -1
set boxwidth 0.7
set xtics rotate by -45
set xrange [-0.7:11.7]
set grid ytics
set key off
set yrange [0:*]
plot 'inference_distribution.dat' using 1:3:xtic(2) with boxes linecolor rgb '#2c7fb8', '' using 1:3:3 with labels offset 0,0.7 font 'Arial,7'
set terminal pngcairo font 'Arial,9' size 1100,620
set output 'inference_distribution.png'
replot