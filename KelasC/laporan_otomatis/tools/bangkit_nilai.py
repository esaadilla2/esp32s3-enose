#!/usr/bin/env python3
"""Tahap nilai: bangkitkan nilai.tex (satu \\newcommand per angka) HANYA dari stat.json."""
import argparse, hashlib, json, re
from datetime import datetime, timezone
from pathlib import Path

TIDAK = "tidak tersedia"
TEKS_AMAN = re.compile(r"^[A-Za-z0-9.:+\- ]{1,80}$")
NAMA_AMAN = re.compile(r"^[A-Za-z]+$")

def batal(pesan):
    raise SystemExit("DIBATALKAN: " + pesan)

def teks(v):
    s = str(v)
    if not TEKS_AMAN.match(s):
        batal(f"nilai teks tidak aman: {s!r}")
    return s

def angka(v, desimal=None):
    if v is None:
        return TIDAK
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        batal(f"nilai bukan angka: {v!r}")
    if v != v or v in (float("inf"), float("-inf")):
        batal(f"nilai angka tidak terhingga/NaN: {v!r}")
    if desimal is None:
        if isinstance(v, int):
            return str(v)
        desimal = 2
    return f"{v:.{desimal}f}".replace(".", ",")

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--stat", default="hasil/stat.json")
    p.add_argument("--keluar", default="hasil/nilai.tex")
    a = p.parse_args()
    sp = Path(a.stat)
    mentah = sp.read_bytes()
    st = json.loads(mentah)
    h = hashlib.sha256(mentah).hexdigest()
    kp, lt, ota = st["kesehatan_penerimaan"], st["latensi"], st["ota"]["totals"]
    per = st["periode"]
    laju = kp["laju_penolakan_total"]
    nilai = [
        ("periodeAwal", teks(per["awal"]) if per["awal"] else "data pertama"),
        ("periodeAkhir", teks(per["akhir"]) if per["akhir"] else "data terakhir"),
        ("waktuBangkit", datetime.now(timezone.utc).strftime("%Y-%m-%d %H:%M UTC")),
        ("versiPembangkit", teks(st["versi_pembangkit"])),
        ("hashStat", teks(h)),
        ("jumlahPerangkat", angka(len(st["antarperangkat"]["perangkat"]))),
        ("barisDipakai", angka(kp["diterima"])),
        ("barisDikecualikan", TIDAK),
        ("pesanDiterima", angka(kp["diterima"])),
        ("pesanDitolak", angka(kp["ditolak"])),
        ("pesanDuplikat", angka(kp["duplikat"])),
        ("lajuPenolakan", angka(None if laju is None else laju * 100, 2)),
        ("latensiN", angka(lt["n"])),
        ("latensiMedian", angka(lt["median_ms"], 1)),
        ("latensiPsembilanlima", angka(lt["p95_ms"], 1)),
        ("latensiMaks", angka(lt["maks_ms"], 1)),
        ("kampanyeOta", angka(ota["campaigns"])),
        ("kampanyeOtaBerhasil", angka(ota["success"])),
        ("kampanyeOtaGagal", angka(ota["failure"])),
        ("kampanyeOtaRollback", angka(ota["rollback"])),
        ("statusAntarperangkat", teks(st["antarperangkat"]["status"].replace("_", " "))),
    ]
    baris = [
        "% DIBANGKITKAN OLEH tools/bangkit_nilai.py -- JANGAN DIEDIT MANUAL.",
        f"% sumber : {sp.name}",
        f"% sha256 : {h}",
    ]
    for nama, v in nilai:
        if not NAMA_AMAN.match(nama):
            batal(f"nama perintah tidak sah: {nama}")
        baris.append("\\newcommand{\\" + nama + "}{" + v + "}")
    out = Path(a.keluar)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(("\n".join(baris) + "\n").encode("utf-8"))
    print(f"nilai.tex: {len(nilai)} perintah ditulis ke {out}")

if __name__ == "__main__":
    main()