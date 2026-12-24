#!/usr/bin/env python3
"""Tahap agregasi: ambil angka statistik dari backend, simpan salinan mentah + hash."""
import argparse, hashlib, json, sys, urllib.request, urllib.error
from datetime import datetime, timezone
from pathlib import Path

ENDPOINT = {
    "latency": "/stats/latency",
    "inference_distribution": "/stats/inference-distribution",
    "ingestion_health": "/stats/ingestion-health",
    "ota_campaigns": "/stats/ota-campaigns",
    "device_availability": "/stats/device-availability",
}

def ambil(url, timeout):
    with urllib.request.urlopen(url, timeout=timeout) as r:
        return r.read()

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--base", default="http://localhost:3000")
    p.add_argument("--keluar", default="hasil/mentah")
    p.add_argument("--timeout", type=int, default=180)
    a = p.parse_args()
    out = Path(a.keluar)
    out.mkdir(parents=True, exist_ok=True)
    manifest = {
        "diambil_pada_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "base": a.base,
        "berkas": {},
    }
    for nama, path in ENDPOINT.items():
        try:
            data = ambil(a.base + path, a.timeout)
            json.loads(data)
        except (urllib.error.URLError, ValueError, OSError) as e:
            print(f"GAGAL {path}: {e}", file=sys.stderr)
            sys.exit(1)
        (out / f"{nama}.json").write_bytes(data)
        manifest["berkas"][nama] = {
            "endpoint": path,
            "bytes": len(data),
            "sha256": hashlib.sha256(data).hexdigest(),
        }
        print(f"OK {path} {len(data)} byte")
    (out / "manifest.json").write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False), encoding="utf-8")
    print("Selesai. Salinan mentah di", out)

if __name__ == "__main__":
    main()