set terminal pdfcairo size 28cm,14cm font "Arial,13"
set termoption noenhanced
set output "ota_timeline_baru.pdf"
set title "Diagram waktu kampanye OTA per skenario uji"
set xlabel "Waktu sejak pesan status pertama (detik)"
set ylabel "Uji"
set yrange [7.8:0.2]
set ytics ("T-OTA-01" 1, "T-OTA-02" 2, "T-OTA-03" 3, "T-OTA-04" 4, "T-OTA-05" 5, "T-OTA-06" 6, "T-OTA-07" 7)
set grid xtics
set key off
set rmargin 34
set style fill solid 1.0 border rgb "#404040"
set object 1 rectangle from screen 0.80,0.860 to screen 0.825,0.900 fc rgb "#A0A0A0"
set label 1 "OFFERED" at screen 0.835,0.880 left
set object 2 rectangle from screen 0.80,0.795 to screen 0.825,0.835 fc rgb "#3070C0"
set label 2 "DOWNLOADING" at screen 0.835,0.815 left
set object 3 rectangle from screen 0.80,0.730 to screen 0.825,0.770 fc rgb "#30A0A0"
set label 3 "VERIFYING" at screen 0.835,0.750 left
set object 4 rectangle from screen 0.80,0.665 to screen 0.825,0.705 fc rgb "#80C080"
set label 4 "READY_TO_BOOT" at screen 0.835,0.685 left
set object 5 rectangle from screen 0.80,0.600 to screen 0.825,0.640 fc rgb "#E0B030"
set label 5 "REBOOTING" at screen 0.835,0.620 left
set object 6 rectangle from screen 0.80,0.535 to screen 0.825,0.575 fc rgb "#9060C0"
set label 6 "SELF_TEST" at screen 0.835,0.555 left
set object 7 rectangle from screen 0.80,0.470 to screen 0.825,0.510 fc rgb "#20A040"
set label 7 "CONFIRMED" at screen 0.835,0.490 left
set object 8 rectangle from screen 0.80,0.405 to screen 0.825,0.445 fc rgb "#D03030"
set label 8 "FAILED" at screen 0.835,0.425 left
set object 9 rectangle from screen 0.80,0.340 to screen 0.825,0.380 fc rgb "#E07020"
set label 9 "ROLLED_BACK" at screen 0.835,0.360 left
set object 10 rectangle from screen 0.80,0.275 to screen 0.825,0.315 fc rgb "#E0E0E0"
set label 10 "IDLE" at screen 0.835,0.295 left
plot "ota_timeline.dat" using (($2+(($3<$2+6)?$2+6:$3))/2):1:2:(($3<$2+6)?$2+6:$3):($1-0.35):($1+0.35):4 with boxxyerror fc rgb variable notitle
