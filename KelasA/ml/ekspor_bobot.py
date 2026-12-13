"""Ekspor otomatis bobot model P1 (D1) ke Rust (int8 simetris) + evaluasi dampak kuantisasi."""

from __future__ import annotations

import hashlib
import json
import pickle
from pathlib import Path

import numpy as np
from sklearn.metrics import accuracy_score, f1_score

from latih import hitung_anggaran_memori_lr, latih_lr
from muat import baca_konfigurasi, muat_d1, muat_manifes
from praproses import FoldPreprocessor


def kuantisasi_int8_simetris(coef: np.ndarray) -> tuple[np.ndarray, float]:
    """Kuantisasi simetris satu skala per lapis ke i8 [-127, 127]."""
    max_abs = float(np.max(np.abs(coef)))
    skala = max_abs / 127.0 if max_abs > 0.0 else 1.0
    q = np.clip(np.round(coef / skala), -127, 127).astype(np.int8)
    return q, skala


def softmax_f32(logits: np.ndarray) -> np.ndarray:
    shifted = logits - np.max(logits, axis=-1, keepdims=True)
    exps = np.exp(shifted.astype(np.float32))
    return exps / np.sum(exps, axis=-1, keepdims=True)


def prediksi_simulasi_int8(
    X_raw_sel: np.ndarray,
    rerata: np.ndarray,
    skala_fitur: np.ndarray,
    bobot_q: np.ndarray,
    bobot_skala: float,
    bias: np.ndarray,
) -> tuple[np.ndarray, np.ndarray]:
    """Simulasi aritmetika persis seperti di papan ESP32-S3 (f32 + i8 bobot)."""
    x_norm = (X_raw_sel.astype(np.float32) - rerata.astype(np.float32)) / skala_fitur.astype(np.float32)
    w_deq = bobot_q.astype(np.float32) * np.float32(bobot_skala)
    logits = x_norm @ w_deq.T + bias.astype(np.float32)
    probs = softmax_f32(logits)
    preds = np.argmax(probs, axis=1)
    return preds, probs


def format_array_f32(vals: np.ndarray, per_line: int = 6) -> str:
    items = [f"{float(v):.9g}_f32" for v in vals]
    lines = [
        "    " + ", ".join(items[i : i + per_line])
        for i in range(0, len(items), per_line)
    ]
    return ",\n".join(lines)


def format_matrix_i8(mat: np.ndarray) -> str:
    rows = []
    for r in mat:
        items = ", ".join(f"{int(v)}" for v in r)
        rows.append(f"    [{items}]")
    return ",\n".join(rows)


