//! Studio DSP Effects Suite: EQ, Compressor, Master Limiter, Reverb, Delay, Saturator, Chorus, Tape Lo-Fi, Phaser.

pub mod chorus;
pub mod compressor;
pub mod delay;
pub mod eq;
pub mod phaser;
pub mod reverb;
pub mod saturator;
pub mod tape_lofi;

pub use chorus::{StereoChorus, StereoChorusParams};
pub use compressor::{Compressor, CompressorParams, MasterLimiter, MasterLimiterParams};
pub use delay::{DelaySyncMode, PingPongDelay, PingPongDelayParams};
pub use eq::{EqBandKind, EqBandParams, ParametricEq, ParametricEqParams};
pub use phaser::{StereoPhaser, StereoPhaserParams};
pub use reverb::{StereoReverb, StereoReverbParams};
pub use saturator::{SaturationMode, Saturator, SaturatorParams};
pub use tape_lofi::{TapeLoFi, TapeLoFiParams};

/// Serializable effect parameters for track/bus/master FX racks.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum EffectParams {
    ParametricEq(ParametricEqParams),
    Compressor(CompressorParams),
    MasterLimiter(MasterLimiterParams),
    StereoReverb(StereoReverbParams),
    PingPongDelay(PingPongDelayParams),
    Saturator(SaturatorParams),
    StereoChorus(StereoChorusParams),
    TapeLoFi(TapeLoFiParams),
    StereoPhaser(StereoPhaserParams),
}

impl EffectParams {
    pub const fn kind_name(&self) -> &'static str {
        match self {
            Self::ParametricEq(_) => "Parametric EQ",
            Self::Compressor(_) => "Compressor",
            Self::MasterLimiter(_) => "Master Limiter",
            Self::StereoReverb(_) => "Stereo Reverb",
            Self::PingPongDelay(_) => "Ping-Pong Delay",
            Self::Saturator(_) => "Saturator",
            Self::StereoChorus(_) => "Stereo Chorus",
            Self::TapeLoFi(_) => "Tape Lo-Fi",
            Self::StereoPhaser(_) => "Phaser",
        }
    }
}

/// Serializable FX slot wrapper with `bypass` toggle.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EffectSlotParams {
    pub bypassed: bool,
    pub params: EffectParams,
}

impl EffectSlotParams {
    pub fn new(params: EffectParams) -> Self {
        Self {
            bypassed: false,
            params,
        }
    }
}

/// Live audio-thread FX processor instance.
#[derive(Clone, Debug)]
pub enum EffectUnit {
    ParametricEq(ParametricEq),
    Compressor(Compressor),
    MasterLimiter(MasterLimiter),
    StereoReverb(StereoReverb),
    PingPongDelay(PingPongDelay),
    Saturator(Saturator),
    StereoChorus(StereoChorus),
    TapeLoFi(TapeLoFi),
    StereoPhaser(StereoPhaser),
}

