//! MidnightDAW Studio Binary (`midnight-daw`)
//! Supports interactive Studio GUI plus headless CLI render, audio probe, benchmark, and GUI smoke test.

mod app;
mod drum_seq;
mod file_browser;
mod instrument_rack;
mod keyboard;
mod mixer;
mod piano_roll;
mod playground;
mod synth_widgets;
mod theme;
mod timeline;
mod visualizer;

use std::path::PathBuf;
use std::time::Instant;

use midnight_dsp::synth::{InstrumentParams, PolySynthParams};
use midnight_engine::{
    probe_audio_backends, probe_midi_input, render_project_to_wav, test_live_audio_open_close,
    AudioBackendKind, OfflineRenderOptions, RenderGraph,
};
use midnight_model::{build_demo_project, DemoKind, Track, WavBitDepth};

use crate::app::{read_process_rss_mb, MidnightApp};

fn parse_demo(name: &str) -> DemoKind {
    match name.to_lowercase().as_str() {
        "skyline" | "midnight" | "synthwave" => DemoKind::MidnightSkyline,
        "lofi" | "rooftop" | "rainy" => DemoKind::RainyRooftop,
        "euclidean" | "poly" | "polypulse" => DemoKind::EuclideanPolyPulse,
        "strings" | "velvet" | "harp" => DemoKind::VelvetStrings,
        "blank" | "empty" => DemoKind::BlankProject,
        _ => DemoKind::MidnightSkyline,
    }
}

fn run_check_audio() {
    println!("=== MidnightDAW Audio & MIDI Probe ===");
    for b in probe_audio_backends() {
        println!(
            "  {:<24} available={:<5} ({})",
            b.name, b.available, b.detail
        );
    }
    match test_live_audio_open_close() {
        Ok(name) => println!("  Live audio open/write/close: OK ({name})"),
        Err(e) => println!("  Live audio open/write/close: WARN ({e})"),
    }
    let (midi_ok, midi_detail) = probe_midi_input();
    println!("  Hardware MIDI Input: available={midi_ok} ({midi_detail})");
}

fn run_benchmark() {
    println!("=== MidnightDAW 16-Track Stress & Memory Benchmark ===");
    let mut proj = build_demo_project(DemoKind::MidnightSkyline);
    let presets = PolySynthParams::presets();
    while proj.tracks.len() < 16 {
        let idx = proj.tracks.len();
        let id = proj.alloc_id();
        let (_, preset) = presets[idx % presets.len()].clone();
        let mut tr = Track::new_instrument(
            id,
            format!("Stress Synth {}", idx + 1),
            [120, 180, 255],
            InstrumentParams::PolySynth(preset),
        );
        tr.clips = proj.tracks[2].clips.clone();
        for c in &mut tr.clips {
            c.id = proj.alloc_id();
        }
        proj.tracks.push(tr);
    }

    let mut graph = RenderGraph::new(48_000.0);
    graph.load_project(proj, Vec::new());
    graph.set_playing(true);

    let block = 512;
    let mut l = vec![0.0_f32; block];
    let mut r = vec![0.0_f32; block];
    let num_blocks = 1000; // ~10.67 seconds of 16-track audio
    let t0 = Instant::now();
    for _ in 0..num_blocks {
        graph.process_block(&mut l, &mut r);
    }
    let elapsed = t0.elapsed().as_secs_f64();
    let audio_secs = (num_blocks * block) as f64 / 48_000.0;
    let speedup = audio_secs / elapsed.max(1e-6);
    let rss = read_process_rss_mb();

    println!(
        "  16 tracks x {num_blocks} blocks ({audio_secs:.2}s audio) rendered in {:.1} ms ({speedup:.1}x RT)",
        elapsed * 1000.0
    );
    println!("  Process VmRSS = {rss:.2} MB");
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut demo = DemoKind::BlankProject;
    let mut render_out: Option<PathBuf> = None;
    let mut smoke_test_gui = false;
    let mut force_eco = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--check-audio" => {
                run_check_audio();
                return Ok(());
            }
            "--benchmark" => {
                run_benchmark();
                return Ok(());
            }
            "--smoke-test-gui" => {
                smoke_test_gui = true;
            }
            "--eco" => {
                force_eco = true;
            }
            "--demo" => {
                if let Some(val) = args.get(i + 1) {
                    demo = parse_demo(val);
                    i += 1;
                }
            }
            "--render-demo" => {
                if let Some(val) = args.get(i + 1) {
                    demo = parse_demo(val);
                    i += 1;
                }
                if render_out.is_none() {
                    render_out = Some(std::env::temp_dir().join("midnight_render.wav"));
                }
            }
            "--out" => {
                if let Some(val) = args.get(i + 1) {
                    render_out = Some(PathBuf::from(val));
                    i += 1;
                }
            }
            "--help" | "-h" => {
                println!("MidnightDAW — Lightweight Pure-Rust Digital Audio Workstation");
                println!("Usage: midnight-daw [OPTIONS]");
                println!("  --demo <skyline|lofi|euclidean|strings|blank>  (default: blank)");
                println!("  --render-demo <name> --out <path.wav>");
                println!("  --check-audio      Probe platform audio & hardware MIDI backends");
                println!("  --benchmark        Run 16-track DSP & RAM stress benchmark");
                println!("  --smoke-test-gui   Open GUI for 20 frames, print RSS, and exit");
                return Ok(());
            }
            _ => {}
        }
        i += 1;
    }

    if let Some(out_path) = render_out {
        let proj = build_demo_project(demo);
        let opts = OfflineRenderOptions {
            start_beat: 0.0,
            end_beat: proj.arrangement_end_beats(),
            tail_secs: 1.25,
            bit_depth: WavBitDepth::Pcm16,
            normalize_db: None,
        };
        let rep =
            render_project_to_wav(&proj, &[], &out_path, &opts).expect("Failed to render WAV");
        println!(
            "Rendered '{}' -> {} ({:.2}s, peak={:.2} dB, rms={:.2} dB, {:.1}x RT)",
            demo.name(),
            out_path.display(),
            rep.duration_secs,
            rep.peak_db,
            rep.rms_db,
            rep.realtime_speedup
        );
        return Ok(());
    }

    let backend = if smoke_test_gui {
        AudioBackendKind::Null
    } else {
        AudioBackendKind::Auto
    };
    let smoke_frames = smoke_test_gui.then_some(20);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MidnightDAW — Pure-Rust Studio")
            .with_inner_size([1360.0, 840.0])
            .with_min_inner_size([960.0, 600.0]),
        depth_buffer: 0,
        stencil_buffer: 0,
        multisampling: 0,
        ..Default::default()
    };

    eframe::run_native(
        "MidnightDAW",
        options,
        Box::new(move |cc| {
            Ok(Box::new(MidnightApp::new(
                cc,
                demo,
                backend,
                smoke_frames,
                force_eco,
            )))
        }),
    )
}
