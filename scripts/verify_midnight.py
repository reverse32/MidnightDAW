#!/usr/bin/env python3
"""End-to-end acoustic, performance, memory, and live GUI verification for MidnightDAW."""

import math
import os
import re
import struct
import subprocess
import sys
import wave

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "target", "release", "midnight-daw")
QA_DIR = "/tmp/midnight_qa"


def run(cmd):
    res = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, check=False)
    if res.returncode != 0:
        print(res.stdout)
        print(res.stderr, file=sys.stderr)
        raise SystemExit(f"Command failed ({res.returncode}): {' '.join(cmd)}")
    return res.stdout.strip()


def verify_wav(path):
    with wave.open(path, "rb") as w:
        ch = w.getnchannels()
        sw = w.getsampwidth()
        sr = w.getframerate()
        n = w.getnframes()
        raw = w.readframes(n)

    assert ch == 2 and sw == 2 and sr == 48000, f"Invalid WAV format in {path}"
    samples = struct.unpack(f"<{n * 2}h", raw)
    l = [s / 32768.0 for s in samples[0::2]]
    r = [s / 32768.0 for s in samples[1::2]]

    peak = max(max(abs(x) for x in l), max(abs(x) for x in r))
    rms = math.sqrt((sum(x * x for x in l) + sum(x * x for x in r)) / (2 * n))
    peak_db = 20.0 * math.log10(max(peak, 1e-9))
    rms_db = 20.0 * math.log10(max(rms, 1e-9))
    dc_l = sum(l) / n
    dc_r = sum(r) / n

    num = sum(a * b for a, b in zip(l, r))
    den = math.sqrt(sum(a * a for a in l) * sum(b * b for b in r))
    corr = num / max(den, 1e-12)

    mid = n // 2
    win = [0.5 * (l[mid + i] + r[mid + i]) * (0.5 - 0.5 * math.cos(2 * math.pi * i / 512)) for i in range(512)]
    bass = sum(abs(sum(win[t] * math.e ** (-2j * math.pi * k * t / 512) for t in range(512))) for k in range(1, 4))
    mids = sum(abs(sum(win[t] * math.e ** (-2j * math.pi * k * t / 512) for t in range(512))) for k in range(4, 24))
    high = sum(abs(sum(win[t] * math.e ** (-2j * math.pi * k * t / 512) for t in range(512))) for k in range(24, 128))

    name = os.path.basename(path)
    print(
        f"  WAV {name:24s} dur={n / sr:5.2f}s peak={peak_db:6.2f}dB rms={rms_db:6.2f}dB "
        f"dc=({dc_l:+.4f},{dc_r:+.4f}) corr={corr:.3f} spec=({bass:.1f}/{mids:.1f}/{high:.1f})"
    )
    assert peak_db <= -0.20, f"Clipping detected in {name}: {peak_db:.2f} dB"
    assert -24.0 <= rms_db <= -6.0, f"Unhealthy RMS in {name}: {rms_db:.2f} dB"
    assert abs(dc_l) < 0.005 and abs(dc_r) < 0.005, f"DC offset too high in {name}"
    assert corr < 0.995, f"Stereo collapsed in {name}: corr={corr}"
    assert bass > 0.1 and mids > 0.1 and high > 0.05, f"Spectral gap in {name}"


def main():
    assert os.path.isfile(BIN), f"Release binary missing: {BIN}"
    size_mb = os.path.getsize(BIN) / (1024 * 1024)
    print(f"[1/4] Binary size: {size_mb:.2f} MB")
    assert size_mb < 15.0, f"Release binary exceeded 15 MB budget: {size_mb:.2f} MB"

    audio_out = run([BIN, "--check-audio"])
    print("[2/4] Audio Probe:\n" + audio_out)
    assert "PulseAudio / PipeWire" in audio_out and "available=true" in audio_out
    assert "Live audio open/write/close: OK" in audio_out, f"Live audio check failed: {audio_out}"
    assert "Hardware MIDI Input:" in audio_out, f"Hardware MIDI probe missing: {audio_out}"

    bench_out = run([BIN, "--benchmark"])
    print("[3/4] 16-Track Benchmark:\n" + bench_out)
    m_rt = re.search(r"\(([0-9.]+)x RT\)", bench_out)
    m_rss = re.search(r"Process VmRSS = ([0-9.]+) MB", bench_out)
    assert m_rt and m_rss, f"Failed to parse benchmark output: {bench_out}"
    rt = float(m_rt.group(1))
    rss = float(m_rss.group(1))
    assert rt >= 8.0, f"16-track speedup below 8.0x RT: {rt}x"
    assert rss < 25.0, f"Headless RSS exceeded 25 MB: {rss} MB"

    os.makedirs(QA_DIR, exist_ok=True)
    print("[4/4] Demo WAV Acoustic Audit & GUI Smoke Test:")
    for demo in ["skyline", "lofi", "euclidean", "strings"]:
        wav_path = os.path.join(QA_DIR, f"{demo}.wav")
        render_out = run([BIN, "--render-demo", demo, "--out", wav_path])
        print(" ", render_out)
        verify_wav(wav_path)

    gui_out = run([BIN, "--smoke-test-gui"])
    print(" ", gui_out)
    ok_lines = [ln for ln in gui_out.splitlines() if ln.startswith("GUI_SMOKE_TEST_OK")]
    assert len(ok_lines) == 1, f"Expected single GUI_SMOKE_TEST_OK line, got: {ok_lines}"

    m_pd = re.search(r"PrivateDirty=([0-9.]+)MB", gui_out)
    assert m_pd and float(m_pd.group(1)) < 80.0, f"PrivateDirty too high: {gui_out}"

    eco_gui_out = run([BIN, "--smoke-test-gui", "--eco"])
    print(" ", eco_gui_out)
    eco_ok = [ln for ln in eco_gui_out.splitlines() if ln.startswith("GUI_SMOKE_TEST_OK")]
    assert len(eco_ok) == 1, f"Expected single GUI_SMOKE_TEST_OK line for --eco, got: {eco_ok}"
    assert "eco=true" in eco_gui_out, f"Expected eco=true in --eco smoke test: {eco_gui_out}"
    m_eco_pd = re.search(r"PrivateDirty=([0-9.]+)MB", eco_gui_out)
    assert m_eco_pd and float(m_eco_pd.group(1)) < 80.0, f"Eco PrivateDirty too high: {eco_gui_out}"

    print("\nALL MIDNIGHTDAW END-TO-END QA CHECKS PASSED!")


if __name__ == "__main__":
    main()
