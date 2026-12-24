#!/usr/bin/env python3
"""Tahap .dat: tulis berkas data kolom-angka untuk gnuplot HANYA dari stat.json."""
import argparse, hashlib, json, re
from datetime import datetime
from pathlib import Path

AMAN = re.compile(r"^[A-Za-z0-9.\-/]{1,80}$")
KODE = {"IDLE": 0, "OFFERED": 1, "DOWNLOADING": 2, "VERIFYING": 3, "READY_TO_BOOT": 4,
        "REBOOTING": 5, "SELF_TEST": 6, "CONFIRMED": 7, "FAILED": 8, "ROLLED_BACK": 9}

def batal(pesan):
    raise SystemExit("DIBATALKAN: " + pesan)

def aman(s):
    s = str(s)
    if not AMAN.match(s):
        batal(f"teks tidak aman untuk berkas data: {s!r}")
    return s

def angka(v):
    if isinstance(v, bool) or not isinstance(v, (int, float)) or v != v or v in (float("inf"), float("-inf")):
        batal(f"nilai bukan angka sah: {v!r}")
    return v

def tulis(path, judul, kolom, baris, h):
    kepala = [f"# {judul}", f"# sumber: stat.json sha256={h}", f"# kolom: {kolom}"]
    path.write_text("\n".join(kepala + baris) + "\n", encoding="utf-8")
    print(f"{path.name}: {len(baris)} baris")

def inferensi(st, out, h):
    rows = st["inferensi"]["rows"]
    perangkat = sorted({aman(r["device_id"]) for r in rows})
    if len(perangkat) > 1:
        batal("lebih dari satu perangkat pada grafik distribusi inferensi belum didukung")
    if not rows:
        print("inferensi.dat: dilewati (tidak ada data)")
        return
    rows = sorted(rows, key=lambda r: r["label_idx"])
    total = sum(angka(r["count"]) for r in rows)
    baris = [f'{int(angka(r["label_idx"]))} "{aman(r["label"])}" {int(r["count"])} {r["count"] / total * 100:.2f}' for r in rows]
    tulis(out / "inferensi.dat", f"Distribusi label inferensi, perangkat {perangkat[0]}, total {total}",
          "label_idx label jumlah persen", baris, h)

def ota(st, out, h):
    baris, n = [], 0
    for c in st["ota"]["campaigns"]:
        for d in c["devices"]:
            tr = d["transitions"]
            if len(tr) < 2:
                continue
            n += 1
            label = aman(f'{c["campaign_id"]}/{d["device_id"]}')
            t = [datetime.fromisoformat(x["timestamp"]) for x in tr]
            for i in range(len(tr) - 1):
                s = tr[i]["state"]
                if s not in KODE:
                    batal(f"state OTA tidak dikenal: {s!r}")
                a = (t[i] - t[0]).total_seconds()
                b = (t[i + 1] - t[0]).total_seconds()
                baris.append(f'{n} {a:.1f} {b:.1f} {KODE[s]} "{label}"')
    if not baris:
        print("ota_timeline.dat: dilewati (tidak ada data)")
        return
    tulis(out / "ota_timeline.dat", "Interval keadaan OTA per kampanye dan perangkat (detik sejak keadaan pertama)",
          "baris t_mulai_s t_selesai_s kode_keadaan label", baris, h)

def latensi(st, out, h):
    lt = st["latensi"]
    if not lt["tersedia"]:
        print("latensi_cdf.dat: dilewati (belum ada data latensi)")
        return
    baris = [f"{angka(x):.3f} {angka(y):.6f}" for x, y in lt["cdf"]]
    tulis(out / "latensi_cdf.dat", "CDF empiris latensi ujung ke ujung", "latensi_ms proporsi_kumulatif", baris, h)

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--stat", default="hasil/stat.json")
    p.add_argument("--keluar", default="hasil/dat")
    a = p.parse_args()
    mentah = Path(a.stat).read_bytes()
    h = hashlib.sha256(mentah).hexdigest()
    st = json.loads(mentah)
    out = Path(a.keluar)
    out.mkdir(parents=True, exist_ok=True)
    for f in out.glob("*.dat"):
        f.unlink()
    inferensi(st, out, h)
    ota(st, out, h)
    latensi(st, out, h)

if __name__ == "__main__":
    main()