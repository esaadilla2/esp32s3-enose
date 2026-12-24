
#!/usr/bin/env python3
"""Tahap tabel: tulis fragmen tabel LaTeX dari stat.json. Semua teks lewat daftar karakter aman + penetral."""
import argparse, json
import re
from datetime import datetime
from pathlib import Path

AMAN = re.compile(r"^[A-Za-z0-9._\-/ ]{1,80}$")
PETA = {
    "\\": r"\textbackslash{}",
    "&": r"\&",
    "%": r"\%",
    "$": r"\$",
    "#": r"\#",
    "_": r"\_",
    "{": r"\{",
    "}": r"\}",
    "~": r"\textasciitilde{}",
    "^": r"\textasciicircum{}"
}
HASIL = {
    "success": "berhasil",
    "failure": "gagal",
    "rollback": "rollback",
    "in_progress": "berjalan"
}

def batal(pesan):
    raise SystemExit("DIBATALKAN: " + pesan)

def tex(s):
    s = str(s)
    if not AMAN.fullmatch(s):
        batal(f"teks tidak aman untuk LaTeX: {s!r}")
    return "".join(PETA.get(c, c) for c in s)

def tex_definisi(s):
    s = str(s)

    if len(s) > 1000:
        batal("teks definisi terlalu panjang")

    hasil = []
    for c in s:
        if c.isalnum() or c in " .,;:=()/-_":
            hasil.append(PETA.get(c, c))
        else:
            batal(f"karakter tidak aman dalam definisi: {c!r}")

    return "".join(hasil)

def num(v, d):
    if isinstance(v, bool) or not isinstance(v, (int, float)) or v != v or v in (float("inf"), float("-inf")):
        batal(f"nilai bukan angka sah: {v!r}")
    return f"{v:.{d}f}".replace(".", ",")

def tabel(kolom, baris, spek):
    kepala = " & ".join(kolom) + r" \\"
    isi = "\n".join(" & ".join(b) + r" \\" for b in baris)
    return (
        "\\begin{tabular}{" + spek + "}\n"
        "\\toprule\n" + kepala + "\n\\midrule\n" + isi
        + "\n\\bottomrule\n\\end{tabular}\n"
    )

def catatan(teks):
    return "\\emph{" + teks + "}\n"

def alasan(st):
    daftar = st["kesehatan_penerimaan"]["alasan_penolakan"]
    if not daftar:
        return catatan("Tidak ada penolakan pada periode ini.")

    baris = [
        [
            tex(d["kode"]),
            tex(d["rincian"]) if d["rincian"] else "--",
            num(d["jumlah"], 0)
        ]
        for d in daftar
    ]
    return tabel(["Kode alasan", "Rincian", "Jumlah"], baris, "llr")

def inferensi(st):
    rows = sorted(st["inferensi"]["rows"], key=lambda r: r["label_idx"])

    if not rows:
        return catatan("Tidak ada hasil inferensi non-sintetis pada periode ini.")

    total = sum(r["count"] for r in rows)
    baris = [
        [
            tex(r["label"]),
            num(r["count"], 0),
            num(r["count"] / total * 100, 2)
        ]
        for r in rows
    ]

    baris.append([
        r"\textbf{Total}",
        r"\textbf{" + num(total, 0) + "}",
        r"\textbf{100,00}"
    ])

    return tabel(["Label", "Jumlah", "Persen (\\%)"], baris, "lrr")

def ota_ringkas(st):
    baris = []

    for c in st["ota"]["campaigns"]:
        for d in c["devices"]:
            baris.append([
                tex(c["campaign_id"]),
                tex(d["device_id"]),
                tex(c["fw_version_sasaran"]),
                HASIL.get(d["outcome"], "lainnya"),
                num(d["duration_s"], 1)
            ])

    if not baris:
        return catatan("Tidak ada kampanye OTA nyata pada periode ini.")

    return tabel(
        ["Kampanye", "Perangkat", "Firmware sasaran", "Hasil", "Durasi (s)"],
        baris,
        "llllr"
    )

