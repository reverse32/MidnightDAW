//! Musical time, tempo conversions, time signatures, and grid quantization helpers.

use serde::{Deserialize, Serialize};

/// Pulses Per Quarter note for standard MIDI export and sub-beat precision.
pub const PPQ: u32 = 960;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeSignature {
    pub numerator: u8,
    pub denominator: u8,
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self {
            numerator: 4,
            denominator: 4,
        }
    }
}

impl TimeSignature {
    pub fn beats_per_bar(self) -> f64 {
        let num = self.numerator.max(1) as f64;
        let den = self.denominator.max(1) as f64;
        num * (4.0 / den)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GridSnap {
    Bar,
    Half,
    Quarter,
    Eighth,
    #[default]
    Sixteenth,
    ThirtySecond,
    EighthTriplet,
    SixteenthTriplet,
    Free,
}

impl GridSnap {
    pub const ALL: [Self; 9] = [
        Self::Bar,
        Self::Half,
        Self::Quarter,
        Self::Eighth,
        Self::Sixteenth,
        Self::ThirtySecond,
        Self::EighthTriplet,
        Self::SixteenthTriplet,
        Self::Free,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Bar => "1 Bar",
            Self::Half => "1/2",
            Self::Quarter => "1/4",
            Self::Eighth => "1/8",
            Self::Sixteenth => "1/16",
            Self::ThirtySecond => "1/32",
            Self::EighthTriplet => "1/8T",
            Self::SixteenthTriplet => "1/16T",
            Self::Free => "Free",
        }
    }

    pub const fn step_beats(self) -> Option<f64> {
        match self {
            Self::Bar => Some(4.0),
            Self::Half => Some(2.0),
            Self::Quarter => Some(1.0),
            Self::Eighth => Some(0.5),
            Self::Sixteenth => Some(0.25),
            Self::ThirtySecond => Some(0.125),
            Self::EighthTriplet => Some(1.0 / 3.0),
            Self::SixteenthTriplet => Some(1.0 / 6.0),
            Self::Free => None,
        }
    }

    pub fn snap_beat(self, beat: f64) -> f64 {
        let b = beat.max(0.0);
        match self.step_beats() {
            Some(step) => (b / step).round() * step,
            None => b,
        }
    }

    pub fn floor_beat(self, beat: f64) -> f64 {
        let b = beat.max(0.0);
        match self.step_beats() {
            Some(step) => (b / step).floor() * step,
            None => b,
        }
    }
}

/// 1-indexed musical Bar : Beat : Tick position for transport display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarBeatTick {
    pub bar: u32,
    pub beat: u32,
    pub tick: u32,
}

impl BarBeatTick {
    pub fn from_beats(beats: f64, ts: TimeSignature) -> Self {
        let safe_beats = beats.max(0.0);
        let total_ticks = (safe_beats * PPQ as f64).round() as u64;
        let ticks_per_beat = PPQ as u64;
        let beats_per_bar = ts.beats_per_bar();
        let ticks_per_bar = ((beats_per_bar * PPQ as f64).round() as u64).max(1);

        let bar = (total_ticks / ticks_per_bar) as u32 + 1;
        let rem_bar = total_ticks % ticks_per_bar;
        let beat = (rem_bar / ticks_per_beat) as u32 + 1;
        let tick = (rem_bar % ticks_per_beat) as u32;
        Self { bar, beat, tick }
    }

    pub fn format_display(self) -> String {
        format!("{:03}:{:02}:{:03}", self.bar, self.beat, self.tick)
    }
}

#[inline]
pub fn beats_to_samples(beats: f64, bpm: f32, sample_rate: f32) -> f64 {
    let safe_bpm = bpm.max(20.0) as f64;
    let safe_sr = sample_rate.max(8_000.0) as f64;
    beats * (60.0 / safe_bpm) * safe_sr
}

#[inline]
pub fn samples_to_beats(samples: f64, bpm: f32, sample_rate: f32) -> f64 {
    let safe_bpm = bpm.max(20.0) as f64;
    let safe_sr = sample_rate.max(8_000.0) as f64;
    (samples / safe_sr) * (safe_bpm / 60.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_beat_tick_and_grid_snap() {
        let bbt = BarBeatTick::from_beats(4.5, TimeSignature::default());
        assert_eq!(
            bbt,
            BarBeatTick {
                bar: 2,
                beat: 1,
                tick: 480
            }
        );
        assert_eq!(bbt.format_display(), "002:01:480");
        assert!((GridSnap::Sixteenth.snap_beat(1.24) - 1.25).abs() < 1e-6);
    }
}
