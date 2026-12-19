//! Integration proof verifying ZERO heap allocations during real-time audio processing
//! across all instruments, effects, metering, and FFT analysis.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use midnight_dsp::fft::FftAnalyzer;
use midnight_dsp::fx::{
    Compressor, EffectParams, MasterLimiter, ParametricEq, ParametricEqParams, PingPongDelay,
    Saturator, StereoChorus, StereoPhaser, StereoReverb, TapeLoFi,
};
use midnight_dsp::meter::StereoMeter;
use midnight_dsp::synth::{
    AcidBass, AcidBassParams, AcousticKeys, AcousticKeysParams, DrawbarOrgan, DrawbarOrganParams,
    DrumKit, DrumPadId, FmPluckParams, FmPluckSynth, PlaygroundSynth, PlaygroundSynthParams,
    PolySynth, PolySynthParams,
};

struct CountingAlloc;

thread_local! {
    static COUNTING_ENABLED: Cell<bool> = const { Cell::new(false) };
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
    static DEALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        COUNTING_ENABLED.with(|enabled| {
            if enabled.get() {
                ALLOC_COUNT.with(|c| c.set(c.get() + 1));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        COUNTING_ENABLED.with(|enabled| {
            if enabled.get() {
                DEALLOC_COUNT.with(|c| c.set(c.get() + 1));
            }
        });
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

#[test]
fn full_dsp_rig_performs_zero_audio_thread_allocations() {
    let sr = 48_000.0;
    let block = 256;

    // Pre-allocate all instruments, effects, analyzers, and audio buffers off the RT path.
    let mut polysynth = PolySynth::new(sr);
    let mut fm_synth = FmPluckSynth::new(sr);
    let mut drums = DrumKit::new(sr);
    let mut playground = PlaygroundSynth::new(sr);
    let mut organ = DrawbarOrgan::new(sr);
    let mut bass = AcidBass::new(sr);
    let mut keys = AcousticKeys::new(sr);

    let mut eq = ParametricEq::new(sr);
    let mut comp = Compressor::new(sr);
    let mut reverb = StereoReverb::new(sr);
    let mut delay = PingPongDelay::new(sr);
    let mut sat = Saturator::new(sr);
    let mut chorus = StereoChorus::new(sr);
    let mut tape_lofi = TapeLoFi::new(sr);
    let mut phaser = StereoPhaser::new(sr);
    let mut limiter = MasterLimiter::new(sr);
    let mut meter = StereoMeter::new(sr);
    let mut fft = FftAnalyzer::new(1024);

    let mut left = vec![0.0_f32; block];
    let mut right = vec![0.0_f32; block];
    let mut fft_ring = vec![0.0_f32; 1024];
    let mut bars = [0.0_f32; 32];

    let poly_patch = PolySynthParams::default();
    let fm_patch = FmPluckParams::presets().into_iter().nth(4).unwrap().1; // Karplus guitar
    let mut pg_patch = PlaygroundSynthParams::presets()
        .into_iter()
        .nth(11)
        .unwrap()
        .1; // Dual Morph Lead (XY)
    pg_patch.delay_mix = 0.25;
    pg_patch.chorus_mix = 0.30;
    pg_patch.filter_drive = 0.40;
    let organ_patch = DrawbarOrganParams::default();
    let bass_patch = AcidBassParams::default();
    let keys_patch = AcousticKeysParams::default();
    let eq_params = ParametricEqParams::default();
    let _ = EffectParams::ParametricEq(eq_params.clone());

    // Warm up thread-local cells before enabling counting.
    COUNTING_ENABLED.with(|e| e.set(false));
    ALLOC_COUNT.with(|c| c.set(0));
    DEALLOC_COUNT.with(|c| c.set(0));

    COUNTING_ENABLED.with(|e| e.set(true));

    for b in 0..500 {
        left.fill(0.0);
        right.fill(0.0);

        if b % 32 == 0 {
            polysynth.note_on(60 + (b % 12) as u8, 0.8);
            fm_synth.note_on(48 + (b % 7) as u8, 0.85);
            playground.note_on(55 + (b % 12) as u8, 0.85);
            organ.note_on(60 + (b % 7) as u8, 0.8);
            bass.note_on(36 + (b % 12) as u8, 0.9);
            keys.note_on(64 + (b % 7) as u8, 0.85);
            drums.trigger_pad(DrumPadId::Kick, 0.9);
            drums.trigger_pad(DrumPadId::ClosedHat, 0.7);
        } else if b % 32 == 16 {
            polysynth.note_off(60 + ((b - 16) % 12) as u8);
            fm_synth.note_off(48 + ((b - 16) % 7) as u8);
            playground.note_off(55 + ((b - 16) % 12) as u8);
            organ.note_off(60 + ((b - 16) % 7) as u8);
            bass.note_off(36 + ((b - 16) % 12) as u8);
            keys.note_off(64 + ((b - 16) % 7) as u8);
            drums.trigger_pad(DrumPadId::Snare, 0.8);
            drums.trigger_pad(DrumPadId::OpenHat, 0.6);
        }

        if b == 100 {
            polysynth.set_params(poly_patch.clone());
            fm_synth.set_params(fm_patch.clone());
            playground.set_params(pg_patch);
            playground.set_xy(0.75, 0.35);
            organ.set_params(organ_patch.clone());
            bass.set_params(bass_patch.clone());
            keys.set_params(keys_patch.clone());
            eq.set_params(eq_params.clone());
            delay.set_bpm(128.0);
        }

        polysynth.render_add(&mut left, &mut right);
        fm_synth.render_add(&mut left, &mut right);
        playground.render_add(&mut left, &mut right);
        organ.render_add(&mut left, &mut right);
        bass.render_add(&mut left, &mut right);
        keys.render_add(&mut left, &mut right);
        drums.render_add(&mut left, &mut right);

        eq.process_block(&mut left, &mut right);
        comp.process_block(&mut left, &mut right);
        chorus.process_block(&mut left, &mut right);
        phaser.process_block(&mut left, &mut right);
        tape_lofi.process_block(&mut left, &mut right);
        sat.process_block(&mut left, &mut right);
        delay.process_block(&mut left, &mut right);
        reverb.process_block(&mut left, &mut right);
        limiter.process_block(&mut left, &mut right);

        meter.process_block(&left, &right);
        fft_ring[..block].copy_from_slice(&left);
        fft.compute_spectrum_bars(&fft_ring, sr, &mut bars);
    }

    COUNTING_ENABLED.with(|e| e.set(false));

    let allocs = ALLOC_COUNT.with(|c| c.get());
    let deallocs = DEALLOC_COUNT.with(|c| c.get());

    assert_eq!(allocs, 0, "Real-time audio path allocated {allocs} times!");
    assert_eq!(
        deallocs, 0,
        "Real-time audio path deallocated {deallocs} times!"
    );
    assert!(meter.reading().peak_l_db > -96.0);
    assert!(bars.iter().all(|b| b.is_finite()));
}
