//! Inferensi model D1 (Tugas P1) terkuantisasi `int8` tanpa heap dan tanpa modul jaringan.

use super::d1_model::{
    D1_BIAS, D1_BOBOT_Q, D1_BOBOT_SKALA, D1_FITUR_RERATA, D1_FITUR_SKALA, D1_JUMLAH_FITUR,
    D1_JUMLAH_KELAS, D1_LABEL_KELAS,
};
use super::mathx::exp_nonpositive_f32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum D1Error {
    NonFiniteInput,
    InvalidModelScale,
}

#[derive(Debug, Clone, Copy)]
pub struct D1Keluaran {
    pub class_idx: usize,
    pub label: &'static str,
    pub score: f32,
    pub probs: [f32; D1_JUMLAH_KELAS],
}

/// Menjalankan inferensi Logistic Regression terkuantisasi `int8` pada 32 fitur terpilih D1.
/// Murni `core`, tanpa alokasi heap, dan terpisah penuh dari modul jaringan (§7.2).
pub fn inferensi_d1(masukan: &[f32; D1_JUMLAH_FITUR]) -> Result<D1Keluaran, D1Error> {
    if !D1_BOBOT_SKALA.is_finite() || D1_BOBOT_SKALA <= 0.0 {
        return Err(D1Error::InvalidModelScale);
    }

    let mut x_norm = [0.0_f32; D1_JUMLAH_FITUR];
    for j in 0..D1_JUMLAH_FITUR {
        let x = masukan[j];
        let s = D1_FITUR_SKALA[j];
        if !x.is_finite() || !s.is_finite() || s == 0.0 {
            return Err(D1Error::NonFiniteInput);
        }
        x_norm[j] = (x - D1_FITUR_RERATA[j]) / s;
    }

    let mut logits = [0.0_f32; D1_JUMLAH_KELAS];
    let mut max_logit = f32::NEG_INFINITY;

    for c in 0..D1_JUMLAH_KELAS {
        let mut acc = D1_BIAS[c];
        let row_q = &D1_BOBOT_Q[c];
        for j in 0..D1_JUMLAH_FITUR {
            let w_deq = (row_q[j] as f32) * D1_BOBOT_SKALA;
            acc += w_deq * x_norm[j];
        }
        logits[c] = acc;
        if acc > max_logit {
            max_logit = acc;
        }
    }

    let mut probs = [0.0_f32; D1_JUMLAH_KELAS];
    let mut sum_exp = 0.0_f32;
    for c in 0..D1_JUMLAH_KELAS {
        let e = exp_nonpositive_f32(logits[c] - max_logit);
        probs[c] = e;
        sum_exp += e;
    }

    let inv_sum = if sum_exp > 0.0 { 1.0 / sum_exp } else { 0.0 };
    let mut best_idx = 0usize;
    let mut best_prob = -1.0_f32;
    for c in 0..D1_JUMLAH_KELAS {
        probs[c] *= inv_sum;
        if probs[c] > best_prob {
            best_prob = probs[c];
            best_idx = c;
        }
    }

    Ok(D1Keluaran {
        class_idx: best_idx,
        label: D1_LABEL_KELAS[best_idx],
        score: best_prob,
        probs,
    })
}

