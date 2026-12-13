"""Evaluasi metrik klasifikasi D1 (Macro-F1, balanced accuracy, matriks kerancuan)."""

from __future__ import annotations

import csv
import json
from pathlib import Path
from typing import Any

import numpy as np
from sklearn.metrics import (
    accuracy_score,
    confusion_matrix,
    f1_score,
    precision_recall_fscore_support,
)


def hitung_metrik_lipatan(
    y_true: np.ndarray,
    y_pred: np.ndarray,
    label_names: list[str],
) -> dict[str, Any]:
    """Menghitung metrik per lipatan dengan penanganan kelas absen secara eksplisit (§6.2)."""
    n_classes = len(label_names)
    present_idx = sorted(int(c) for c in np.unique(y_true))
    absent_idx = [i for i in range(n_classes) if i not in present_idx]

    # Macro-F1 dan balanced accuracy dihitung HANYA atas kelas yang hadir di sisi uji lipatan ini
    macro_f1 = float(
        f1_score(y_true, y_pred, labels=present_idx, average="macro", zero_division=0)
    )

    recalls_present = []
    for c in present_idx:
        mask = y_true == c
        recalls_present.append(float(np.mean(y_pred[mask] == c)))
    balanced_acc = float(np.mean(recalls_present)) if recalls_present else 0.0
    acc = float(accuracy_score(y_true, y_pred))

    return {
        "n_uji": int(len(y_true)),
        "macro_f1_present": macro_f1,
        "balanced_accuracy_present": balanced_acc,
        "accuracy": acc,
        "kelas_hadir": [label_names[i] for i in present_idx],
        "kelas_absen": [label_names[i] for i in absent_idx],
    }


def ringkas_lintas_lipatan(fold_records: list[dict[str, Any]]) -> dict[str, Any]:
    f1s = [r["macro_f1_present"] for r in fold_records]
    bals = [r["balanced_accuracy_present"] for r in fold_records]
    accs = [r["accuracy"] for r in fold_records]
    return {
        "macro_f1_mean": float(np.mean(f1s)),
        "macro_f1_std": float(np.std(f1s, ddof=0)),
        "macro_f1_min": float(np.min(f1s)),
        "macro_f1_max": float(np.max(f1s)),
        "balanced_accuracy_mean": float(np.mean(bals)),
        "balanced_accuracy_std": float(np.std(bals, ddof=0)),
        "accuracy_mean": float(np.mean(accs)),
        "accuracy_std": float(np.std(accs, ddof=0)),
    }


def metrik_per_kelas_keseluruhan(
    y_true_all: np.ndarray,
    y_pred_all: np.ndarray,
    label_names: list[str],
) -> tuple[list[dict[str, Any]], np.ndarray]:
    labels_idx = list(range(len(label_names)))
    prec, rec, f1, sup = precision_recall_fscore_support(
        y_true_all, y_pred_all, labels=labels_idx, zero_division=0
    )
    per_kelas = []
    for idx, name in enumerate(label_names):
        per_kelas.append(
            {
                "kelas": name,
                "jumlah_sampel": int(sup[idx]),
                "precision": float(prec[idx]),
                "recall": float(rec[idx]),
                "f1": float(f1[idx]),
            }
        )
    cm = confusion_matrix(y_true_all, y_pred_all, labels=labels_idx)
    return per_kelas, cm


def simpan_matriks_kerancuan(
    cm: np.ndarray, label_names: list[str], out_csv: str | Path
) -> None:
    out_path = Path(out_csv)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    with open(out_path, "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["aktual\\prediksi"] + label_names)
        for i, name in enumerate(label_names):
            w.writerow([name] + [int(v) for v in cm[i]])


def simpan_skor_per_lipatan(
    baseline_folds: list[dict[str, Any]],
    main_folds: list[dict[str, Any]],
    out_csv: str | Path,
) -> None:
    out_path = Path(out_csv)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    with open(out_path, "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(
            [
                "lipatan",
                "batch_uji",
                "n_uji",
                "macro_f1_utama",
                "balanced_acc_utama",
                "accuracy_utama",
                "macro_f1_garis_dasar",
                "balanced_acc_garis_dasar",
                "accuracy_garis_dasar",
            ]
        )
        for b, m in zip(baseline_folds, main_folds):
            w.writerow(
                [
                    m["lipatan"],
                    m["batch_uji"],
                    m["n_uji"],
                    f"{m['macro_f1_present']:.6f}",
                    f"{m['balanced_accuracy_present']:.6f}",
                    f"{m['accuracy']:.6f}",
                    f"{b['macro_f1_present']:.6f}",
                    f"{b['balanced_accuracy_present']:.6f}",
                    f"{b['accuracy']:.6f}",
                ]
            )


def simpan_json(data: dict[str, Any], out_path: str | Path) -> None:
    p = Path(out_path)
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