def ota_transisi(st):
    baris = []

    for c in st["ota"]["campaigns"]:
        for d in c["devices"]:
            tr = d["transitions"]

            if not tr:
                continue

            t = [datetime.fromisoformat(x["timestamp"]) for x in tr]
            label = tex(c["campaign_id"] + "/" + d["device_id"])

            for i, x in enumerate(tr):
                sejak = (t[i] - t[0]).total_seconds()
                lama = (
                    num((t[i + 1] - t[i]).total_seconds(), 1)
                    if i + 1 < len(tr) else "--"
                )

                baris.append([
                    label,
                    tex(x["state"]),
                    num(sejak, 1),
                    lama
                ])

    if not baris:
        return catatan("Tidak ada transisi OTA pada periode ini.")

    return tabel(
        ["Kampanye/perangkat", "Keadaan", "Sejak awal (s)", "Lama di keadaan (s)"],
        baris,
        "llrr"
    )

def ketersediaan(st):
    data = st["ketersediaan"]

    if not data["tersedia"]:
        return catatan(
            "Tidak ada event status daring/luring (state/online) nyata "
            "pada periode ini, sehingga tabel ketersediaan tidak dibuat."
        )

    perangkat = data.get("perangkat", [])

    if not perangkat:
        return catatan(
            "Data ketersediaan tersedia, tetapi belum terdapat data perangkat."
        )

    baris = []

    for p in perangkat:
        device_id = tex(p["device_id"])
        status = tex(p["state_detail"])
        online = num(p["online_proportion"] * 100, 2)
        online_s = num(p["online_s"], 2)
        episodes = num(p["offline_episodes"], 0)
        offline_s = num(p["offline_s"], 2)

        baris.append([
            device_id,
            status,
            online,
            online_s,
            episodes,
            offline_s
        ])

    hasil_tabel = tabel(
        [
            "Perangkat",
            "Status",
            "Online (\\%)",
            "Online (s)",
            "Episode offline",
            "Offline (s)"
        ],
        baris,
        "llrrrr"
    )

    definisi = tex_definisi(data["definisi"])

    return hasil_tabel + "\n" + catatan(definisi)

def antarperangkat(st):
    a = st["antarperangkat"]

    if a["status"] != "tidak_dihitung":
        batal(
            "pembandingan antarperangkat tersedia tetapi "
            "pembangkit tabelnya belum diimplementasikan"
        )

    return catatan(
        "Pembandingan antarperangkat tidak dihitung: hanya "
        + num(len(a["perangkat"]), 0)
        + " perangkat nyata dengan firmware yang sama, sedangkan "
        "pembandingan membutuhkan sekurang-kurangnya dua."
    )

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--stat", default="hasil/stat.json")
    p.add_argument("--keluar", default="hasil/tex")
    a = p.parse_args()

    st = json.loads(Path(a.stat).read_bytes())
    out = Path(a.keluar)
    out.mkdir(parents=True, exist_ok=True)

    for f in out.glob("*.tex"):
        f.unlink()

    hasil = {
        "penerimaan_alasan": alasan(st),
        "inferensi_tabel": inferensi(st),
        "ota_ringkas": ota_ringkas(st),
        "ota_transisi": ota_transisi(st),
        "ketersediaan": ketersediaan(st),
        "antarperangkat": antarperangkat(st),
    }

    for nama, isi in hasil.items():
        (out / f"{nama}.tex").write_text(
            "% DIBANGKITKAN OLEH tools/bangkit_tabel.py -- JANGAN DIEDIT MANUAL.\n"
            + isi,
            encoding="utf-8"
        )
        print(f"{nama}.tex: {len(isi.splitlines())} baris")

if __name__ == "__main__":
    main()
