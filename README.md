# MidnightDAW

**MidnightDAW** is a fast, lightweight, 100% pure-Rust Digital Audio Workstation built from scratch — with **zero `-dev` system library dependencies** and a **7.54 MB** release binary. It launches to a clean, zero-sound empty project ready for composing, with optional built-in demos and the **Midnight Synth Lab** hardware console.

---

## Features

### Built-In Pure-Rust Instruments (43 Handcrafted Presets)
- **Midnight Synth Lab** (8 voices): Original 2-bay hardware console (`Synth Lab`) with **Obsidian / Analog Amber / Nocturne** dark studio themes, live 64-sample oscilloscope, XY Morph Pad with **Hold** latch & macro range mapping, **Multimode ZDF Filter** (`LP`/`BP`/`HP`/`Notch`) + Analog Drive, onboard **Stereo Chorus & Ping-Pong Delay**, tabbed AMP/MOD envelopes, audio-rate LFO (`0.1–1000 Hz`), clickable 2-octave keyboard, **16 original patches**, **Patch Mutator**, 7 riff sequences, and 60-second stereo capture.
- **PolySynth** (16 voices): Dual PolyBLEP oscillators + 5-voice stereo SuperSaw, sub-oscillator, noise, Cytomic Zero-Delay Feedback SVF with drive, dual exponential ADSRs with live curve preview, LFO modulation, portamento glide, and **16 presets** (*Neon Supersaw*, *Warm Analog Pad*, *Acid 303 Bass*, *Cyber Bass*, *Reese Bass*, *Lo-Fi Dusty Keys*, etc.).
- **FM / Karplus-Strong Hybrid** (12 voices): Switch between **4-Operator FM Synthesis** (4 classic algorithms) and **Karplus-Strong Physical String Modeling** (interactive pluck-position comb filter + body resonance) with **8 presets** (*DX Electric Piano*, *Crystal FM Bell*, *Nylon Acoustic Guitar*, *Concert Harp*, *Japanese Koto*, etc.).
- **8-Voice Analog-Modeled + Custom WAV Drum Engine**: Kick, Snare, Clap, Closed Hat, Open Hat (with hi-hat choke group), Tom, Rimshot, Perc, **3 kit presets** (*808 Punch*, *Lo-Fi Dusty Kit*, *Synthwave Linndrum*), and 1-click custom WAV one-shot sample loading per pad (`📂 WAV`).

### Studio DSP Effects Suite
- **4-Band Parametric EQ + HPF** with an interactive frequency response graph (drag colored band nodes directly on the curve; scroll wheel adjusts `Q`).
- **Dynamics Compressor** with soft knee and stereo-linked detection.
- **1-Click Mastering Presets**: Instant master bus curves & limiter tuning (*Transparent Clean*, *Midnight Warm*, *Club Punch*, *Lo-Fi Vinyl*).
- **Silence-Aware FX Auto-Sleep**: Automatically bypasses idle track/send FX DSP tails after silence threshold (`Zzz` HUD indicator) with zero-click instant wake on note/audio input.
- **Algorithmic Stereo Reverb** with pre-delay and optional **octave-up Shimmer**.
- **Tempo-Synced Ping-Pong Tape Delay** (`1/16`, `1/8`, `1/8.`, `1/4`, `1/4.`, `1/2`, or Free ms).
- **Saturator**: Warm Tape, Tube Drive, and Lo-Fi Bitcrusher.
- **Quadrature Stereo Chorus** for lush stereo widening.

### Workflow & Creative Music Tools
- **Arrangement Timeline**: Multi-track canvas, draggable loop bar, live MIDI/drum/mipmap-waveform clip previews with seamless pattern loop ghosting, 8-color track palette picker, clip split/duplicate/resize, **Automation Lanes** (`Volume`, `Pan`, `FilterCutoff`, `SendReverb`, `SendDelay`), and **Track Freeze (`Frz`)** to compact `i16` RAM cache.
- **Scale-Locked Piano Roll**: 12 musical scales, Chord Stamp (`Major`..`Min9`), Quantize, Humanize, Strum, Arpeggiator (`Up`, `Down`, `Up-Down`, `Pulse`), Scale Mutate, Octave shift, live audition, and synchronized Velocity Lane.
- **Polyrhythmic Euclidean Drum Sequencer**: Independent `4..32` step lengths per lane, Bjorklund Euclidean generator (`N / K / Rot`), per-step probability (`25%..100%`), swing, and custom pad WAV loader.
- **Audio Lab, YIN Tuner & Chord Studio**: 48-band FFT Spectrum Analyzer (20 Hz – 20 kHz), Zero-Crossing Stereo Oscilloscope, Lissajous Phase Vectorscope, K-weighted LUFS meter, zero-alloc **YIN Chromatic Pitch Tuner**, and 1-click 8-style **Chord Progression Builder**.
- **Live MIDI Recording (`● Rec`), Hardware MIDI & QWERTY Piano**: Play and overdub MIDI live from any connected hardware MIDI controller (Linux ALSA Sequencer, macOS CoreMIDI, Windows WinMM MIDI — zero `-dev` headers) or your computer keyboard (`Z..M` / `Q..U`).
- **Smart Resource Optimization**: Auto-detects constrained-memory systems (Linux `/proc/meminfo`, macOS `sysctlbyname("hw.memsize")`, Windows `GlobalMemoryStatusEx`, or `--eco`) to enable 30fps Eco mode and tighter undo history, backed by silence FX auto-sleep and compact `i16` audio assets.
- **Pure-Rust File I/O**: `.midnight` JSON project save/load (64-step Undo/Redo), WAV import/export (`16-bit TPDF dither`, `24-bit TPDF`, `32-bit float`), Standard MIDI `.mid` Type 0/1 import & Type 1 export.
- **4 Built-In Demo Tracks**: *Midnight Skyline (Synthwave)*, *Rainy Rooftop (Lo-Fi Chill)*, *Euclidean Poly-Pulse*, and *Velvet Strings & Harp*.

