"""Pelatihan dan Validasi Silang Bersarang (Nested GroupKFold) untuk D1 (Tugas P1)."""

from __future__ import annotations

import hashlib
import pickle
import platform
import subprocess
import sys
from collections import Counter
from pathlib import Path
from typing import Any

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.model_selection import GroupKFold

from evaluasi import (
    hitung_metrik_lipatan,
    metrik_per_kelas_keseluruhan,
    ringkas_lintas_lipatan,
    simpan_json,
    simpan_matriks_kerancuan,
    simpan_skor_per_lipatan,
)
from muat import baca_konfigurasi, muat_d1, muat_manifes
from praproses import FoldPreprocessor, verify_no_leakage


def hitung_anggaran_memori_lr(n_features: int, n_classes: int) -> dict[str, int]:
    """Menghitung ukuran memori model Logistic Regression terkuantisasi int8 di ESP32-S3."""
    # Bobot int8 [K x F] + bias f32 [K] + mean f32 [F] + scale f32 [F] + indeks fitur u16 [F] + 1 f32 skala bobot
    weights_q_bytes = n_classes * n_features * 1
    bias_bytes = n_classes * 4
    scaler_bytes = n_features * 4 * 2
    idx_bytes = n_features * 2 if n_features < 432 else 0
    total_bobot_byte = weights_q_bytes + bias_bytes + scaler_bytes + idx_bytes + 4

    # Penyangga kerja inferensi: vektor terstandarisasi f32 [F] + skor logit f32 [K] + prob f32 [K]
    penyangga_byte = (n_features * 4) + (n_classes * 4 * 2)
    return {
        "bobot_byte": int(total_bobot_byte),
        "penyangga_byte": int(penyangga_byte),
    }


def latih_lr(
    X_train: np.ndarray,
    y_train: np.ndarray,
    C: float,
    max_iter: int,
    class_weight: str | None,
    seed: int,
) -> LogisticRegression:
    clf = LogisticRegression(
        C=C,
        max_iter=max_iter,
        class_weight=class_weight,
        random_state=seed,
        solver="lbfgs",
    )
    clf.fit(X_train, y_train)
    return clf


def prediksi_dengan_ruang_kelas(
    clf: LogisticRegression, X_eval: np.ndarray, n_classes: int
) -> np.ndarray:
    """Memastikan prediksi aman meskipun ada kelas yang tidak muncul di lipatan latih."""
    return clf.predict(X_eval)