impl EffectUnit {
    pub fn from_params(params: &EffectParams, sample_rate: f32) -> Self {
        match params {
            EffectParams::ParametricEq(p) => {
                let mut e = ParametricEq::new(sample_rate);
                e.set_params(p.clone());
                Self::ParametricEq(e)
            }
            EffectParams::Compressor(p) => {
                let mut e = Compressor::new(sample_rate);
                e.set_params(*p);
                Self::Compressor(e)
            }
            EffectParams::MasterLimiter(p) => {
                let mut e = MasterLimiter::new(sample_rate);
                e.set_params(*p);
                Self::MasterLimiter(e)
            }
            EffectParams::StereoReverb(p) => {
                let mut e = StereoReverb::new(sample_rate);
                e.set_params(*p);
                Self::StereoReverb(e)
            }
            EffectParams::PingPongDelay(p) => {
                let mut e = PingPongDelay::new(sample_rate);
                e.set_params(*p);
                Self::PingPongDelay(e)
            }
            EffectParams::Saturator(p) => {
                let mut e = Saturator::new(sample_rate);
                e.set_params(*p);
                Self::Saturator(e)
            }
            EffectParams::StereoChorus(p) => {
                let mut e = StereoChorus::new(sample_rate);
                e.set_params(*p);
                Self::StereoChorus(e)
            }
            EffectParams::TapeLoFi(p) => {
                let mut e = TapeLoFi::new(sample_rate);
                e.set_params(*p);
                Self::TapeLoFi(e)
            }
            EffectParams::StereoPhaser(p) => {
                let mut e = StereoPhaser::new(sample_rate);
                e.set_params(*p);
                Self::StereoPhaser(e)
            }
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        match self {
            Self::ParametricEq(e) => e.set_sample_rate(sample_rate),
            Self::Compressor(e) => e.set_sample_rate(sample_rate),
            Self::MasterLimiter(e) => e.set_sample_rate(sample_rate),
            Self::StereoReverb(e) => e.set_sample_rate(sample_rate),
            Self::PingPongDelay(e) => e.set_sample_rate(sample_rate),
            Self::Saturator(e) => e.set_sample_rate(sample_rate),
            Self::StereoChorus(e) => e.set_sample_rate(sample_rate),
            Self::TapeLoFi(e) => e.set_sample_rate(sample_rate),
            Self::StereoPhaser(e) => e.set_sample_rate(sample_rate),
        }
    }

    pub fn set_bpm(&mut self, bpm: f32) {
        if let Self::PingPongDelay(d) = self {
            d.set_bpm(bpm);
        }
    }

    pub fn update_params(&mut self, params: &EffectParams) {
        self.update_params_with_sr(params, crate::DEFAULT_SAMPLE_RATE);
    }

    pub fn update_params_with_sr(&mut self, params: &EffectParams, sample_rate: f32) {
        match (self, params) {
            (Self::ParametricEq(e), EffectParams::ParametricEq(p)) => e.set_params(p.clone()),
            (Self::Compressor(e), EffectParams::Compressor(p)) => e.set_params(*p),
            (Self::MasterLimiter(e), EffectParams::MasterLimiter(p)) => e.set_params(*p),
            (Self::StereoReverb(e), EffectParams::StereoReverb(p)) => e.set_params(*p),
            (Self::PingPongDelay(e), EffectParams::PingPongDelay(p)) => e.set_params(*p),
            (Self::Saturator(e), EffectParams::Saturator(p)) => e.set_params(*p),
            (Self::StereoChorus(e), EffectParams::StereoChorus(p)) => e.set_params(*p),
            (Self::TapeLoFi(e), EffectParams::TapeLoFi(p)) => e.set_params(*p),
            (Self::StereoPhaser(e), EffectParams::StereoPhaser(p)) => e.set_params(*p),
            (slot, other) => {
                *slot = Self::from_params(other, sample_rate);
            }
        }
    }

    pub fn reset(&mut self) {
        match self {
            Self::ParametricEq(e) => e.reset(),
            Self::Compressor(e) => e.reset(),
            Self::MasterLimiter(e) => e.reset(),
            Self::StereoReverb(e) => e.reset(),
            Self::PingPongDelay(e) => e.reset(),
            Self::Saturator(e) => e.reset(),
            Self::StereoChorus(e) => e.reset(),
            Self::TapeLoFi(e) => e.reset(),
            Self::StereoPhaser(e) => e.reset(),
        }
    }

    pub fn gain_reduction_db(&self) -> f32 {
        match self {
            Self::Compressor(e) => e.gain_reduction_db(),
            Self::MasterLimiter(e) => e.gain_reduction_db(),
            _ => 0.0,
        }
    }

    pub fn process_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.process_block_with_sidechain(left, right, None);
    }

    pub fn process_block_with_sidechain(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        sidechain: Option<(&[f32], &[f32])>,
    ) {
        match self {
            Self::ParametricEq(e) => e.process_block(left, right),
            Self::Compressor(e) => match sidechain {
                Some((scl, scr)) => e.process_block_with_sidechain(left, right, scl, scr),
                None => e.process_block(left, right),
            },
            Self::MasterLimiter(e) => e.process_block(left, right),
            Self::StereoReverb(e) => e.process_block(left, right),
            Self::PingPongDelay(e) => e.process_block(left, right),
            Self::Saturator(e) => e.process_block(left, right),
            Self::StereoChorus(e) => e.process_block(left, right),
            Self::TapeLoFi(e) => e.process_block(left, right),
            Self::StereoPhaser(e) => e.process_block(left, right),
        }
    }
}
