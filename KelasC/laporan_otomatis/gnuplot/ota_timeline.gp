# Masukan: hasil/dat/ota_timeline.dat | kolom: 1 baris 2 t_mulai_s 3 t_selesai_s 4 kode_keadaan 5 label
load 'gnuplot/umum.gp'
set terminal pdfcairo font 'Arial,9' size 16cm,7.5cm
set termoption noenhanced
set output 'hasil/gbr/ota_timeline.pdf'
D = 'hasil/dat/ota_timeline.dat'
STATES = "OFFERED DOWNLOADING VERIFYING READY_TO_BOOT REBOOTING SELF_TEST CONFIRMED FAILED ROLLED_BACK"
COLORS = "#c6dbef #6baed6 #2171b5 #9e9ac8 #fdae6b #6a51a3 #31a354 #de2d26 #e6550d"
stats D using 1 nooutput
set lmargin 28
set xlabel 'Waktu sejak keadaan pertama (detik)'
set yrange [STATS_max+0.5:0.5]
set xrange [0:*]
unset grid
set grid xtics lc rgb '#D6DBE1' lw 1 lt 1
set key outside bottom center maxcols 5 samplen 1.5 spacing 1.1
set style fill solid 0.9 border rgb '#333333'
plot for [k=1:9] D using (($4==k)?(($2+$3)/2):1/0):1:(($3-$2)/2):(0.32):ytic(5) with boxxyerror fc rgb word(COLORS,k) title word(STATES,k)