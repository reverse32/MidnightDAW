//! Tempo-Synced Ping-Pong Tape Delay with smooth delay-time interpolation and feedback filtering.

use crate::filter::Biquad;
use crate::math::{flush_denormal, sanitize_sample, soft_clip_tanh, SmoothedParam};

const MAX_DELAY_SAMPLES: usize = 96_000; // 2.0 seconds at 48 kHz

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DelaySyncMode {
    FreeMs,
    Sixteenth,
    Eighth,
    #[default]
    DottedEighth,
    Quarter,
    DottedQuarter,
    Half,
}

impl DelaySyncMode {
    pub const ALL: [Self; 7] = [
        Self::FreeMs,
        Self::Sixteenth,
        Self::Eighth,
        Self::DottedEighth,
        Self::Quarter,
        Self::DottedQuarter,
        Self::Half,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::FreeMs => "Free (ms)",
            Self::Sixteenth => "1/16",
            Self::Eighth => "1/8",
            Self::DottedEighth => "1/8.",
            Self::Quarter => "1/4",
            Self::DottedQuarter => "1/4.",
            Self::Half => "1/2",
        }
    }

    pub fn beat_multiplier(self) -> f32 {
        match self {
            Self::FreeMs => 1.0,
            Self::Sixteenth => 0.25,
            Self::Eighth => 0.5,
            Self::DottedEighth => 0.75,
            Self::Quarter => 1.0,
            Self::DottedQuarter => 1.5,
            Self::Half => 2.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PingPongDelayParams {
    pub sync: DelaySyncMode,
    pub delay_ms: f32,
    pub feedback: f32,
    pub ping_pong: bool,
    pub tone_lp_hz: f32,
    pub tone_hp_hz: f32,
    pub mix: f32,
}

impl Default for PingPongDelayParams {
    fn default() -> Self {
        Self {
            sync: DelaySyncMode::DottedEighth,
            delay_ms: 375.0,
            feedback: 0.42,
            ping_pong: true,
            tone_lp_hz: 4500.0,
            tone_hp_hz: 140.0,
            mix: 0.25,
        }
    }
}

/// Zero-runtime-allocation tempo-synced stereo ping-pong tape delay.
#[derive(Clone, Debug)]
pub struct PingPongDelay {
    sample_rate: f32,
    bpm: f32,
    params: PingPongDelayParams,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write_pos: usize,
    delay_smooth: SmoothedParam,
    lp_l: Biquad,
    lp_r: Biquad,
    hp_l: Biquad,
    hp_r: Biquad,
}

impl PingPongDelay {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let params = PingPongDelayParams::default();
        let mut d = Self {
            sample_rate: sr,
            bpm: 120.0,
            params,
            buf_l: vec![0.0; MAX_DELAY_SAMPLES],
            buf_r: vec![0.0; MAX_DELAY_SAMPLES],
            write_pos: 0,
            delay_smooth: SmoothedParam::new(sr * 0.375, 45.0, sr),
            lp_l: Biquad::bypass(),
            lp_r: Biquad::bypass(),
            hp_l: Biquad::bypass(),
            hp_r: Biquad::bypass(),
        };
        d.update_targets();
        d.delay_smooth.reset(d.delay_smooth.target());
        d
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8_000.0);
        self.delay_smooth.set_time(45.0, self.sample_rate);
        self.update_targets();
    }

    pub fn set_bpm(&mut self, bpm: f32) {
        let clamped = bpm.clamp(30.0, 300.0);
        if (self.bpm - clamped).abs() > 0.01 {
            self.bpm = clamped;
            self.update_targets();
        }
    }

    pub fn params(&self) -> &PingPongDelayParams {
        &self.params
    }

    pub fn set_params(&mut self, params: PingPongDelayParams) {
        self.params = params;
        self.update_targets();
    }

    pub fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.write_pos = 0;
        self.lp_l.reset();
        self.lp_r.reset();
        self.hp_l.reset();
        self.hp_r.reset();
        self.delay_smooth.reset(self.delay_smooth.target());
    }

    fn update_targets(&mut self) {
        let sr = self.sample_rate;
        let delay_s = match self.params.sync {
            DelaySyncMode::FreeMs => self.params.delay_ms.clamp(10.0, 1950.0) * 0.001,
            mode => (60.0 / self.bpm.max(30.0)) * mode.beat_multiplier(),
        };
        let target_samples = (delay_s * sr).clamp(8.0, (MAX_DELAY_SAMPLES - 4) as f32);
        self.delay_smooth.set_target(target_samples);

        let lp_f = self.params.tone_lp_hz.clamp(400.0, sr * 0.45);
        let hp_f = self.params.tone_hp_hz.clamp(20.0, 2000.0);
        self.lp_l.set_low_pass(lp_f, 0.707, sr);
        self.lp_r.set_low_pass(lp_f, 0.707, sr);
        self.hp_l.set_high_pass(hp_f, 0.707, sr);
        self.hp_r.set_high_pass(hp_f, 0.707, sr);
    }

    #[inline(always)]
    fn read_linear(buf: &[f32], write_pos: usize, delay_samples: f32) -> f32 {
        let d_int = delay_samples.floor() as usize;
        let frac = delay_samples - d_int as f32;
        let idx0 = (write_pos + MAX_DELAY_SAMPLES - d_int) % MAX_DELAY_SAMPLES;
        let idx1 = (idx0 + MAX_DELAY_SAMPLES - 1) % MAX_DELAY_SAMPLES;
        buf[idx0] * (1.0 - frac) + buf[idx1] * frac
    }

    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        let fb = self.params.feedback.clamp(0.0, 0.94);
        let mix = self.params.mix.clamp(0.0, 1.0);
        let ping_pong = self.params.ping_pong;

        for i in 0..len {
            let delay_samples = self
                .delay_smooth
                .next_sample()
                .clamp(4.0, (MAX_DELAY_SAMPLES - 4) as f32);

            let del_l = Self::read_linear(&self.buf_l, self.write_pos, delay_samples);
            let del_r = Self::read_linear(&self.buf_r, self.write_pos, delay_samples);

            let filt_l = self.hp_l.process(self.lp_l.process(del_l));
            let filt_r = self.hp_r.process(self.lp_r.process(del_r));

            let in_l = left[i];
            let in_r = right[i];

            let (next_l, next_r) = if ping_pong {
                let mono_in = (in_l + in_r) * 0.5;
                (
                    soft_clip_tanh(mono_in + filt_r * fb),
                    soft_clip_tanh(filt_l * fb),
                )
            } else {
                (
                    soft_clip_tanh(in_l + filt_l * fb),
                    soft_clip_tanh(in_r + filt_r * fb),
                )
            };

            self.buf_l[self.write_pos] = flush_denormal(next_l);
            self.buf_r[self.write_pos] = flush_denormal(next_r);
            self.write_pos = (self.write_pos + 1) % MAX_DELAY_SAMPLES;

            left[i] = sanitize_sample(in_l * (1.0 - mix * 0.5) + filt_l * mix);
            right[i] = sanitize_sample(in_r * (1.0 - mix * 0.5) + filt_r * mix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_pong_delay_echoes_across_channels() {
        let mut del = PingPongDelay::new(48_000.0);
        del.set_params(PingPongDelayParams {
            sync: DelaySyncMode::FreeMs,
            delay_ms: 20.0, // 960 samples
            feedback: 0.5,
            ping_pong: true,
            tone_lp_hz: 12_000.0,
            tone_hp_hz: 40.0,
            mix: 0.5,
        });
        del.reset();

        let mut l = vec![0.0_f32; 3000];
        let mut r = vec![0.0_f32; 3000];
        l[0] = 1.0;
        r[0] = 1.0;
        del.process_block(&mut l, &mut r);

        // First echo around sample 960 on Left, second echo around sample 1920 on Right
        let echo1_l = l[940..980].iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
        let echo2_r = r[1900..1950]
            .iter()
            .map(|s| s.abs())
            .fold(0.0_f32, f32::max);
        assert!(echo1_l > 0.15, "missing first echo on L: {echo1_l}");
        assert!(echo2_r > 0.05, "missing ping-pong echo on R: {echo2_r}");
    }
}
