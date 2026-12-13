"""Pengujian otomatis M3: T-VAL-03 (anti-kebocoran) dan T-VAL-04 (reproduktibilitas seed)."""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

import numpy as np

from muat import baca_konfigurasi, muat_d1
from praproses import verify_no_leakage


def main() -> None:
    cfg = baca_konfigurasi("ml/konfigurasi.yaml")
    ds = muat_d1(cfg)

    # T-VAL-03: verifikasi anti-kebocoran pada setiap lipatan batch
    for batch in sorted(set(ds.groups)):
        test_idx = np.where(ds.groups == batch)[0]
        train_idx = np.where(ds.groups != batch)[0]
        verify_no_leakage(ds.X, ds.y, train_idx, test_idx)
    print("[PASS] T-VAL-03: parameter penskalaan & seleksi fitur bebas kebocoran data uji.")

    # T-VAL-04: jalankan latih.py dua kali dengan seed sama dan bandingkan metrik JSON
    subprocess.run([sys.executable, "ml/latih.py"], check=True)
    run1_base = Path(cfg["keluaran"]["metrik_garis_dasar"]).read_text(encoding="utf-8")
    run1_main = Path(cfg["keluaran"]["metrik_utama"]).read_text(encoding="utf-8")

    subprocess.run([sys.executable, "ml/latih.py"], check=True)
    run2_base = Path(cfg["keluaran"]["metrik_garis_dasar"]).read_text(encoding="utf-8")
    run2_main = Path(cfg["keluaran"]["metrik_utama"]).read_text(encoding="utf-8")

    assert run1_base == run2_base, "T-VAL-04 GAGAL: metrik garis dasar tidak deterministik!"
    assert run1_main == run2_main, "T-VAL-04 GAGAL: metrik utama tidak deterministik!"

    m = json.loads(run2_main)
    assert m["hiperparameter_final"]["estimasi_memori"]["bobot_byte"] <= cfg["anggaran_perangkat"]["maks_bobot_byte"]
    assert m["hiperparameter_final"]["estimasi_memori"]["penyangga_byte"] <= cfg["anggaran_perangkat"]["maks_penyangga_byte"]
    print("[PASS] T-VAL-04 & T-MOD-03: dua jalan identik dan ukuran model dalam anggaran.")


if __name__ == "__main__":
    main()

