"""Bangkitkan data + skrip gnuplot diagram waktu kampanye OTA dari hasil/ota_status_T-OTA-0N.log.
Pakai:  python tools\buat_timeline.py        (jalankan dari folder proyek)
Keluaran: laporan/ota_timeline.dat, laporan/ota_timeline.gp, lalu (kalau gnuplot ada) laporan/ota_timeline.pdf
"""
import json, glob, os, re, shutil, subprocess, sys
from datetime import datetime

WARNA = {"OFFERED": 0xA0A0A0, "DOWNLOADING": 0x3070C0, "VERIFYING": 0x30A0A0,
         "READY_TO_BOOT": 0x80C080, "REBOOTING": 0xE0B030, "SELF_TEST": 0x9060C0,
         "CONFIRMED": 0x20A040, "FAILED": 0xD03030, "ROLLED_BACK": 0xE07020, "IDLE": 0xE0E0E0}
MIN_LEBAR = 1.5   # detik (dinaikkan otomatis jadi 2.5% dari lebar total supaya state singkat tetap kelihatan)

def waktu(s):
    return datetime.fromisoformat(s).timestamp()

def baca(path):
    out = []
    for g in open(path, encoding="utf-8"):
        g = g.strip()
        if not g:
            continue
        d = json.loads(g)
        out.append((waktu(d["diterima_utc"]), d["isi"]["state"]))
    out.sort()
    return out

def main():
    os.makedirs("laporan", exist_ok=True)
    berkas = sorted(glob.glob(os.path.join("hasil", "ota_status_T-OTA-0*.log")))
    if not berkas:
        sys.exit("Tidak ada hasil/ota_status_T-OTA-0*.log. Jalankan dari folder proyek (D:\\iot\\KelasA).")
    baris, label = [], []
    for path in berkas:
        n = int(re.search(r"T-OTA-0(\d)", path).group(1))
        ev = baca(path)
        if not ev:
            print(f"PERINGATAN: {path} kosong, dilewati")
            continue
        t0 = ev[0][0]
        label.append((n, f"T-OTA-0{n}"))
        for i, (t, st) in enumerate(ev):
            akhir = ev[i + 1][0] if i + 1 < len(ev) else t + 5
            a, b = t - t0, max(akhir - t0, t - t0 + MIN_LEBAR)
            baris.append((n, st, a, b))
    lebar = max(b for _, _, _, b in baris)
    minw = max(MIN_LEBAR, 0.025 * lebar)
    baris = [(n, st, a, max(b, a + minw)) for n, st, a, b in baris]
    with open("laporan/ota_timeline.dat", "w", encoding="utf-8") as f:
        f.write("# uji  mulai_s  selesai_s  warna  state\n")
        for n, st, a, b in baris:
            f.write(f"{n} {a:.2f} {b:.2f} {WARNA.get(st, 0x000000)} {st}\n")
    # legenda
    pakai = [s for s in WARNA if any(b[1] == s for b in baris)]
    gp = ['set encoding utf8', 'set terminal pdfcairo size 26cm,13cm font "Helvetica,12"',
          'set termoption noenhanced',
          'set output "ota_timeline.pdf"',
          'set title "Diagram waktu kampanye OTA per skenario uji"',
          'set xlabel "Waktu sejak pesan status pertama (detik)"',
          'set ylabel "Uji"',
          'set yrange [8:0]',
          'set ytics (' + ", ".join(f'"{l}" {n}' for n, l in label) + ')',
          'set grid xtics', 'set key off', 'set style fill solid 1.0 border rgb "#404040"',
          'set rmargin 32']
    for i, st in enumerate(pakai):
        yy = 0.88 - i * 0.065
        gp.append(f'set object {i+1} rectangle from screen 0.80,{yy-0.02:.3f} to screen 0.825,{yy+0.02:.3f} fc rgb {WARNA[st]} fs solid 1.0 border rgb "#404040"')
        gp.append(f'set label "{st}" at screen 0.835,{yy:.3f} left tc rgb "black"')
    gp.append('plot "ota_timeline.dat" using (($2+$3)/2):1:2:3:(column(1)-0.35):(column(1)+0.35):4 '
              'with boxxyerror fc rgb variable notitle')
    open("laporan/ota_timeline.gp", "w", encoding="utf-8").write("\n".join(gp) + "\n")
    print("Ditulis: laporan/ota_timeline.dat dan laporan/ota_timeline.gp")
    if shutil.which("gnuplot"):
        r = subprocess.run(["gnuplot", "ota_timeline.gp"], cwd="laporan", capture_output=True, text=True)
        print(r.stderr or "PDF jadi: laporan/ota_timeline.pdf")
    else:
        print("gnuplot belum terpasang di laptop: berkas .dat dan .gp tetap sudah jadi, PDF dibuat saat kompilasi laporan.")

main()