def seleksi_lingkar_dalam(
    X_outer_train: np.ndarray,
    y_outer_train: np.ndarray,
    groups_outer_train: np.ndarray,
    n_classes: int,
    cfg: dict[str, Any],
    seed: int,
) -> tuple[dict[str, Any], list[dict[str, Any]]]:
    """Nested CV lingkar dalam: menyetel hiperparameter tanpa menyentuh lipatan uji luar."""
    cand_cfg = cfg["pemodelan"]["kandidat_utama"]
    budget = cfg["anggaran_perangkat"]
    max_iter = int(cand_cfg["max_iter"])

    unique_inner_batches = np.unique(groups_outer_train)
    inner_gkf = GroupKFold(n_splits=len(unique_inner_batches))

    riwayat = []
    terbaik: dict[str, Any] | None = None

    for top_k in cand_cfg["grid_top_k"]:
        mem = hitung_anggaran_memori_lr(int(top_k), n_classes)
        lolos_anggaran = (
            mem["bobot_byte"] <= int(budget["maks_bobot_byte"])
            and mem["penyangga_byte"] <= int(budget["maks_penyangga_byte"])
        )
        if not lolos_anggaran:
            riwayat.append(
                {
                    "top_k": int(top_k),
                    "status": "ditolak_anggaran_memori",
                    "memori": mem,
                }
            )
            continue

        for C in cand_cfg["grid_C"]:
            for cw in cand_cfg["grid_class_weight"]:
                inner_f1s = []
                inner_bals = []
                for tr_idx, va_idx in inner_gkf.split(
                    X_outer_train, y_outer_train, groups_outer_train
                ):
                    prep, X_tr_p = FoldPreprocessor.fit_on_train(
                        X_outer_train[tr_idx], y_outer_train[tr_idx], top_k=int(top_k)
                    )
                    X_va_p = prep.transform(X_outer_train[va_idx])
                    clf = latih_lr(
                        X_tr_p, y_outer_train[tr_idx], float(C), max_iter, cw, seed
                    )
                    y_va_pred = prediksi_dengan_ruang_kelas(clf, X_va_p, n_classes)

                    present = sorted(int(c) for c in np.unique(y_outer_train[va_idx]))
                    from sklearn.metrics import f1_score

                    f1_val = float(
                        f1_score(
                            y_outer_train[va_idx],
                            y_va_pred,
                            labels=present,
                            average="macro",
                            zero_division=0,
                        )
                    )
                    recalls = [
                        float(np.mean(y_va_pred[y_outer_train[va_idx] == c] == c))
                        for c in present
                    ]
                    inner_f1s.append(f1_val)
                    inner_bals.append(float(np.mean(recalls)))

                mean_f1 = float(np.mean(inner_f1s))
                mean_bal = float(np.mean(inner_bals))
                entry = {
                    "top_k": int(top_k),
                    "C": float(C),
                    "class_weight": cw,
                    "inner_macro_f1": mean_f1,
                    "inner_balanced_acc": mean_bal,
                    "memori": mem,
                }
                riwayat.append(entry)

                # Tie-breaker: pilih macro-F1 lebih tinggi, lalu balanced accuracy, lalu top_k lebih hemat
                if terbaik is None or (
                    (mean_f1, mean_bal, -int(top_k))
                    > (
                        terbaik["inner_macro_f1"],
                        terbaik["inner_balanced_acc"],
                        -terbaik["top_k"],
                    )
                ):
                    terbaik = entry

    assert terbaik is not None, "Tidak ada kandidat model yang memenuhi anggaran memori!"
    return terbaik, riwayat


def catat_lingkungan(out_path: str | Path) -> None:
    res = subprocess.run(
        [sys.executable, "-m", "pip", "freeze"],
        capture_output=True,
        text=True,
        check=True,
    )
    teks = (
        f"Python: {platform.python_version()}\n"
        f"Executable: {sys.executable}\n"
        f"Platform: {platform.platform()}\n\n"
        f"--- pip freeze ---\n"
        f"{res.stdout}"
    )
    p = Path(out_path)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(teks, encoding="utf-8")


