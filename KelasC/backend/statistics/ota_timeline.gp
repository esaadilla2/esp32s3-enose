set datafile separator whitespace
set terminal pdfcairo font 'Arial,9' size 18cm,9cm
set output 'ota_timeline.pdf'
set termoption noenhanced
set lmargin 26
set title 'Timeline OTA - kampanye ota-t01-231720 (ESP32-001, firmware 0.0.2, durasi 109 s, success)'
set xlabel 'Waktu sejak state pertama (detik)'
set ylabel 'State OTA' offset -5,0
set yrange [7.5:0.5]
set offsets 0, 15, 0, 0
set grid xtics
set key off
plot 'ota_timeline.dat' using 3:1:ytic(2) with steps linewidth 2 linecolor rgb '#2c7fb8', '' using 3:1 with points pointtype 7 pointsize 0.7 linecolor rgb '#2c7fb8', '' using 3:1:(sprintf('%g s', $3)) with labels left offset 1.5,0.8 font 'Arial,7'
set terminal pngcairo font 'Arial,9' size 1100,560
set output 'ota_timeline.png'
set termoption noenhanced
replot