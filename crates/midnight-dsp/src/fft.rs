//! Pure-Rust Radix-2 Cooley-Tukey FFT with pre-allocated scratch buffers (zero runtime allocs).

use core::f32::consts::TAU;

use crate::math::{linear_to_db, DB_FLOOR};

/// In-place Radix-2 FFT spectrum analyzer with precomputed Hann window and twiddle tables.
#[derive(Clone, Debug)]
pub struct FftAnalyzer {
    size: usize,
    window: Vec<f32>,
    window_norm: f32,
    bit_rev: Vec<usize>,
    twiddle_re: Vec<f32>,
    twiddle_im: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl FftAnalyzer {
    /// Allocate an analyzer for `size` (rounded/clamped to power of two in `[512, 2048]`).
    pub fn new(requested_size: usize) -> Self {
        let size = requested_size
            .clamp(512, 2048)
            .next_power_of_two()
            .min(2048);
        let log2_n = size.trailing_zeros() as usize;

        let mut window = Vec::with_capacity(size);
        let mut win_sum = 0.0_f32;
        for i in 0..size {
            let w = 0.5 * (1.0 - (TAU * i as f32 / size as f32).cos());
            window.push(w);
            win_sum += w;
        }
        let window_norm = if win_sum > 0.0 { 2.0 / win_sum } else { 1.0 };

        let mut bit_rev = Vec::with_capacity(size);
        for i in 0..size {
            let rev = i.reverse_bits() >> (usize::BITS as usize - log2_n);
            bit_rev.push(rev);
        }

        let half = size / 2;
        let mut twiddle_re = Vec::with_capacity(half);
        let mut twiddle_im = Vec::with_capacity(half);
        for k in 0..half {
            let angle = -TAU * (k as f32) / (size as f32);
            twiddle_re.push(angle.cos());
            twiddle_im.push(angle.sin());
        }

        Self {
            size,
            window,
            window_norm,
            bit_rev,
            twiddle_re,
            twiddle_im,
            re: vec![0.0; size],
            im: vec![0.0; size],
        }
    }

    pub fn size(&self) -> usize {
        self.size
    }

    /// Run windowed FFT over `samples` (zero-padded or truncated to `self.size`),
    /// writing magnitude in dBFS into `out_bins[0..size/2]` without heap allocation.
    pub fn analyze_magnitudes_db(&mut self, samples: &[f32], out_bins: &mut [f32]) {
        let n = self.size;
        let half = n / 2;
        let count = samples.len().min(n);

        // Permute + window directly into bit-reversed slots.
        for i in 0..n {
            let s = if i < count { samples[i] } else { 0.0 };
            let windowed = if s.is_finite() {
                s * self.window[i]
            } else {
                0.0
            };
            let dst = self.bit_rev[i];
            self.re[dst] = windowed;
            self.im[dst] = 0.0;
        }

        // Iterative Cooley-Tukey butterfly stages.
        let mut len = 2;
        while len <= n {
            let half_len = len / 2;
            let step = n / len;
            let mut start = 0;
            while start < n {
                for j in 0..half_len {
                    let tw_idx = j * step;
                    let wr = self.twiddle_re[tw_idx];
                    let wi = self.twiddle_im[tw_idx];

                    let even = start + j;
                    let odd = even + half_len;

                    let or = self.re[odd];
                    let oi = self.im[odd];

                    let tr = wr * or - wi * oi;
                    let ti = wr * oi + wi * or;

                    let er = self.re[even];
                    let ei = self.im[even];

                    self.re[even] = er + tr;
                    self.im[even] = ei + ti;
                    self.re[odd] = er - tr;
                    self.im[odd] = ei - ti;
                }
                start += len;
            }
            len <<= 1;
        }

        let out_len = out_bins.len().min(half);
        for (k, slot) in out_bins[..out_len].iter_mut().enumerate() {
            let mag = (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt() * self.window_norm;
            *slot = linear_to_db(mag);
        }
    }

    /// Compute logarithmically spaced spectrum analyzer bars (20 Hz .. 20 kHz) into `out_bars_db`.
    /// Allocates zero heap memory.
    pub fn compute_spectrum_bars(
        &mut self,
        samples: &[f32],
        sample_rate: f32,
        out_bars_db: &mut [f32],
    ) {
        if out_bars_db.is_empty() {
            return;
        }
        let n = self.size;
        let half = n / 2;
        // Analyze into temporary stack array (max half = 1024).
        let mut bins_db = [DB_FLOOR; 1024];
        self.analyze_magnitudes_db(samples, &mut bins_db[..half]);

        let sr = sample_rate.max(8_000.0);
        let nyquist = (sr * 0.5).min(20_000.0);
        let f_min = 20.0_f32;
        let f_max = nyquist.max(f_min * 2.0);
        let num_bars = out_bars_db.len();
        let bin_hz = sr / n as f32;

        for (i, bar) in out_bars_db.iter_mut().enumerate() {
            let t0 = i as f32 / num_bars as f32;
            let t1 = (i + 1) as f32 / num_bars as f32;
            let f0 = f_min * (f_max / f_min).powf(t0);
            let f1 = f_min * (f_max / f_min).powf(t1);

            let b0 = ((f0 / bin_hz).floor() as usize).clamp(1, half - 1);
            let b1 = ((f1 / bin_hz).ceil() as usize).clamp(b0, half - 1);

            let mut peak = DB_FLOOR;
            for &db in &bins_db[b0..=b1] {
                if db > peak {
                    peak = db;
                }
            }
            *bar = peak;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_detects_1khz_sine_peak() {
        let sr = 48_000.0;
        let mut fft = FftAnalyzer::new(1024);
        let signal: Vec<f32> = (0..1024)
            .map(|i| (TAU * 1000.0 * i as f32 / sr).sin())
            .collect();
        let mut bins = [DB_FLOOR; 512];
        fft.analyze_magnitudes_db(&signal, &mut bins);

        let (peak_idx, peak_db) = bins
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap();
        let expected_bin = (1000.0 * 1024.0 / sr).round() as usize;
        assert!((peak_idx as isize - expected_bin as isize).abs() <= 1);
        assert!(*peak_db > -2.0, "expected near 0 dBFS, got {peak_db}");
    }

    #[test]
    fn fft_silence_stays_at_floor() {
        let mut fft = FftAnalyzer::new(1024);
        let silence = [0.0_f32; 1024];
        let mut bars = [0.0_f32; 32];
        fft.compute_spectrum_bars(&silence, 48_000.0, &mut bars);
        assert!(bars.iter().all(|&b| (b - DB_FLOOR).abs() < 1e-4));
    }
}
