//! Built-in pure-Rust synthesizers and drum machine.

pub mod bass;
pub mod drums;
pub mod fm_pluck;
pub mod keys;
pub mod organ;
pub mod playground;
pub mod polysynth;

pub use bass::{AcidBass, AcidBassParams};
pub use drums::{DrumKit, DrumKitParams, DrumPadId, DrumPadParams, NUM_DRUM_PADS};
pub use fm_pluck::{
    FmAlgorithm, FmOperatorParams, FmPluckParams, FmPluckSynth, HybridMode, KarplusParams,
};
pub use keys::{AcousticKeys, AcousticKeysParams, KeysModel};
pub use organ::{DrawbarOrgan, DrawbarOrganParams};
pub use playground::{
    PlaygroundLfoShape, PlaygroundParamId, PlaygroundSynth, PlaygroundSynthParams,
    PlaygroundTelemetry, XyAxis, XyMapping, MAX_XY_MAPPINGS, PLAYGROUND_SCOPE_LEN,
};
pub use polysynth::{PolySynth, PolySynthParams};

/// Enumerates all 7 built-in pure-Rust MidnightDAW instruments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum InstrumentKind {
    #[default]
    PolySynth,
    FmPluck,
    DrumKit,
    PlaygroundSynth,
    DrawbarOrgan,
    AcidBass,
    AcousticKeys,
}

impl InstrumentKind {
    pub const ALL: [Self; 7] = [
        Self::PolySynth,
        Self::FmPluck,
        Self::DrumKit,
        Self::PlaygroundSynth,
        Self::DrawbarOrgan,
        Self::AcidBass,
        Self::AcousticKeys,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::PolySynth => "PolySynth",
            Self::FmPluck => "FM / Pluck",
            Self::DrumKit => "Drum Kit",
            Self::PlaygroundSynth => "Midnight Synth",
            Self::DrawbarOrgan => "Tonewheel Organ",
            Self::AcidBass => "Acid / Sub Bass",
            Self::AcousticKeys => "Acoustic Keys",
        }
    }

    pub const fn short_name(self) -> &'static str {
        match self {
            Self::PolySynth => "PolySynth",
            Self::FmPluck => "FM/Pluck",
            Self::DrumKit => "Drums",
            Self::PlaygroundSynth => "Midnight",
            Self::DrawbarOrgan => "Organ",
            Self::AcidBass => "Bass",
            Self::AcousticKeys => "Keys",
        }
    }

    pub const fn accent_rgb(self) -> [u8; 3] {
        match self {
            Self::PolySynth => [56, 189, 248],
            Self::FmPluck => [167, 139, 250],
            Self::DrumKit => [251, 113, 133],
            Self::PlaygroundSynth => [52, 211, 153],
            Self::DrawbarOrgan => [251, 146, 60],
            Self::AcidBass => [250, 204, 21],
            Self::AcousticKeys => [45, 212, 191],
        }
    }

    pub fn default_params(self) -> InstrumentParams {
        match self {
            Self::PolySynth => InstrumentParams::PolySynth(PolySynthParams::default()),
            Self::FmPluck => InstrumentParams::FmPluck(FmPluckParams::default()),
            Self::DrumKit => InstrumentParams::DrumKit(DrumKitParams::default()),
            Self::PlaygroundSynth => {
                InstrumentParams::PlaygroundSynth(PlaygroundSynthParams::default())
            }
            Self::DrawbarOrgan => InstrumentParams::DrawbarOrgan(DrawbarOrganParams::default()),
            Self::AcidBass => InstrumentParams::AcidBass(AcidBassParams::default()),
            Self::AcousticKeys => InstrumentParams::AcousticKeys(AcousticKeysParams::default()),
        }
    }
}

/// Serializable instrument configuration stored per MIDI/Instrument track.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum InstrumentParams {
    PolySynth(PolySynthParams),
    FmPluck(FmPluckParams),
    DrumKit(DrumKitParams),
    PlaygroundSynth(PlaygroundSynthParams),
    DrawbarOrgan(DrawbarOrganParams),
    AcidBass(AcidBassParams),
    AcousticKeys(AcousticKeysParams),
}

