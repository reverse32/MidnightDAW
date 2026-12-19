//! Renders all 4 MidnightDAW demo songs to `/tmp/midnight_verify/*.wav`, tests Track Freeze,
//! probes audio backends, and reports CPU speedup and RSS memory usage.

use std::sync::Arc;

use midnight_engine::{
    freeze_track, probe_audio_backends, render_project_to_buffers, render_project_to_wav,
    OfflineRenderOptions,
};
use midnight_model::{build_demo_project, DemoKind, WavBitDepth};

#[cfg(target_os = "linux")]
fn read_proc_mem_kb() -> (usize, usize) {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
        return (0, 0);
    };
    let mut rss = 0;
    let mut hwm = 0;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("VmHWM:") {
            hwm = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        }
    }
    (rss, hwm)
}

#[cfg(not(target_os = "linux"))]
fn read_proc_mem_kb() -> (usize, usize) {
    (0, 0)
}

fn main() {
    println!("=== MidnightDAW Engine Verification ===");
    for b in probe_audio_backends() {
        println!(
            "  Backend: {:<22} available={:<5} ({})",
            b.name, b.available, b.detail
        );
    }

    let out_dir = std::env::temp_dir().join("midnight_verify");
    std::fs::create_dir_all(&out_dir).expect("create midnight_verify temp dir");

    let demos = [
        (DemoKind::MidnightSkyline, "midnight_skyline.wav"),
        (DemoKind::RainyRooftop, "rainy_rooftop.wav"),
        (DemoKind::EuclideanPolyPulse, "euclidean_polypulse.wav"),
        (DemoKind::VelvetStrings, "velvet_strings.wav"),
    ];

    for (kind, filename) in demos {
        let proj = build_demo_project(kind);
        let opts = OfflineRenderOptions {
            start_beat: 0.0,
            end_beat: proj.arrangement_end_beats(),
            tail_secs: 1.0,
            bit_depth: WavBitDepth::Pcm16,
            normalize_db: None,
        };
        let path = out_dir.join(filename);
        let report = render_project_to_wav(&proj, &[], &path, &opts).expect("render WAV");
        println!(
            "  Demo {:<30} -> {:>5.2}s | peak={:>6.2} dBFS | rms={:>6.2} dBFS | render={:>6.1} ms ({:.1}x RT)",
            kind.name(),
            report.duration_secs,
            report.peak_db,
            report.rms_db,
            report.render_ms,
            report.realtime_speedup
        );
    }

    // Track freeze parity check on MidnightSkyline track 1 (Cyber Bass)
    let mut proj = build_demo_project(DemoKind::MidnightSkyline);
    let frozen_asset = Arc::new(freeze_track(&proj, &[], 1, 777).expect("freeze track 1"));
    println!(
        "  Frozen Track 1 '{}': {:.2}s, {} KB in i16+mipmap RAM",
        frozen_asset.name,
        frozen_asset.duration_secs(),
        frozen_asset.memory_bytes() / 1024
    );

    let opts = OfflineRenderOptions {
        start_beat: 0.0,
        end_beat: 16.0,
        tail_secs: 0.5,
        bit_depth: WavBitDepth::Float32,
        normalize_db: None,
    };
    let (live_l, _) = render_project_to_buffers(&proj, &[], &opts);
    proj.tracks[1].frozen_asset_id = Some(frozen_asset.id);
    let (frozen_l, _) = render_project_to_buffers(&proj, &[frozen_asset], &opts);
    let live_rms = (live_l.iter().map(|s| s * s).sum::<f32>() / live_l.len() as f32).sqrt();
    let frozen_rms = (frozen_l.iter().map(|s| s * s).sum::<f32>() / frozen_l.len() as f32).sqrt();
    println!(
        "  Freeze parity RMS: live={live_rms:.4} vs frozen={frozen_rms:.4} (diff={:.5})",
        (live_rms - frozen_rms).abs()
    );

    let (rss_kb, hwm_kb) = read_proc_mem_kb();
    println!(
        "  Memory usage: VmRSS={:.2} MB, VmHWM={:.2} MB",
        rss_kb as f64 / 1024.0,
        hwm_kb as f64 / 1024.0
    );
}