def main() -> None:
    root = Path(".")
    cfg = baca_konfigurasi(root / "ml/konfigurasi.yaml")
    seed = int(cfg["seed"])

    ds = muat_d1(cfg, root=root)
    manifes = muat_manifes(root / cfg["dataset"]["berkas_manifes"])
    manifes_sha = hashlib.sha256(
        (root / cfg["dataset"]["berkas_manifes"]).read_bytes()
    ).hexdigest()

    n_classes = len(ds.label_names)
    base_cfg = cfg["pemodelan"]["garis_dasar"]

    base_folds: list[dict[str, Any]] = []
    main_folds: list[dict[str, Any]] = []

    y_true_oof: list[np.ndarray] = []
    y_pred_base_oof: list[np.ndarray] = []
    y_pred_main_oof: list[np.ndarray] = []
    chosen_inner_configs: list[dict[str, Any]] = []

    for fold_spec in manifes["lipatan_luar"]:
        lipatan_no = int(fold_spec["lipatan"])
        batch_uji = fold_spec["batch_uji"]
        uji_exp_set = set(int(x) for x in fold_spec["uji_exp_ids"])

        test_mask = np.array([int(eid) in uji_exp_set for eid in ds.exp_ids])
        train_mask = ~test_mask
        train_idx = np.where(train_mask)[0]
        test_idx = np.where(test_mask)[0]

        # Gerbang G2: pastikan tidak ada kebocoran grup maupun kebocoran penskalaan
        if set(ds.groups[train_idx]) & set(ds.groups[test_idx]):
            raise AssertionError(f"Kebocoran kelompok pada lipatan {lipatan_no}!")
        verify_no_leakage(ds.X, ds.y, train_idx, test_idx)

        # ---- 1. Garis Dasar (Regresi Logistik standar, semua 432 fitur) ----
        mem_base = hitung_anggaran_memori_lr(432, n_classes)
        prep_base, X_tr_base = FoldPreprocessor.fit_on_train(
            ds.X[train_idx], ds.y[train_idx], top_k=432
        )
        X_te_base = prep_base.transform(ds.X[test_idx])
        clf_base = latih_lr(
            X_tr_base,
            ds.y[train_idx],
            float(base_cfg["C"]),
            int(base_cfg["max_iter"]),
            base_cfg["class_weight"],
            seed,
        )
        y_pred_base = clf_base.predict(X_te_base)
        m_base = hitung_metrik_lipatan(ds.y[test_idx], y_pred_base, ds.label_names)
        m_base["lipatan"] = lipatan_no
        m_base["batch_uji"] = batch_uji
        base_folds.append(m_base)

        # ---- 2. Model Utama (Nested CV: penyetelan hanya pada lipatan latih) ----
        best_hp, _ = seleksi_lingkar_dalam(
            ds.X[train_idx],
            ds.y[train_idx],
            ds.groups[train_idx],
            n_classes,
            cfg,
            seed,
        )
        chosen_inner_configs.append(best_hp)

        prep_main, X_tr_main = FoldPreprocessor.fit_on_train(
            ds.X[train_idx], ds.y[train_idx], top_k=int(best_hp["top_k"])
        )
        X_te_main = prep_main.transform(ds.X[test_idx])
        clf_main = latih_lr(
            X_tr_main,
            ds.y[train_idx],
            float(best_hp["C"]),
            int(cfg["pemodelan"]["kandidat_utama"]["max_iter"]),
            best_hp["class_weight"],
            seed,
        )
        y_pred_main = clf_main.predict(X_te_main)
        m_main = hitung_metrik_lipatan(ds.y[test_idx], y_pred_main, ds.label_names)
        m_main["lipatan"] = lipatan_no
        m_main["batch_uji"] = batch_uji
        m_main["hiperparameter_terpilih"] = {
            "top_k": best_hp["top_k"],
            "C": best_hp["C"],
            "class_weight": best_hp["class_weight"],
            "memori": best_hp["memori"],
        }
        main_folds.append(m_main)

        y_true_oof.append(ds.y[test_idx])
        y_pred_base_oof.append(y_pred_base)
        y_pred_main_oof.append(y_pred_main)

    y_true_all = np.concatenate(y_true_oof)
    y_pred_base_all = np.concatenate(y_pred_base_oof)
    y_pred_main_all = np.concatenate(y_pred_main_oof)

    per_kelas_base, _ = metrik_per_kelas_keseluruhan(
        y_true_all, y_pred_base_all, ds.label_names
    )
    per_kelas_main, cm_main = metrik_per_kelas_keseluruhan(
        y_true_all, y_pred_main_all, ds.label_names
    )

    # Pilih konfigurasi final dari mode (konfigurasi paling sering menang di lingkar luar)
    hp_tuples = [
        (c["top_k"], c["C"], c["class_weight"]) for c in chosen_inner_configs
    ]
    final_top_k, final_C, final_cw = Counter(hp_tuples).most_common(1)[0][0]
    final_prep, X_full_scaled = FoldPreprocessor.fit_on_train(
        ds.X, ds.y, top_k=int(final_top_k)
    )
    final_clf = latih_lr(
        X_full_scaled,
        ds.y,
        float(final_C),
        int(cfg["pemodelan"]["kandidat_utama"]["max_iter"]),
        final_cw,
        seed,
    )
    final_mem = hitung_anggaran_memori_lr(int(final_top_k), n_classes)

    out_cfg = cfg["keluaran"]
    pkl_path = root / out_cfg["model_pkl"]
    pkl_path.parent.mkdir(parents=True, exist_ok=True)
    with open(pkl_path, "wb") as f:
        pickle.dump(
            {
                "dataset": "D1",
                "seed": seed,
                "label_names": ds.label_names,
                "feature_names_all": ds.feature_names,
                "selected_feature_names": [
                    ds.feature_names[i] for i in final_prep.selected_indices
                ],
                "preprocessor": final_prep,
                "classifier": final_clf,
                "hiperparameter": {
                    "top_k": int(final_top_k),
                    "C": float(final_C),
                    "class_weight": final_cw,
                },
                "memori": final_mem,
            },
            f,
        )
    pkl_sha = hashlib.sha256(pkl_path.read_bytes()).hexdigest()

    simpan_json(
        {
            "tugas": "P1",
            "dataset": "D1",
            "model": "garis_dasar_logistic_regression",
            "seed": seed,
            "sumber_fitur_sha256": ds.sha256_fitur,
            "manifes_sha256": manifes_sha,
            "anggaran_perangkat": cfg["anggaran_perangkat"],
            "estimasi_memori_byte": hitung_anggaran_memori_lr(432, n_classes),
            "ringkasan_sebaran": ringkas_lintas_lipatan(base_folds),
            "per_lipatan": base_folds,
            "per_kelas_gabungan_oof": per_kelas_base,
        },
        root / out_cfg["metrik_garis_dasar"],
    )

    simpan_json(
        {
            "tugas": "P1",
            "dataset": "D1",
            "model": "utama_nested_cv_logistic_regression",
            "seed": seed,
            "sumber_fitur_sha256": ds.sha256_fitur,
            "manifes_sha256": manifes_sha,
            "model_pkl": out_cfg["model_pkl"],
            "model_pkl_sha256": pkl_sha,
            "anggaran_perangkat": cfg["anggaran_perangkat"],
            "hiperparameter_final": {
                "top_k": int(final_top_k),
                "C": float(final_C),
                "class_weight": final_cw,
                "estimasi_memori": final_mem,
            },
            "ringkasan_sebaran": ringkas_lintas_lipatan(main_folds),
            "per_lipatan": main_folds,
            "per_kelas_gabungan_oof": per_kelas_main,
            "catatan_metodologi": (
                "Macro-F1 dan balanced accuracy per lipatan dihitung hanya atas kelas yang hadir "
                "pada sisi uji lipatan tersebut. Matriks kerancuan dan metrik per kelas "
                "gabungan dihitung atas 58 prediksi out-of-fold."
            ),
        },
        root / out_cfg["metrik_utama"],
    )

    simpan_skor_per_lipatan(base_folds, main_folds, root / out_cfg["skor_per_lipatan"])
    simpan_matriks_kerancuan(cm_main, ds.label_names, root / out_cfg["matriks_kerancuan"])
    catat_lingkungan(root / out_cfg["lingkungan"])

    print("=== PELATIHAN M3 (D1 - P1) SELESAI ===")
    b_sum = ringkas_lintas_lipatan(base_folds)
    m_sum = ringkas_lintas_lipatan(main_folds)
    print(
        f"Garis dasar : Macro-F1={b_sum['macro_f1_mean']:.4f} +/- {b_sum['macro_f1_std']:.4f} | "
        f"BalAcc={b_sum['balanced_accuracy_mean']:.4f} +/- {b_sum['balanced_accuracy_std']:.4f}"
    )
    print(
        f"Model utama : Macro-F1={m_sum['macro_f1_mean']:.4f} +/- {m_sum['macro_f1_std']:.4f} | "
        f"BalAcc={m_sum['balanced_accuracy_mean']:.4f} +/- {m_sum['balanced_accuracy_std']:.4f}"
    )
    print(
        f"Model final : top_k={final_top_k}, C={final_C}, class_weight={final_cw}, "
        f"bobot={final_mem['bobot_byte']} B, penyangga={final_mem['penyangga_byte']} B"
    )
    print(f"model_pkl_sha256: {pkl_sha}")


if __name__ == "__main__":
    main()