impl Default for InstrumentParams {
    fn default() -> Self {
        Self::PolySynth(PolySynthParams::default())
    }
}

impl InstrumentParams {
    pub const fn kind(&self) -> InstrumentKind {
        match self {
            Self::PolySynth(_) => InstrumentKind::PolySynth,
            Self::FmPluck(_) => InstrumentKind::FmPluck,
            Self::DrumKit(_) => InstrumentKind::DrumKit,
            Self::PlaygroundSynth(_) => InstrumentKind::PlaygroundSynth,
            Self::DrawbarOrgan(_) => InstrumentKind::DrawbarOrgan,
            Self::AcidBass(_) => InstrumentKind::AcidBass,
            Self::AcousticKeys(_) => InstrumentKind::AcousticKeys,
        }
    }

    pub const fn kind_name(&self) -> &'static str {
        self.kind().name()
    }
}

/// Live audio-thread instrument engine wrapping any built-in MidnightDAW instrument.
#[derive(Clone, Debug)]
pub enum InstrumentEngine {
    PolySynth(Box<PolySynth>),
    FmPluck(Box<FmPluckSynth>),
    DrumKit(Box<DrumKit>),
    PlaygroundSynth(Box<PlaygroundSynth>),
    DrawbarOrgan(Box<DrawbarOrgan>),
    AcidBass(Box<AcidBass>),
    AcousticKeys(Box<AcousticKeys>),
}

impl InstrumentEngine {
    pub fn from_params(params: &InstrumentParams, sample_rate: f32) -> Self {
        match params {
            InstrumentParams::PolySynth(p) => {
                let mut s = PolySynth::new(sample_rate);
                s.set_params(p.clone());
                Self::PolySynth(Box::new(s))
            }
            InstrumentParams::FmPluck(p) => {
                let mut s = FmPluckSynth::new(sample_rate);
                s.set_params(p.clone());
                Self::FmPluck(Box::new(s))
            }
            InstrumentParams::DrumKit(p) => {
                let mut s = DrumKit::new(sample_rate);
                s.set_params(p.clone());
                Self::DrumKit(Box::new(s))
            }
            InstrumentParams::PlaygroundSynth(p) => {
                let mut s = PlaygroundSynth::new(sample_rate);
                s.set_params(*p);
                Self::PlaygroundSynth(Box::new(s))
            }
            InstrumentParams::DrawbarOrgan(p) => {
                let mut s = DrawbarOrgan::new(sample_rate);
                s.set_params(p.clone());
                Self::DrawbarOrgan(Box::new(s))
            }
            InstrumentParams::AcidBass(p) => {
                let mut s = AcidBass::new(sample_rate);
                s.set_params(p.clone());
                Self::AcidBass(Box::new(s))
            }
            InstrumentParams::AcousticKeys(p) => {
                let mut s = AcousticKeys::new(sample_rate);
                s.set_params(p.clone());
                Self::AcousticKeys(Box::new(s))
            }
        }
    }

