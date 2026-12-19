//! High-speed offline WAV bounce (16-bit TPDF, 24-bit TPDF, 32-bit float) and Track Freeze.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use midnight_dsp::math::{db_to_linear, linear_to_db};
use midnight_model::{beats_to_samples, write_wav_stereo, AudioAsset, Project, WavBitDepth};

use crate::graph::RenderGraph;

#[derive(Clone, Debug)]
pub struct OfflineRenderOptions {
    pub start_beat: f64,
    pub end_beat: f64,
    pub tail_secs: f32,
    pub bit_depth: WavBitDepth,
    pub normalize_db: Option<f32>,
}

impl Default for OfflineRenderOptions {
    fn default() -> Self {
        Self {
            start_beat: 0.0,
            end_beat: 16.0,
            tail_secs: 1.25,
            bit_depth: WavBitDepth::Pcm16,
            normalize_db: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RenderReport {
    pub frames: usize,
    pub duration_secs: f64,
    pub peak_db: f32,
    pub rms_db: f32,
    pub render_ms: f64,
    pub realtime_speedup: f64,
}

/// Render a project offline into stereo `f32` buffers faster than real time.
pub fn render_project_to_buffers(
    project: &Project,
    assets: &[Arc<AudioAsset>],
    opts: &OfflineRenderOptions,
) -> (Vec<f32>, Vec<f32>) {
    let sr = project.sample_rate.max(8_000) as f32;
    let bpm = project.bpm.clamp(30.0, 300.0);
    let mut offline_proj = project.clone();
    offline_proj.loop_enabled = false;
    offline_proj.metronome_enabled = false;

    let span_beats = (opts.end_beat - opts.start_beat).max(0.5);
    let body_frames = beats_to_samples(span_beats, bpm, sr).ceil() as usize;
    let tail_frames = (opts.tail_secs.clamp(0.0, 10.0) * sr).round() as usize;
    let total_frames = body_frames + tail_frames;

    let mut graph = RenderGraph::new(sr);
    graph.load_project(offline_proj, assets.to_vec());
    graph.seek_beat(opts.start_beat);
    graph.set_playing(true);

    let mut out_l = Vec::with_capacity(total_frames);
    let mut out_r = Vec::with_capacity(total_frames);

    const BLOCK: usize = 512;
    let mut blk_l = [0.0_f32; BLOCK];
    let mut blk_r = [0.0_f32; BLOCK];

    let mut rendered = 0_usize;
    while rendered < total_frames {
        if rendered >= body_frames && graph.playing() {
            graph.set_playing(false);
        }
        let n = (total_frames - rendered).min(BLOCK);
        graph.process_block(&mut blk_l[..n], &mut blk_r[..n]);
        out_l.extend_from_slice(&blk_l[..n]);
        out_r.extend_from_slice(&blk_r[..n]);
        rendered += n;
    }

    if let Some(target_db) = opts.normalize_db {
        let peak = out_l
            .iter()
            .chain(out_r.iter())
            .map(|s| s.abs())
            .fold(0.0_f32, f32::max);
        if peak > 1.0e-6 {
            let gain = db_to_linear(target_db.clamp(-12.0, -0.05)) / peak;
            for (l, r) in out_l.iter_mut().zip(out_r.iter_mut()) {
                *l *= gain;
                *r *= gain;
            }
        }
    }

    (out_l, out_r)
}

/// Bounce a project directly to a stereo WAV file on disk and return acoustic + speed metrics.
pub fn render_project_to_wav(
    project: &Project,
    assets: &[Arc<AudioAsset>],
    path: &Path,
    opts: &OfflineRenderOptions,
) -> Result<RenderReport, String> {
    let t0 = Instant::now();
    let (out_l, out_r) = render_project_to_buffers(project, assets, opts);
    let sr = project.sample_rate.max(8_000);
    write_wav_stereo(path, sr, &out_l, &out_r, opts.bit_depth)?;

    let frames = out_l.len().min(out_r.len());
    let mut peak = 0.0_f32;
    let mut sum_sq = 0.0_f64;
    for (&l, &r) in out_l.iter().zip(out_r.iter()) {
        peak = peak.max(l.abs()).max(r.abs());
        sum_sq += (l * l + r * r) as f64;
    }
    let rms = ((sum_sq / (frames.max(1) * 2) as f64).sqrt()) as f32;
    let duration_secs = frames as f64 / sr as f64;
    let render_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let realtime_speedup = duration_secs / (render_ms / 1000.0).max(1e-6);

    Ok(RenderReport {
        frames,
        duration_secs,
        peak_db: linear_to_db(peak),
        rms_db: linear_to_db(rms),
        render_ms,
        realtime_speedup,
    })
}

/// Freeze a single track (instrument + insert FX at unity gain & center pan) into a compact `i16` [`AudioAsset`].
/// Subsequent playback skips all synth & FX CPU for that track while preserving live fader/pan/send automation.
pub fn freeze_track(
    project: &Project,
    assets: &[Arc<AudioAsset>],
    track_idx: usize,
    new_asset_id: u64,
) -> Result<AudioAsset, String> {
    let track = project
        .tracks
        .get(track_idx)
        .ok_or_else(|| format!("Track index {track_idx} out of range"))?;

    let mut isolated = project.clone();
    isolated.tracks.clear();
    let mut solo_track = track.clone();
    solo_track.volume_db = 0.0;
    solo_track.pan = 0.0;
    solo_track.mute = false;
    solo_track.solo = false;
    solo_track.frozen_asset_id = None;
    solo_track.send_reverb = 0.0;
    solo_track.send_delay = 0.0;
    isolated.tracks.push(solo_track);
    isolated.master_fx.clear();
    isolated.master_volume_db = 0.0;

    let opts = OfflineRenderOptions {
        start_beat: 0.0,
        end_beat: project.arrangement_end_beats(),
        tail_secs: 1.5,
        bit_depth: WavBitDepth::Float32,
        normalize_db: None,
    };
    let (l, r) = render_project_to_buffers(&isolated, assets, &opts);
    Ok(AudioAsset::from_stereo_f32(
        new_asset_id,
        format!("{} (Frozen)", track.name),
        project.sample_rate.max(8_000),
        &l,
        &r,
    ))
}

#[cfg(test)]
mod tests {
    use midnight_model::{build_demo_project, DemoKind};

    use super::*;

    #[test]
    fn offline_render_and_track_freeze_produce_valid_audio() {
        let proj = build_demo_project(DemoKind::MidnightSkyline);
        let opts = OfflineRenderOptions {
            start_beat: 0.0,
            end_beat: 8.0,
            tail_secs: 0.5,
            bit_depth: WavBitDepth::Pcm16,
            normalize_db: None,
        };
        let (l, r) = render_project_to_buffers(&proj, &[], &opts);
        let peak = l
            .iter()
            .chain(r.iter())
            .map(|s| s.abs())
            .fold(0.0_f32, f32::max);
        assert!(peak > 0.05 && peak <= 1.0, "unexpected peak={peak}");

        let frozen = freeze_track(&proj, &[], 1, 999).unwrap();
        assert!(frozen.frame_count() > 48_000);
        assert!(!frozen.peak_mipmap.is_empty());
    }
}