---

## Verified Performance Benchmarks

Measured on Linux x86_64 via `scripts/verify_midnight.py`:

| Metric | Measured Result |
|---|---|
| Release Binary Size (`target/release/midnight-daw`) | **7.54 MB** (stripped, thin-LTO) |
| Audio Thread Heap Allocations (`zero_alloc` + `engine_zero_alloc`) | **0 allocs / 0 deallocs** across 500 blocks |
| 16-Track PolySynth+Chorus Stress Benchmark | **8.1x real-time** (`5.31 MB` RSS) |
| Demo Offline Bounce Speeds | **24.1x – 33.8x real-time** |
| Live Wayland/OpenGL GUI Memory (`--smoke-test-gui` / `--eco`) | **39.05 MB** Private Dirty / **108.95 MB** VmRSS (`peak_l_db=-96.00` zero sound; **32.95 MB** Private Dirty in explicit `--eco`) |
| Live Audio & Hardware MIDI Probe (`--check-audio`) | **PulseAudio / PipeWire open/write/close OK**, **ALSA Sequencer MIDI In Ready** |
| Workspace Tests & Lints | **44/44 tests passing**, **0 clippy warnings** (`-D warnings`) |

---

## Quick Start (Linux, macOS, Windows)

Zero `-dev` system libraries or C++ SDK headers are required on any platform — MidnightDAW dynamically loads native audio & MIDI libraries at runtime and renders its GUI via OpenGL (`glow`):

- **Linux**: PulseAudio/PipeWire (`libpulse-simple.so.0`) → ALSA (`libasound.so.2`), Hardware MIDI via ALSA Sequencer (`libasound.so.2`)
- **macOS**: CoreAudio AudioQueue (`AudioToolbox.framework`), Hardware MIDI via CoreMIDI (`CoreMIDI.framework`)
- **Windows**: WASAPI Shared (`ole32.dll`) → WinMM (`winmm.dll`), Hardware MIDI via WinMM (`winmm.dll`)

```bash
# Run the interactive Studio GUI (pass --eco to force 30fps Eco Mode)
cargo run --release --bin midnight-daw
./target/release/midnight-daw --eco

# Probe available platform audio backends, live stream open/write/close, and hardware MIDI
./target/release/midnight-daw --check-audio

# Run 16-track DSP & memory benchmark
./target/release/midnight-daw --benchmark

# Bounce a built-in demo directly to WAV (headlessly)
./target/release/midnight-daw --render-demo skyline --out skyline.wav

# Run the full test suite & Python acoustic/GUI QA suite
cargo test --workspace
python3 scripts/verify_midnight.py
```

---

## Keyboard & Mouse Shortcuts

- `Space`: Play / Pause
- `L`: Toggle Loop
- `K`: Toggle On-Screen / QWERTY Musical Keyboard
- `Z..M` / `Q..U`: Play 2-octave live notes (`[` / `]` shifts octave)
- `● Rec` + `Play`: Live MIDI overdub recording into selected track
- `Ctrl+Z` / `Ctrl+Y` (`Cmd+Z` / `Cmd+Shift+Z` on macOS): Undo / Redo
- **Knobs & Faders**: Vertical drag (`Shift` = fine control, `Double-click` = reset)
- **EQ Graph**: Drag colored band dots to adjust Frequency & Gain; scroll wheel over a dot adjusts `Q`

---

## Workspace Architecture

```
crates/midnight-dsp     # Pure-Rust zero-allocation DSP, synths, FX, FFT, metering
crates/midnight-model   # Project model, music theory, i16+mipmap audio, WAV/MIDI I/O, demos
crates/midnight-engine  # Lock-free SPSC ring buffer, RenderGraph, offline bounce, dynamic audio I/O
crates/midnight-ui      # Studio GUI (`midnight-daw` binary via eframe/egui glow)
```

## License

Dual-licensed under [MIT](LICENSE) or Apache-2.0.
