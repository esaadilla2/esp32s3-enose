"""Pra-pemrosesan bebas kebocoran: seluruh statistik dihitung di lipatan latih saja."""

from __future__ import annotations

from dataclasses import dataclass

import numpy as np
from sklearn.feature_selection import SelectKBest, f_classif
from sklearn.preprocessing import StandardScaler


@dataclass
class FoldPreprocessor:
    """Penskalaan (StandardScaler) dan seleksi fitur opsional yang di-fit hanya pada sisi latih."""

    top_k: int
    scaler: StandardScaler
    selected_indices: np.ndarray

    @classmethod
    def fit_on_train(
        cls, X_train: np.ndarray, y_train: np.ndarray, top_k: int
    ) -> tuple["FoldPreprocessor", np.ndarray]:
        """Menghitung mean, std, dan peringkat fitur HANYA dari (X_train, y_train)."""
        n_features = X_train.shape[1]
        k = min(max(1, int(top_k)), n_features)

        scaler = StandardScaler()
        X_scaled = scaler.fit_transform(X_train)
        # Cegah pembagian nol jika ada fitur konstan pada lipatan latih
        scaler.scale_ = np.where(scaler.scale_ == 0.0, 1.0, scaler.scale_)
        X_scaled = (X_train - scaler.mean_) / scaler.scale_

        if k < n_features:
            selector = SelectKBest(score_func=f_classif, k=k)
            selector.fit(X_scaled, y_train)
            selected_indices = np.sort(selector.get_support(indices=True))
        else:
            selected_indices = np.arange(n_features, dtype=np.int64)

        prep = cls(top_k=k, scaler=scaler, selected_indices=selected_indices)
        return prep, X_scaled[:, selected_indices]

    def transform(self, X: np.ndarray) -> np.ndarray:
        """Menerapkan parameter lipatan latih ke data validasi/uji tanpa membaca statistiknya."""
        X_scaled = (X - self.scaler.mean_) / self.scaler.scale_
        return X_scaled[:, self.selected_indices]


def verify_no_leakage(X: np.ndarray, y: np.ndarray, train_idx: np.ndarray, test_idx: np.ndarray) -> None:
    """Uji unit (T-VAL-03): mengubah sisi uji tidak boleh mengubah parameter penskalaan sedikit pun."""
    prep_a, _ = FoldPreprocessor.fit_on_train(X[train_idx], y[train_idx], top_k=64)

    X_perturbed = X.copy()
    X_perturbed[test_idx] = X_perturbed[test_idx] * 1000.0 + 999.0
    prep_b, _ = FoldPreprocessor.fit_on_train(X_perturbed[train_idx], y[train_idx], top_k=64)

    if not np.allclose(prep_a.scaler.mean_, prep_b.scaler.mean_, rtol=0.0, atol=0.0):
        raise AssertionError("KEBOCORAN TERDETEKSI: mean_ berubah saat data uji diubah!")
    if not np.allclose(prep_a.scaler.scale_, prep_b.scaler.scale_, rtol=0.0, atol=0.0):
        raise AssertionError("KEBOCORAN TERDETEKSI: scale_ berubah saat data uji diubah!")
    if not np.array_equal(prep_a.selected_indices, prep_b.selected_indices):
        raise AssertionError("KEBOCORAN TERDETEKSI: fitur terpilih berubah saat data uji diubah!")

