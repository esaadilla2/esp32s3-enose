set encoding utf8
set terminal pdfcairo size 26cm,13cm font "Helvetica,12"
set termoption noenhanced
set output "ota_timeline.pdf"
set title "Diagram waktu kampanye OTA per skenario uji"
set xlabel "Waktu sejak pesan status pertama (detik)"
set ylabel "Uji"
set yrange [8:0]
set ytics ("T-OTA-01" 1, "T-OTA-02" 2, "T-OTA-03" 3, "T-OTA-04" 4, "T-OTA-05" 5, "T-OTA-06" 6, "T-OTA-07" 7)
set grid xtics
set key off
set style fill solid 1.0 border rgb "#404040"
set rmargin 32
set object 1 rectangle from screen 0.80,0.860 to screen 0.825,0.900 fc rgb 10526880 fs solid 1.0 border rgb "#404040"
set label "OFFERED" at screen 0.835,0.880 left tc rgb "black"
set object 2 rectangle from screen 0.80,0.795 to screen 0.825,0.835 fc rgb 3174592 fs solid 1.0 border rgb "#404040"
set label "DOWNLOADING" at screen 0.835,0.815 left tc rgb "black"
set object 3 rectangle from screen 0.80,0.730 to screen 0.825,0.770 fc rgb 3186848 fs solid 1.0 border rgb "#404040"
set label "VERIFYING" at screen 0.835,0.750 left tc rgb "black"
set object 4 rectangle from screen 0.80,0.665 to screen 0.825,0.705 fc rgb 8437888 fs solid 1.0 border rgb "#404040"
set label "READY_TO_BOOT" at screen 0.835,0.685 left tc rgb "black"
set object 5 rectangle from screen 0.80,0.600 to screen 0.825,0.640 fc rgb 14725168 fs solid 1.0 border rgb "#404040"
set label "REBOOTING" at screen 0.835,0.620 left tc rgb "black"
set object 6 rectangle from screen 0.80,0.535 to screen 0.825,0.575 fc rgb 9461952 fs solid 1.0 border rgb "#404040"
set label "SELF_TEST" at screen 0.835,0.555 left tc rgb "black"
set object 7 rectangle from screen 0.80,0.470 to screen 0.825,0.510 fc rgb 2138176 fs solid 1.0 border rgb "#404040"
set label "CONFIRMED" at screen 0.835,0.490 left tc rgb "black"
set object 8 rectangle from screen 0.80,0.405 to screen 0.825,0.445 fc rgb 13643824 fs solid 1.0 border rgb "#404040"
set label "FAILED" at screen 0.835,0.425 left tc rgb "black"
set object 9 rectangle from screen 0.80,0.340 to screen 0.825,0.380 fc rgb 14708768 fs solid 1.0 border rgb "#404040"
set label "ROLLED_BACK" at screen 0.835,0.360 left tc rgb "black"
set object 10 rectangle from screen 0.80,0.275 to screen 0.825,0.315 fc rgb 14737632 fs solid 1.0 border rgb "#404040"
set label "IDLE" at screen 0.835,0.295 left tc rgb "black"
plot "ota_timeline.dat" using (($2+$3)/2):1:2:3:(column(1)-0.35):(column(1)+0.35):4 with boxxyerror fc rgb variable notitle