def evaluasi_dampak_kuantisasi_cv(cfg: dict) -> dict:
    """Bandingkan Macro-F1 Python f32 vs Simulasi int8 pada 5 lipatan manifes beku."""
    ds = muat_d1(cfg)
    manifes = muat_manifes(Path(cfg["dataset"]["berkas_manifes"]))
    seed = int(cfg["seed"])

    with open(cfg["keluaran"]["model_pkl"], "rb") as f:
        bundle = pickle.load(f)
    hp = bundle["hiperparameter"]
    max_iter = int(cfg["pemodelan"]["kandidat_utama"]["max_iter"])

    f1_f32_list = []
    f1_i8_list = []
    bal_f32_list = []
    bal_i8_list = []
    acc_f32_list = []
    acc_i8_list = []
    max_prob_diff = 0.0
    label_mismatch_cv = 0

    for fold in manifes["lipatan_luar"]:
        uji_set = set(int(x) for x in fold["uji_exp_ids"])
        test_mask = np.array([int(eid) in uji_set for eid in ds.exp_ids])
        train_idx = np.where(~test_mask)[0]
        test_idx = np.where(test_mask)[0]

        prep, X_tr = FoldPreprocessor.fit_on_train(
            ds.X[train_idx], ds.y[train_idx], top_k=int(hp["top_k"])
        )
        clf = latih_lr(
            X_tr, ds.y[train_idx], float(hp["C"]), max_iter, hp["class_weight"], seed
        )

        # Python f32 / sklearn
        X_te_norm = prep.transform(ds.X[test_idx])
        probs_f32 = clf.predict_proba(X_te_norm)
        pred_f32 = np.argmax(probs_f32, axis=1)

        # Simulasi int8
        bobot_q, bobot_skala = kuantisasi_int8_simetris(clf.coef_)
        X_te_sel = ds.X[test_idx][:, prep.selected_indices]
        pred_i8, probs_i8 = prediksi_simulasi_int8(
            X_te_sel,
            prep.scaler.mean_[prep.selected_indices],
            prep.scaler.scale_[prep.selected_indices],
            bobot_q,
            bobot_skala,
            clf.intercept_,
        )

        max_prob_diff = max(
            max_prob_diff, float(np.max(np.abs(probs_f32.astype(np.float32) - probs_i8)))
        )
        label_mismatch_cv += int(np.sum(pred_f32 != pred_i8))

        y_t = ds.y[test_idx]
        present = sorted(int(c) for c in np.unique(y_t))
        f1_f32_list.append(
            float(f1_score(y_t, pred_f32, labels=present, average="macro", zero_division=0))
        )
        f1_i8_list.append(
            float(f1_score(y_t, pred_i8, labels=present, average="macro", zero_division=0))
        )
        bal_f32_list.append(
            float(np.mean([np.mean(pred_f32[y_t == c] == c) for c in present]))
        )
        bal_i8_list.append(
            float(np.mean([np.mean(pred_i8[y_t == c] == c) for c in present]))
        )
        acc_f32_list.append(float(accuracy_score(y_t, pred_f32)))
        acc_i8_list.append(float(accuracy_score(y_t, pred_i8)))

    return {
        "python_f32_macro_f1_mean": float(np.mean(f1_f32_list)),
        "python_f32_macro_f1_std": float(np.std(f1_f32_list, ddof=0)),
        "simulasi_int8_macro_f1_mean": float(np.mean(f1_i8_list)),
        "simulasi_int8_macro_f1_std": float(np.std(f1_i8_list, ddof=0)),
        "python_f32_bal_acc_mean": float(np.mean(bal_f32_list)),
        "simulasi_int8_bal_acc_mean": float(np.mean(bal_i8_list)),
        "python_f32_acc_mean": float(np.mean(acc_f32_list)),
        "simulasi_int8_acc_mean": float(np.mean(acc_i8_list)),
        "selisih_prob_maks_f32_vs_int8_cv": max_prob_diff,
        "ketidaksepakatan_label_f32_vs_int8_cv": label_mismatch_cv,
    }


