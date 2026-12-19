//! Lush Algorithmic Stereo Reverb (Schroeder/Freeverb + Pre-Delay + Octave Shimmer).

use crate::math::{flush_denormal, sanitize_sample};

const NUM_COMBS: usize = 8;
const NUM_ALLPASS: usize = 4;
const COMB_LENGTHS_44K: [usize; NUM_COMBS] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_LENGTHS_44K: [usize; NUM_ALLPASS] = [556, 441, 341, 225];
const STEREO_SPREAD_44K: usize = 23;
const MAX_PRE_DELAY: usize = 4800; // 100 ms at 48 kHz
const SHIMMER_BUF_LEN: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StereoReverbParams {
    /// Decay/room size `[0.05, 0.96]`.
    pub room_size: f32,
    /// High-frequency damping `[0.0, 0.95]`.
    pub damping: f32,
    /// Pre-delay in milliseconds `[0.0, 100.0]`.
    pub pre_delay_ms: f32,
    /// Stereo width `[0.0, 1.0]`.
    pub width: f32,
    /// Octave-up shimmer feedback mix `[0.0, 0.6]`.
    pub shimmer: f32,
    /// Wet/dry mix `[0.0, 1.0]`.
    pub mix: f32,
}

impl Default for StereoReverbParams {
    fn default() -> Self {
        Self {
            room_size: 0.72,
            damping: 0.42,
            pre_delay_ms: 14.0,
            width: 0.85,
            shimmer: 0.0,
            mix: 0.28,
        }
    }
}

#[derive(Clone, Debug)]
struct CombFilter {
    buf: Vec<f32>,
    idx: usize,
    filter_store: f32,
}

impl CombFilter {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            idx: 0,
            filter_store: 0.0,
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
        self.filter_store = 0.0;
    }

    #[inline(always)]
    fn process(&mut self, input: f32, feedback: f32, damp1: f32, damp2: f32) -> f32 {
        let output = self.buf[self.idx];
        self.filter_store = flush_denormal(output * damp2 + self.filter_store * damp1);
        self.buf[self.idx] = flush_denormal(input + self.filter_store * feedback);
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        output
    }
}

#[derive(Clone, Debug)]
struct AllpassFilter {
    buf: Vec<f32>,
    idx: usize,
}

impl AllpassFilter {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            idx: 0,
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
    }

    #[inline(always)]
    fn process(&mut self, input: f32) -> f32 {
        let buf_out = self.buf[self.idx];
        let output = -input + buf_out;
        self.buf[self.idx] = flush_denormal(input + buf_out * 0.5);
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        output
    }
}

/// Zero-runtime-allocation algorithmic stereo reverb with optional octave-up shimmer.
#[derive(Clone, Debug)]
pub struct StereoReverb {
    sample_rate: f32,
    params: StereoReverbParams,
    pre_delay_buf: Vec<f32>,
    pre_delay_pos: usize,
    combs_l: Vec<CombFilter>,
    combs_r: Vec<CombFilter>,
    allpass_l: Vec<AllpassFilter>,
    allpass_r: Vec<AllpassFilter>,
    shimmer_buf: Vec<f32>,
    shimmer_write: usize,
    shimmer_phase: f32,
    shimmer_prev_l: f32,
    shimmer_prev_r: f32,
}

impl StereoReverb {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let scale = (sr / 44_100.0).clamp(0.25, 4.0);
        let spread = ((STEREO_SPREAD_44K as f32) * scale).round() as usize;

        let mut combs_l = Vec::with_capacity(NUM_COMBS);
        let mut combs_r = Vec::with_capacity(NUM_COMBS);
        for &len in &COMB_LENGTHS_44K {
            let l = ((len as f32) * scale).round() as usize;
            combs_l.push(CombFilter::new(l));
            combs_r.push(CombFilter::new(l + spread));
        }

        let mut allpass_l = Vec::with_capacity(NUM_ALLPASS);
        let mut allpass_r = Vec::with_capacity(NUM_ALLPASS);
        for &len in &ALLPASS_LENGTHS_44K {
            let l = ((len as f32) * scale).round() as usize;
            allpass_l.push(AllpassFilter::new(l));
            allpass_r.push(AllpassFilter::new(l + spread));
        }

        Self {
            sample_rate: sr,
            params: StereoReverbParams::default(),
            pre_delay_buf: vec![0.0; MAX_PRE_DELAY],
            pre_delay_pos: 0,
            combs_l,
            combs_r,
            allpass_l,
            allpass_r,
            shimmer_buf: vec![0.0; SHIMMER_BUF_LEN],
            shimmer_write: 0,
            shimmer_phase: 0.0,
            shimmer_prev_l: 0.0,
            shimmer_prev_r: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        if (self.sample_rate - sample_rate).abs() > 1.0 {
            let params = self.params;
            *self = Self::new(sample_rate);
            self.params = params;
        }
    }

    pub fn params(&self) -> &StereoReverbParams {
        &self.params
    }

    pub fn set_params(&mut self, params: StereoReverbParams) {
        self.params = params;
    }