    pub const fn kind(&self) -> InstrumentKind {
        match self {
            Self::PolySynth(_) => InstrumentKind::PolySynth,
            Self::FmPluck(_) => InstrumentKind::FmPluck,
            Self::DrumKit(_) => InstrumentKind::DrumKit,
            Self::PlaygroundSynth(_) => InstrumentKind::PlaygroundSynth,
            Self::DrawbarOrgan(_) => InstrumentKind::DrawbarOrgan,
            Self::AcidBass(_) => InstrumentKind::AcidBass,
            Self::AcousticKeys(_) => InstrumentKind::AcousticKeys,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        match self {
            Self::PolySynth(s) => s.set_sample_rate(sample_rate),
            Self::FmPluck(s) => s.set_sample_rate(sample_rate),
            Self::DrumKit(s) => s.set_sample_rate(sample_rate),
            Self::PlaygroundSynth(s) => s.set_sample_rate(sample_rate),
            Self::DrawbarOrgan(s) => s.set_sample_rate(sample_rate),
            Self::AcidBass(s) => s.set_sample_rate(sample_rate),
            Self::AcousticKeys(s) => s.set_sample_rate(sample_rate),
        }
    }

    pub fn update_params(&mut self, params: &InstrumentParams) {
        self.update_params_with_sr(params, crate::DEFAULT_SAMPLE_RATE);
    }

    pub fn update_params_with_sr(&mut self, params: &InstrumentParams, sample_rate: f32) {
        match (self, params) {
            (Self::PolySynth(s), InstrumentParams::PolySynth(p)) => s.set_params(p.clone()),
            (Self::FmPluck(s), InstrumentParams::FmPluck(p)) => s.set_params(p.clone()),
            (Self::DrumKit(s), InstrumentParams::DrumKit(p)) => s.set_params(p.clone()),
            (Self::PlaygroundSynth(s), InstrumentParams::PlaygroundSynth(p)) => s.set_params(*p),
            (Self::DrawbarOrgan(s), InstrumentParams::DrawbarOrgan(p)) => s.set_params(p.clone()),
            (Self::AcidBass(s), InstrumentParams::AcidBass(p)) => s.set_params(p.clone()),
            (Self::AcousticKeys(s), InstrumentParams::AcousticKeys(p)) => s.set_params(p.clone()),
            (slot, other) => {
                *slot = Self::from_params(other, sample_rate);
            }
        }
    }

    pub fn active_voice_count(&self) -> usize {
        match self {
            Self::PolySynth(s) => s.active_voice_count(),
            Self::FmPluck(s) => s.active_voice_count(),
            Self::DrumKit(s) => s.active_voice_count(),
            Self::PlaygroundSynth(s) => s.active_voice_count(),
            Self::DrawbarOrgan(s) => s.active_voice_count(),
            Self::AcidBass(s) => s.active_voice_count(),
            Self::AcousticKeys(s) => s.active_voice_count(),
        }
    }

    pub fn has_active_audio(&self) -> bool {
        match self {
            Self::PlaygroundSynth(s) => s.has_active_audio(),
            Self::DrawbarOrgan(s) => s.has_active_audio(),
            Self::AcidBass(s) => s.has_active_audio(),
            Self::AcousticKeys(s) => s.has_active_audio(),
            other => other.active_voice_count() > 0,
        }
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        match self {
            Self::PolySynth(s) => s.note_on(note, velocity),
            Self::FmPluck(s) => s.note_on(note, velocity),
            Self::DrumKit(s) => s.note_on(note, velocity),
            Self::PlaygroundSynth(s) => s.note_on(note, velocity),
            Self::DrawbarOrgan(s) => s.note_on(note, velocity),
            Self::AcidBass(s) => s.note_on(note, velocity),
            Self::AcousticKeys(s) => s.note_on(note, velocity),
        }
    }

    pub fn note_off(&mut self, note: u8) {
        match self {
            Self::PolySynth(s) => s.note_off(note),
            Self::FmPluck(s) => s.note_off(note),
            Self::DrumKit(_) => {}
            Self::PlaygroundSynth(s) => s.note_off(note),
            Self::DrawbarOrgan(s) => s.note_off(note),
            Self::AcidBass(s) => s.note_off(note),
            Self::AcousticKeys(s) => s.note_off(note),
        }
    }

    pub fn all_notes_off(&mut self) {
        match self {
            Self::PolySynth(s) => s.all_notes_off(),
            Self::FmPluck(s) => s.all_notes_off(),
            Self::DrumKit(s) => s.all_notes_off(),
            Self::PlaygroundSynth(s) => s.all_notes_off(),
            Self::DrawbarOrgan(s) => s.all_notes_off(),
            Self::AcidBass(s) => s.all_notes_off(),
            Self::AcousticKeys(s) => s.all_notes_off(),
        }
    }

    pub fn render_add(&mut self, left: &mut [f32], right: &mut [f32]) {
        match self {
            Self::PolySynth(s) => s.render_add(left, right),
            Self::FmPluck(s) => s.render_add(left, right),
            Self::DrumKit(s) => s.render_add(left, right),
            Self::PlaygroundSynth(s) => s.render_add(left, right),
            Self::DrawbarOrgan(s) => s.render_add(left, right),
            Self::AcidBass(s) => s.render_add(left, right),
            Self::AcousticKeys(s) => s.render_add(left, right),
        }
    }
}
