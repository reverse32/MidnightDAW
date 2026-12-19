//! Cubic Hermite (Catmull-Rom) 4-point interpolating resampler for pitch-shifting and WAV rate conversion.

/// Evaluate 4-point Catmull-Rom cubic Hermite interpolation at fractional offset `t` in `[0.0, 1.0)`.
#[inline(always)]
pub fn cubic_hermite(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + c0
}

/// Read an interpolated sample from a mono slice at fractional `pos` (clamped at edges).
#[inline]
pub fn read_cubic_slice(samples: &[f32], pos: f64) -> f32 {
    if samples.is_empty() || !pos.is_finite() || pos < 0.0 {
        return 0.0;
    }
    let idx = pos.floor() as usize;
    if idx >= samples.len() {
        return 0.0;
    }
    let frac = (pos - idx as f64) as f32;
    let last = samples.len() - 1;
    let y0 = samples[idx.saturating_sub(1)];
    let y1 = samples[idx];
    let y2 = samples[(idx + 1).min(last)];
    let y3 = samples[(idx + 2).min(last)];
    cubic_hermite(y0, y1, y2, y3, frac)
}

/// Read an interpolated sample from a compact `i16` slice (converted to `[-1.0, 1.0]` on the fly).
/// Saves 50% RAM on 8GB machines when storing audio clips!
#[inline]
pub fn read_cubic_i16(samples: &[i16], pos: f64) -> f32 {
    const INV_32768: f32 = 1.0 / 32768.0;
    if samples.is_empty() || !pos.is_finite() || pos < 0.0 {
        return 0.0;
    }
    let idx = pos.floor() as usize;
    if idx >= samples.len() {
        return 0.0;
    }
    let frac = (pos - idx as f64) as f32;
    let last = samples.len() - 1;
    let y0 = samples[idx.saturating_sub(1)] as f32 * INV_32768;
    let y1 = samples[idx] as f32 * INV_32768;
    let y2 = samples[(idx + 1).min(last)] as f32 * INV_32768;
    let y3 = samples[(idx + 2).min(last)] as f32 * INV_32768;
    cubic_hermite(y0, y1, y2, y3, frac)
}

/// Offline mono resampler used when importing WAV files with mismatched sample rates.
pub fn resample_mono(input: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    if input.is_empty() || src_rate == 0 || dst_rate == 0 {
        return Vec::new();
    }
    if src_rate == dst_rate {
        return input.to_vec();
    }
    let ratio = src_rate as f64 / dst_rate as f64;
    let out_len = ((input.len() as f64) / ratio).ceil().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        out.push(read_cubic_slice(input, i as f64 * ratio));
    }
    out
}

#[cfg(test)]
mod tests {
    use core::f32::consts::TAU;

    use super::*;

    #[test]
    fn resample_preserves_sine_frequency() {
        let src_sr = 44_100;
        let dst_sr = 48_000;
        let freq = 440.0_f32;
        let src: Vec<f32> = (0..src_sr)
            .map(|i| (TAU * freq * i as f32 / src_sr as f32).sin())
            .collect();
        let dst = resample_mono(&src, src_sr, dst_sr);
        assert!((dst.len() as isize - dst_sr as isize).abs() <= 2);

        // Compare middle region against reference 48kHz 440Hz sine
        let mut max_err = 0.0_f32;
        for (i, &s) in dst.iter().enumerate().take(40_000).skip(1000) {
            let expected = (TAU * freq * i as f32 / dst_sr as f32).sin();
            max_err = max_err.max((s - expected).abs());
        }
        assert!(max_err < 0.002, "max interpolation error={max_err}");
    }
}
