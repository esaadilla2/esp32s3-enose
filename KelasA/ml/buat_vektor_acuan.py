"""Pembangkit >= 100 vektor uji acuan (termasuk kasus batas & kelas paling jarang) untuk M4."""

from __future__ import annotations

import csv
import hashlib
import pickle
from pathlib import Path

import numpy as np

from ekspor_bobot import kuantisasi_int8_simetris, prediksi_simulasi_int8
from muat import baca_konfigurasi, muat_d1


def main() -> None:
    cfg = baca_konfigurasi("ml/konfigurasi.yaml")
    seed = int(cfg["seed"])
    rng = np.random.default_rng(seed)

    ds = muat_d1(cfg)
    with open(cfg["keluaran"]["model_pkl"], "rb") as f:
        bundle = pickle.load(f)

    prep = bundle["preprocessor"]
    clf = bundle["classifier"]
    label_names: list[str] = bundle["label_names"]
    sel_idx = prep.selected_indices
    n_features = len(sel_idx)

    X_sel_real = ds.X[:, sel_idx]

    vektor_list: list[np.ndarray] = []
    sumber_list: list[str] = []

    # 1. Seluruh 58 sampel nyata D1 (mencakup semua 5 batch uji & kelas paling jarang 3-sampel)
    for i in range(len(X_sel_real)):
        vektor_list.append(X_sel_real[i].astype(np.float32))
        sumber_list.append(f"d1_nyata:exp{int(ds.exp_ids[i])}:{ds.groups[i]}:{label_names[ds.y[i]]}")

    # 2. Kasus batas ekstrem global per fitur (nilai terkecil & terbesar)
    feat_min = np.min(X_sel_real, axis=0).astype(np.float32)
    feat_max = np.max(X_sel_real, axis=0).astype(np.float32)
    vektor_list.append(feat_min)
    sumber_list.append("batas_ekstrem:min_global")
    vektor_list.append(feat_max)
    sumber_list.append("batas_ekstrem:max_global")

    # 3. Sampel batas & kelas paling jarang (air, ace-1, ace-0.1-eth-1, ace-1-eth-0.1) + perturbasi
    #    terkontrol sampai total >= 108 vektor uji acuan.
    rare_labels = {"air", "ace-1", "ace-0.1-eth-1", "ace-1-eth-0.1"}
    rare_indices = [i for i, y_i in enumerate(ds.y) if label_names[y_i] in rare_labels]

    # Tambah perturbasi kecil (2%) dan sedang (8%) untuk kelas paling jarang & sampel batas lainnya
    feat_std = np.std(X_sel_real, axis=0).astype(np.float32)
    feat_std = np.where(feat_std == 0.0, 1e-3, feat_std)

    idx_pool = rare_indices + list(range(len(X_sel_real)))
    step = 0
    while len(vektor_list) < 108:
        src_i = idx_pool[step % len(idx_pool)]
        scale_noise = 0.02 if step < len(rare_indices) * 2 else 0.05
        noise = rng.normal(0.0, scale_noise, size=n_features).astype(np.float32) * feat_std
        v_new = np.clip(X_sel_real[src_i].astype(np.float32) + noise, feat_min, feat_max)
        tag = "batas_kelas_jarang" if src_i in rare_indices else "batas_uji_perturbasi"
        vektor_list.append(v_new)
        sumber_list.append(f"{tag}:exp{int(ds.exp_ids[src_i])}:{step}")
        step += 1

    X_acuan = np.vstack(vektor_list).astype(np.float32)

    # Hitung keluaran acuan Python f32 & Simulasi int8
    X_acuan_norm = (X_acuan.astype(np.float64) - prep.scaler.mean_[sel_idx]) / prep.scaler.scale_[sel_idx]
    probs_f32 = clf.predict_proba(X_acuan_norm).astype(np.float32)
    preds_f32 = np.argmax(probs_f32, axis=1)

    bobot_q, bobot_skala = kuantisasi_int8_simetris(clf.coef_)
    preds_i8, probs_i8 = prediksi_simulasi_int8(
        X_acuan,
        prep.scaler.mean_[sel_idx],
        prep.scaler.scale_[sel_idx],
        bobot_q,
        bobot_skala,
        clf.intercept_,
    )

    # Simpan hasil/vektor_acuan.csv
    csv_path = Path("hasil/vektor_acuan.csv")
    csv_path.parent.mkdir(parents=True, exist_ok=True)
    header = (
        ["idx", "sumber", "label_idx_py_f32", "label_py_f32", "skor_max_py_f32",
         "label_idx_py_int8", "label_py_int8", "skor_max_py_int8"]
        + [f"f_{j}" for j in range(n_features)]
    )
    with open(csv_path, "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(header)
        for i in range(len(X_acuan)):
            p_f32 = int(preds_f32[i])
            p_i8 = int(preds_i8[i])
            row = [
                i,
                sumber_list[i],
                p_f32,
                label_names[p_f32],
                f"{float(probs_f32[i, p_f32]):.7f}",
                p_i8,
                label_names[p_i8],
                f"{float(probs_i8[i, p_i8]):.7f}",
            ] + [f"{float(v):.7g}" for v in X_acuan[i]]
            w.writerow(row)

    csv_sha = hashlib.sha256(csv_path.read_bytes()).hexdigest()

    # Bangkitkan src/tinyml/d1_vektor_acuan.rs untuk uji langsung di ESP32-S3
    vektor_lines = []
    for row in X_acuan:
        vals = ", ".join(f"{float(v):.7g}_f32" for v in row)
        vektor_lines.append(f"    [{vals}]")
    vektor_body = ",\n".join(vektor_lines)

    skor_i8_body = ",\n    ".join(
        ", ".join(f"{float(probs_i8[i, preds_i8[i]]):.7f}_f32" for i in range(k, min(k + 8, len(X_acuan))))
        for k in range(0, len(X_acuan), 8)
    )
    skor_f32_body = ",\n    ".join(
        ", ".join(f"{float(probs_f32[i, preds_f32[i]]):.7f}_f32" for i in range(k, min(k + 8, len(X_acuan))))
        for k in range(0, len(X_acuan), 8)
    )
    lbl_i8_body = ",\n    ".join(
        ", ".join(str(int(preds_i8[i])) for i in range(k, min(k + 16, len(X_acuan))))
        for k in range(0, len(X_acuan), 16)
    )
    lbl_f32_body = ",\n    ".join(
        ", ".join(str(int(preds_f32[i])) for i in range(k, min(k + 16, len(X_acuan))))
        for k in range(0, len(X_acuan), 16)
    )
    sumber_body = ",\n    ".join(f'"{s}"' for s in sumber_list)

    rs_content = f"""// DIBANGKITKAN OLEH ml/buat_vektor_acuan.py -- JANGAN DIEDIT MANUAL.
// sumber_csv : hasil/vektor_acuan.csv
// sha256_csv : {csv_sha}
// jumlah     : {len(X_acuan)} vektor (>= 100, termasuk kasus batas & kelas paling jarang)

use super::d1_model::D1_JUMLAH_FITUR;

pub const D1_JUMLAH_VEKTOR_UJI: usize = {len(X_acuan)};

pub const D1_VEKTOR_UJI: [[f32; D1_JUMLAH_FITUR]; D1_JUMLAH_VEKTOR_UJI] = [
{vektor_body}
];

pub const D1_LABEL_ACUAN_INT8: [u8; D1_JUMLAH_VEKTOR_UJI] = [
    {lbl_i8_body}
];

pub const D1_SKOR_ACUAN_INT8: [f32; D1_JUMLAH_VEKTOR_UJI] = [
    {skor_i8_body}
];

pub const D1_LABEL_ACUAN_F32: [u8; D1_JUMLAH_VEKTOR_UJI] = [
    {lbl_f32_body}
];

pub const D1_SKOR_ACUAN_F32: [f32; D1_JUMLAH_VEKTOR_UJI] = [
    {skor_f32_body}
];

pub const D1_SUMBER_VEKTOR: [&str; D1_JUMLAH_VEKTOR_UJI] = [
    {sumber_body}
];
"""

    Path("src/tinyml/d1_vektor_acuan.rs").write_text(rs_content, encoding="utf-8")

    diff_f32_i8 = float(np.max(np.abs(probs_f32 - probs_i8)))
    mismatch_f32_i8 = int(np.sum(preds_f32 != preds_i8))
    print(f"=== PEMBANGKIT VEKTOR ACUAN M4 SELESAI ===")
    print(f"Jumlah vektor      : {len(X_acuan)} (58 D1 nyata + {len(X_acuan) - 58} batas/ekstrem)")
    print(f"hasil/vektor_acuan.csv sha256: {csv_sha}")
    print(f"Selisih maks Python f32 vs Simulasi int8: {diff_f32_i8:.6f} | beda label: {mismatch_f32_i8}")


if __name__ == "__main__":
    main()

