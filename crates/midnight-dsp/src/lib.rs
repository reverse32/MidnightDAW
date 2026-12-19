//! Pure-Rust, zero-allocation DSP primitives, synthesizers, drum machine,
//! studio effects, FFT spectrum analyzer, and loudness metering for MidnightDAW.

pub mod envelope;
pub mod fft;
pub mod filter;
pub mod fx;
pub mod math;
pub mod meter;
pub mod osc;
pub mod resampler;
pub mod synth;
pub mod tuner;

pub const DEFAULT_SAMPLE_RATE: f32 = 48_000.0;
pub const MAX_BLOCK_SIZE: usize = 2048;

/// Interleaved-free stereo sample pair for per-sample DSP helpers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StereoFrame {
    pub left: f32,
    pub right: f32,
}

impl StereoFrame {
    pub const ZERO: Self = Self {
        left: 0.0,
        right: 0.0,
    };

    #[inline(always)]
    pub const fn new(left: f32, right: f32) -> Self {
        Self { left, right }
    }

    #[inline(always)]
    pub const fn mono(sample: f32) -> Self {
        Self {
            left: sample,
            right: sample,
        }
    }

    #[inline(always)]
    pub fn gain(self, g: f32) -> Self {
        Self {
            left: self.left * g,
            right: self.right * g,
        }
    }

    #[inline(always)]
    pub fn sanitize(self) -> Self {
        Self {
            left: math::sanitize_sample(self.left),
            right: math::sanitize_sample(self.right),
        }
    }
}

impl core::ops::Add for StereoFrame {
    type Output = Self;

    #[inline(always)]
    fn add(self, rhs: Self) -> Self::Output {
        Self {
            left: self.left + rhs.left,
            right: self.right + rhs.right,
        }
    }
}

impl core::ops::AddAssign for StereoFrame {
    #[inline(always)]
    fn add_assign(&mut self, rhs: Self) {
        self.left += rhs.left;
        self.right += rhs.right;
    }
}

impl core::ops::Mul<f32> for StereoFrame {
    type Output = Self;

    #[inline(always)]
    fn mul(self, rhs: f32) -> Self::Output {
        Self {
            left: self.left * rhs,
            right: self.right * rhs,
        }
    }
}
