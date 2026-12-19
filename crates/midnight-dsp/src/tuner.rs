//! Pure-Rust zero-allocation YIN Chromatic Tuner (CMNDF + parabolic interpolation).

/// Snapshot of real-time pitch detection for the Audio Lab Chromatic Tuner.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TunerReading {
    pub detected: bool,
    pub freq_hz: f32,
    pub midi_note: u8,
    pub cents: f32,
    pub confidence: f32,
}

impl Default for TunerReading {
    fn default() -> Self {
        Self {
            detected: false,
            freq_hz: 0.0,
            midi_note: 69,
            cents: 0.0,
            confidence: 0.0,
        }
    }
}

/// Zero-runtime-allocation YIN pitch detector supporting `[45 Hz .. 1500 Hz]`.
#[derive(Clone, Debug)]
pub struct PitchDetector {
    half_win: usize,
    diff: Vec<f32>,
}

impl PitchDetector {
    pub fn new() -> Self {
        Self {
            half_win: 1024,
            diff: vec![0.0; 1024],
        }
    }

    /// Analyze a contiguous slice of `>= 2048` mono samples without allocating heap memory.
    pub fn analyze(&mut self, samples: &[f32], sample_rate: f32) -> TunerReading {
        let w = self.half_win;
        if samples.len() < w * 2 {
            return TunerReading::default();
        }
        let sr = sample_rate.max(8_000.0);

        // RMS gate (~-45 dBFS) so silence/room noise stays undetected.
        let mut sum_sq = 0.0_f32;
        for &s in &samples[..w * 2] {
            sum_sq += s * s;
        }
        let rms = (sum_sq / (w * 2) as f32).sqrt();
        if rms < 0.0056 || !rms.is_finite() {
            return TunerReading::default();
        }

        let tau_min = ((sr / 1500.0).floor() as usize).clamp(12, w - 4);
        let tau_max = ((sr / 45.0).ceil() as usize).clamp(tau_min + 2, w - 2);

        self.diff[0] = 1.0;
        let mut running_sum = 0.0_f32;
        for tau in 1..=tau_max + 1 {
            let mut d = 0.0_f32;
            for j in 0..w {
                let delta = samples[j] - samples[j + tau];
                d += delta * delta;
            }
            running_sum += d;
            self.diff[tau] = if running_sum > 1.0e-12 {
                d * (tau as f32) / running_sum
            } else {
                1.0
            };
        }

        // Find first dip below YIN threshold (0.15) and walk to its local minimum.
        let mut chosen_tau = None;
        let mut tau = tau_min;
        while tau <= tau_max {
            if self.diff[tau] < 0.15 {
                while tau < tau_max && self.diff[tau + 1] < self.diff[tau] {
                    tau += 1;
                }
                chosen_tau = Some(tau);
                break;
            }
            tau += 1;
        }

        // Fallback to global minimum if moderately periodic (< 0.32).
        if chosen_tau.is_none() {
            let mut best_tau = tau_min;
            let mut best_val = self.diff[tau_min];
            for (t, &val) in self.diff.iter().enumerate().take(tau_max + 1).skip(tau_min) {
                if val < best_val {
                    best_val = val;
                    best_tau = t;
                }
            }
            if best_val < 0.32 {
                chosen_tau = Some(best_tau);
            }
        }

        let Some(t0) = chosen_tau else {
            return TunerReading::default();
        };

        let confidence = (1.0 - self.diff[t0]).clamp(0.0, 1.0);

        // Parabolic sub-sample refinement around `t0`.
        let s0 = self.diff[t0.saturating_sub(1)];
        let s1 = self.diff[t0];
        let s2 = self.diff[(t0 + 1).min(tau_max + 1)];
        let denom = 2.0 * (2.0 * s1 - s2 - s0);
        let shift = if denom.abs() > 1.0e-9 {
            ((s2 - s0) / denom).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let refined_tau = (t0 as f32 + shift).max(1.0);
        let freq_hz = sr / refined_tau;
        if !(40.0..=1600.0).contains(&freq_hz) {
            return TunerReading::default();
        }

        let midi_f = 69.0 + 12.0 * (freq_hz / 440.0).log2();
        let midi_note = midi_f.round().clamp(0.0, 127.0) as u8;
        let cents = ((midi_f - midi_note as f32) * 100.0).clamp(-50.0, 50.0);

        TunerReading {
            detected: true,
            freq_hz,
            midi_note,
            cents,
            confidence,
        }
    }
}

impl Default for PitchDetector {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use core::f32::consts::TAU;

    use super::*;

    #[test]
    fn tuner_detects_a440_e2_and_silence() {
        let sr = 48_000.0;
        let mut det = PitchDetector::new();

        let sil = [0.0_f32; 2048];
        assert!(!det.analyze(&sil, sr).detected);

        let a4: Vec<f32> = (0..2048)
            .map(|i| 0.5 * (TAU * 440.0 * i as f32 / sr).sin())
            .collect();
        let r_a4 = det.analyze(&a4, sr);
        assert!(r_a4.detected);
        assert_eq!(r_a4.midi_note, 69);
        assert!(r_a4.cents.abs() < 1.5, "A4 cents={}", r_a4.cents);

        let e2: Vec<f32> = (0..2048)
            .map(|i| 0.5 * (TAU * 82.4069 * i as f32 / sr).sin())
            .collect();
        let r_e2 = det.analyze(&e2, sr);
        assert!(r_e2.detected);
        assert_eq!(r_e2.midi_note, 40);
        assert!(r_e2.cents.abs() < 2.0, "E2 cents={}", r_e2.cents);
    }
}