    pub fn reset(&mut self) {
        self.pre_delay_buf.fill(0.0);
        self.pre_delay_pos = 0;
        for c in &mut self.combs_l {
            c.reset();
        }
        for c in &mut self.combs_r {
            c.reset();
        }
        for a in &mut self.allpass_l {
            a.reset();
        }
        for a in &mut self.allpass_r {
            a.reset();
        }
        self.shimmer_buf.fill(0.0);
        self.shimmer_write = 0;
        self.shimmer_phase = 0.0;
        self.shimmer_prev_l = 0.0;
        self.shimmer_prev_r = 0.0;
    }

    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        let mix = self.params.mix.clamp(0.0, 1.0);
        let dry = 1.0 - mix * 0.5;
        let wet_scale = mix * 0.032; // Scaled for 8 summed comb filters

        let room = 0.70 + self.params.room_size.clamp(0.0, 1.0) * 0.27;
        let damp1 = self.params.damping.clamp(0.0, 0.95) * 0.45;
        let damp2 = 1.0 - damp1;
        let width = self.params.width.clamp(0.0, 1.0);
        let wet1 = 0.5 * (1.0 + width);
        let wet2 = 0.5 * (1.0 - width);
        let shimmer_amt = self.params.shimmer.clamp(0.0, 0.65);

        let pre_samples = ((self.params.pre_delay_ms.clamp(0.0, 100.0) * 0.001) * self.sample_rate)
            .round() as usize;
        let pre_samples = pre_samples.min(MAX_PRE_DELAY - 1);

        for i in 0..len {
            let in_l = left[i];
            let in_r = right[i];
            let mono_in = (in_l + in_r) * 0.5;

            // Pre-delay ring
            let read_pos = (self.pre_delay_pos + MAX_PRE_DELAY - pre_samples) % MAX_PRE_DELAY;
            let pre_out = self.pre_delay_buf[read_pos];
            self.pre_delay_buf[self.pre_delay_pos] = mono_in;
            self.pre_delay_pos = (self.pre_delay_pos + 1) % MAX_PRE_DELAY;

            // Optional octave-up grain pitch shifter injected gently into reverb tank
            let tank_in = if shimmer_amt > 0.005 {
                let tank_fb = (self.shimmer_prev_l + self.shimmer_prev_r) * 0.5;
                self.shimmer_buf[self.shimmer_write] = flush_denormal(pre_out + tank_fb * 0.25);

                // Dual-tap granular octave-up reader (2x speed relative to write head)
                let p1 = self.shimmer_phase;
                let p2 = (p1 + 0.5).fract();
                let w1 = 1.0 - (2.0 * p1 - 1.0).abs();
                let w2 = 1.0 - (2.0 * p2 - 1.0).abs();

                let off1 = (p1 * (SHIMMER_BUF_LEN as f32 * 0.5)) as usize;
                let off2 = (p2 * (SHIMMER_BUF_LEN as f32 * 0.5)) as usize;
                let idx1 = (self.shimmer_write + SHIMMER_BUF_LEN - off1) % SHIMMER_BUF_LEN;
                let idx2 = (self.shimmer_write + SHIMMER_BUF_LEN - off2) % SHIMMER_BUF_LEN;
                let oct = self.shimmer_buf[idx1] * w1 + self.shimmer_buf[idx2] * w2;

                self.shimmer_write = (self.shimmer_write + 1) % SHIMMER_BUF_LEN;
                self.shimmer_phase =
                    (self.shimmer_phase + 1.0 / (SHIMMER_BUF_LEN as f32 * 0.5)).fract();
                pre_out + oct * shimmer_amt
            } else {
                pre_out
            };

            let mut out_l = 0.0_f32;
            let mut out_r = 0.0_f32;
            for c in 0..NUM_COMBS {
                out_l += self.combs_l[c].process(tank_in, room, damp1, damp2);
                out_r += self.combs_r[c].process(tank_in, room, damp1, damp2);
            }
            for a in 0..NUM_ALLPASS {
                out_l = self.allpass_l[a].process(out_l);
                out_r = self.allpass_r[a].process(out_r);
            }

            self.shimmer_prev_l = flush_denormal(out_l * 0.015);
            self.shimmer_prev_r = flush_denormal(out_r * 0.015);

            let wet_l = (out_l * wet1 + out_r * wet2) * wet_scale;
            let wet_r = (out_r * wet1 + out_l * wet2) * wet_scale;

            left[i] = sanitize_sample(flush_denormal(in_l * dry + wet_l));
            right[i] = sanitize_sample(flush_denormal(in_r * dry + wet_r));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverb_produces_decaying_stereo_tail_and_silence_for_silence() {
        let mut rev = StereoReverb::new(48_000.0);
        let mut sil_l = [0.0_f32; 512];
        let mut sil_r = [0.0_f32; 512];
        rev.process_block(&mut sil_l, &mut sil_r);
        assert!(sil_l.iter().all(|&s| s == 0.0));

        // Feed impulse + shimmer
        let p = StereoReverbParams {
            shimmer: 0.35,
            mix: 0.6,
            ..Default::default()
        };
        rev.set_params(p);

        let mut l = vec![0.0_f32; 4800];
        let mut r = vec![0.0_f32; 4800];
        l[0] = 1.0;
        r[0] = 1.0;
        rev.process_block(&mut l, &mut r);

        let tail_energy: f32 = l[1000..].iter().map(|s| s * s).sum();
        assert!(tail_energy > 1e-4, "reverb tail too weak: {tail_energy}");
        assert!(l.iter().chain(r.iter()).all(|s| s.is_finite()));
    }
}
