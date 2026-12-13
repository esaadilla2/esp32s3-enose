"""Pembacaan data dan verifikasi integritas berkas D1 (Tugas P1)."""

from __future__ import annotations

import csv
import hashlib
import json
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import numpy as np
import yaml


@dataclass(frozen=True)
class DatasetD1:
    X: np.ndarray
    y: np.ndarray
    groups: np.ndarray
    exp_ids: np.ndarray
    feature_names: list[str]
    label_names: list[str]
    sha256_fitur: str


def baca_konfigurasi(path: str | Path = "ml/konfigurasi.yaml") -> dict[str, Any]:
    with open(path, "r", encoding="utf-8") as f:
        return yaml.safe_load(f)


def verifikasi_checksum(berkas_fitur: Path, berkas_checksum: Path) -> str:
    """Memastikan hash SHA-256 berkas fitur cocok dengan catatan data/checksums.sha256."""
    actual_sha = hashlib.sha256(berkas_fitur.read_bytes()).hexdigest()
    target_posix = berkas_fitur.as_posix()

    expected_sha = None
    with open(berkas_checksum, "r", encoding="utf-8") as f:
        for line in f:
            parts = line.strip().split()
            if len(parts) == 2 and parts[1] == target_posix:
                expected_sha = parts[0]
                break

    if expected_sha is None:
        raise FileNotFoundError(
            f"Entri {target_posix} tidak ditemukan di {berkas_checksum}"
        )
    if actual_sha != expected_sha:
        raise ValueError(
            f"Hash SHA-256 tidak cocok untuk {target_posix}: "
            f"aktual={actual_sha}, tercatat={expected_sha}"
        )
    return actual_sha


def muat_manifes(berkas_manifes: Path) -> dict[str, Any]:
    with open(berkas_manifes, "r", encoding="utf-8") as f:
        return json.load(f)


def muat_d1(cfg: dict[str, Any], root: str | Path = ".") -> DatasetD1:
    """Memuat features.csv D1 beserta verifikasi SHA-256 dan pemeriksaan non-finite."""
    root_path = Path(root)
    ds_cfg = cfg["dataset"]

    berkas_fitur = root_path / ds_cfg["berkas_fitur"]
    berkas_checksum = root_path / ds_cfg["berkas_checksum"]
    sha_fitur = verifikasi_checksum(berkas_fitur, berkas_checksum)

    kolom_non_fitur = set(ds_cfg["kolom_non_fitur"])
    kolom_target = ds_cfg["kolom_target"]
    kolom_kelompok = ds_cfg["kolom_kelompok"]

    with open(berkas_fitur, "r", newline="", encoding="utf-8") as f:
        reader = csv.DictReader(f)
        fieldnames = reader.fieldnames or []
        rows = list(reader)

    feature_names = [c for c in fieldnames if c not in kolom_non_fitur]
    if len(feature_names) != 432:
        raise ValueError(f"Jumlah fitur D1 seharusnya 432, terbaca {len(feature_names)}")

    raw_labels = [r[kolom_target] for r in rows]
    # Urutan label konsisten dan deterministik (air di indeks 0, lalu abjad)
    unique_labels = sorted(set(raw_labels), key=lambda s: ("" if s == "air" else s))
    label_to_idx = {lbl: idx for idx, lbl in enumerate(unique_labels)}

    X = np.empty((len(rows), len(feature_names)), dtype=np.float64)
    y = np.empty(len(rows), dtype=np.int64)
    groups = []
    exp_ids = np.empty(len(rows), dtype=np.int64)

    for i, r in enumerate(rows):
        for j, col in enumerate(feature_names):
            val = float(r[col])
            if not np.isfinite(val):
                raise ValueError(f"Nilai non-finite pada baris={i}, kolom={col}: {r[col]}")
            X[i, j] = val
        y[i] = label_to_idx[r[kolom_target]]
        groups.append(r[kolom_kelompok])
        exp_ids[i] = int(r["exp"])

    return DatasetD1(
        X=X,
        y=y,
        groups=np.array(groups, dtype=object),
        exp_ids=exp_ids,
        feature_names=feature_names,
        label_names=unique_labels,
        sha256_fitur=sha_fitur,
    )

