#!/usr/bin/env python3
"""Tahap statistik: gabungkan salinan mentah menjadi hasil/stat.json (+ hash)."""
import argparse, hashlib, json, re
from pathlib import Path

VERSI = "0.1.0"

def muat(d, nama):
    return json.loads((d / f"{nama}.json").read_text(encoding="utf-8"))

POLA_ALASAN = [
    (re.compile(r"^JSON payload tidak valid"), "json_tidak_sah", lambda m: None),
    (re.compile(r"^tenant tidak sesuai"), "tenant_tidak_sesuai", lambda m: None),
    (re.compile(r"^medan_hilang atau tipe_salah: (\w+)$"), "medan_hilang_atau_tipe_salah", lambda m: m.group(1)),
    (re.compile(r'^kategori atau subtopik tidak dikenal: category=Some\("(\w+)"\), sub=Some\("(\w+)"\)$'),
     "topik_tidak_dikenal", lambda m: m.group(1) + "/" + m.group(2)),
]
RINCIAN_AMAN = re.compile(r"^[A-Za-z0-9_/\-]{1,40}$")

def normalisasi_alasan(teks):
    for pola, kode, fmt in POLA_ALASAN:
        m = pola.match(teks)
        if m:
            r = fmt(m)
            if r is not None and not RINCIAN_AMAN.match(r):
                return "lainnya", None
            return kode, r
    return "lainnya", None

def ringkas_alasan(mentah):
    agr = {}
    for teks, n in mentah.items():
        kunci = normalisasi_alasan(teks)
        agr[kunci] = agr.get(kunci, 0) + n
    daftar = [{"kode": k[0], "rincian": k[1], "jumlah": n} for k, n in agr.items()]
    return sorted(daftar, key=lambda d: (-d["jumlah"], d["kode"], d["rincian"] or ""))

def penerimaan(ih):
    dc = ih["document_counts"]
    diterima = dc["accepted_health"] + dc["accepted_inference"] + dc["accepted_ota"]
    ditolak, duplikat = dc["rejected"], dc["duplicate"]
    total = diterima + ditolak + duplikat
    tw = ih["without_received_at"]
    belum = tw["accepted_health"] + tw["accepted_inference"] + tw["accepted_ota"] + tw["duplicate"]
    jam_ok = belum == 0
    return {
        "diterima": diterima,
        "ditolak": ditolak,
        "duplikat": duplikat,
        "laju_penolakan_total": (ditolak / total) if total else None,
        "per_jam": {
            "tersedia": jam_ok,
            "alasan_tidak_tersedia": None if jam_ok else
                f"{belum} dokumen diterima/duplikat belum memiliki received_at sehingga tidak dapat dimasukkan ke jam tertentu",
            "baris": ih["rows"] if jam_ok else [],
        },
        "definisi": ih["definition"],
        "alasan_penolakan": ringkas_alasan(ih.get("rejection_reasons", {})),
        "alasan_penolakan_mentah": ih.get("rejection_reasons", {}),
        "catatan": ["accepted_ota pada endpoint ini mencakup dokumen berawalan TEST- yang dikecualikan pada statistik OTA"],
    }

def ketersediaan(av):
    return {
        "tersedia": len(av["devices"]) > 0,
        "dokumen": av["documents"],
        "perangkat": av["devices"],
        "definisi": av["definition"],
        "dihitung_pada": av["generated_at"],
    }

def latensi(lt):
    s = sorted(lt["samples_ms"])
    n = len(s)
    return {
        "tersedia": n > 0,
        "n": lt["n"],
        "median_ms": lt["median_ms"],
        "p95_ms": lt["p95_ms"],
        "maks_ms": lt["max_ms"],
        "dokumen_non_sintetis": lt["documents_non_synthetic"],
        "dikecualikan": {
            "tanpa_received_at": lt["excluded_no_received_at"],
            "jam_belum_sinkron": lt["excluded_not_synced"],
            "tidak_terbaca": lt["excluded_unparsable"],
            "negatif": lt["excluded_negative"],
        },
        "cdf": [[x, (i + 1) / n] for i, x in enumerate(s)],
    }

def antarperangkat(inf):
    perangkat = sorted({r["device_id"] for r in inf["rows"]})
    ok = len(perangkat) >= 2
    return {
        "status": "dihitung" if ok else "tidak_dihitung",
        "perangkat": perangkat,
        "alasan": None if ok else "kurang dari dua perangkat nyata dengan firmware sama; tidak ada angka yang dikarang",
    }

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--masukan", default="hasil/mentah")
    p.add_argument("--keluar", default="hasil/stat.json")
    a = p.parse_args()
    d = Path(a.masukan)
    manifest = muat(d, "manifest")
    inf = muat(d, "inference_distribution")
    stat = {
        "skema": "stat-v1",
        "versi_pembangkit": VERSI,
        "periode": {"awal": None, "akhir": None,
                    "catatan": "belum ada parameter periode; angka mencakup seluruh data non-sintetis"},
        "sumber_sha256": {k: v["sha256"] for k, v in manifest["berkas"].items()},
        "kesehatan_penerimaan": penerimaan(muat(d, "ingestion_health")),
        "ketersediaan": ketersediaan(muat(d, "device_availability")),
        "inferensi": inf,
        "latensi": latensi(muat(d, "latency")),
        "ota": muat(d, "ota_campaigns"),
        "antarperangkat": antarperangkat(inf),
    }
    out = Path(a.keluar)
    out.parent.mkdir(parents=True, exist_ok=True)
    data = (json.dumps(stat, indent=2, sort_keys=True, ensure_ascii=False) + "\n").encode("utf-8")
    out.write_bytes(data)
    h = hashlib.sha256(data).hexdigest()
    Path(str(out) + ".sha256").write_text(f"{h}  {out.name}\n", encoding="utf-8")
    kp = stat["kesehatan_penerimaan"]
    print(f"stat.json: {len(data)} byte, sha256={h}")
    print(f"penerimaan: diterima={kp['diterima']} ditolak={kp['ditolak']} duplikat={kp['duplikat']} laju_total={kp['laju_penolakan_total']:.4f} per_jam_tersedia={kp['per_jam']['tersedia']}")
    print(f"latensi tersedia={stat['latensi']['tersedia']} | ketersediaan tersedia={stat['ketersediaan']['tersedia']} | antarperangkat={stat['antarperangkat']['status']} | kampanye OTA={stat['ota']['totals']['campaigns']}")

if __name__ == "__main__":
    main()