def main() -> None:
    cfg = baca_konfigurasi("ml/konfigurasi.yaml")
    pkl_path = Path(cfg["keluaran"]["model_pkl"])
    pkl_sha = hashlib.sha256(pkl_path.read_bytes()).hexdigest()

    with open(pkl_path, "rb") as f:
        bundle = pickle.load(f)

    prep: FoldPreprocessor = bundle["preprocessor"]
    clf = bundle["classifier"]
    label_names: list[str] = bundle["label_names"]
    sel_idx = prep.selected_indices
    n_features = len(sel_idx)
    n_classes = len(label_names)

    budget = cfg["anggaran_perangkat"]
    mem = hitung_anggaran_memori_lr(n_features, n_classes)
    if mem["bobot_byte"] > int(budget["maks_bobot_byte"]):
        raise SystemExit(
            f"GERBANG G3 GAGAL: ukuran bobot {mem['bobot_byte']} B > batas {budget['maks_bobot_byte']} B"
        )
    if mem["penyangga_byte"] > int(budget["maks_penyangga_byte"]):
        raise SystemExit(
            f"GERBANG G3 GAGAL: penyangga {mem['penyangga_byte']} B > batas {budget['maks_penyangga_byte']} B"
        )

    bobot_q, bobot_skala = kuantisasi_int8_simetris(clf.coef_)
    rerata_sel = prep.scaler.mean_[sel_idx]
    skala_sel = prep.scaler.scale_[sel_idx]
    bias = clf.intercept_

    labels_rust = ", ".join(f'"{lbl}"' for lbl in label_names)
    idx_rust = ", ".join(str(int(i)) for i in sel_idx)
    feat_names_rust = ", ".join(f'"{n}"' for n in bundle["selected_feature_names"])

    rust_src = f"""// DIBANGKITKAN OLEH ml/ekspor_bobot.py -- JANGAN DIEDIT MANUAL.
// sumber_model  : {pkl_path.as_posix()}
// sha256_model  : {pkl_sha}
// seed          : {bundle['seed']}
// skema         : int8 simetris, satu skala per lapis
// ukuran_bobot  : {mem['bobot_byte']} byte (batas: {budget['maks_bobot_byte']} byte)
// ukuran_buf    : {mem['penyangga_byte']} byte (batas: {budget['maks_penyangga_byte']} byte)

pub const D1_MODEL_ID: &str = "P1-D1-LR-INT8-v1";
pub const D1_MODEL_SHA256: &str = "{pkl_sha}";
pub const D1_JUMLAH_FITUR: usize = {n_features};
pub const D1_JUMLAH_KELAS: usize = {n_classes};
pub const D1_ESTIMASI_BOBOT_BYTE: usize = {mem['bobot_byte']};
pub const D1_ESTIMASI_PENYANGGA_BYTE: usize = {mem['penyangga_byte']};

pub const D1_LABEL_KELAS: [&str; D1_JUMLAH_KELAS] = [
    {labels_rust}
];

/// Indeks kolom fitur terpilih (dari 432 fitur asli D1 features.csv).
pub const D1_FITUR_INDEKS: [u16; D1_JUMLAH_FITUR] = [
    {idx_rust}
];

pub const D1_FITUR_NAMA: [&str; D1_JUMLAH_FITUR] = [
    {feat_names_rust}
];

/// Parameter penskalaan yang dihitung hanya dari sisi latih.
pub const D1_FITUR_RERATA: [f32; D1_JUMLAH_FITUR] = [
{format_array_f32(rerata_sel)}
];

pub const D1_FITUR_SKALA: [f32; D1_JUMLAH_FITUR] = [
{format_array_f32(skala_sel)}
];

/// Bobot terkuantisasi int8 [kelas][fitur] beserta skala dekuantisasi.
pub const D1_BOBOT_Q: [[i8; D1_JUMLAH_FITUR]; D1_JUMLAH_KELAS] = [
{format_matrix_i8(bobot_q)}
];

pub const D1_BOBOT_SKALA: f32 = {bobot_skala:.9g}_f32;

pub const D1_BIAS: [f32; D1_JUMLAH_KELAS] = [
{format_array_f32(bias)}
];
"""

    out_rs = Path("src/tinyml/d1_model.rs")
    out_rs.write_text(rust_src, encoding="utf-8")
    rs_sha = hashlib.sha256(out_rs.read_bytes()).hexdigest()

    dampak = evaluasi_dampak_kuantisasi_cv(cfg)
    dampak["model_pkl_sha256"] = pkl_sha
    dampak["d1_model_rs_sha256"] = rs_sha
    dampak["bobot_byte"] = mem["bobot_byte"]
    dampak["penyangga_byte"] = mem["penyangga_byte"]

    out_json = Path("hasil/dampak_kuantisasi_python.json")
    out_json.write_text(json.dumps(dampak, indent=2) + "\n", encoding="utf-8")

    print("=== EKSPOR BOBOT D1 KE RUST SELESAI ===")
    print(f"Berkas Rust       : {out_rs} (sha256={rs_sha})")
    print(f"Ukuran bobot/buf  : {mem['bobot_byte']} B / {mem['penyangga_byte']} B")
    print(
        f"CV Macro-F1 f32   : {dampak['python_f32_macro_f1_mean']:.4f} +/- {dampak['python_f32_macro_f1_std']:.4f}"
    )
    print(
        f"CV Macro-F1 int8  : {dampak['simulasi_int8_macro_f1_mean']:.4f} +/- {dampak['simulasi_int8_macro_f1_std']:.4f}"
    )
    print(
        f"Selisih prob maks : {dampak['selisih_prob_maks_f32_vs_int8_cv']:.6f} | "
        f"beda label f32 vs int8 CV: {dampak['ketidaksepakatan_label_f32_vs_int8_cv']}"
    )


if __name__ == "__main__":
    main()

