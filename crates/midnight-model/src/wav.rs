//! Pure-Rust zero-dependency WAV reader and writer (16-bit TPDF, 24-bit TPDF, 32-bit float).

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use midnight_dsp::math::TpdfDither;
use midnight_dsp::resampler::resample_mono;

use crate::audio_clip::AudioAsset;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WavBitDepth {
    #[default]
    Pcm16,
    Pcm24,
    Float32,
}

impl WavBitDepth {
    pub const ALL: [Self; 3] = [Self::Pcm16, Self::Pcm24, Self::Float32];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Pcm16 => "16-bit PCM (TPDF Dither)",
            Self::Pcm24 => "24-bit PCM (TPDF Dither)",
            Self::Float32 => "32-bit IEEE Float",
        }
    }
}

/// Write a stereo WAV file using TPDF dithering for 16-bit and 24-bit PCM outputs.
pub fn write_wav_stereo(
    path: &Path,
    sample_rate: u32,
    left: &[f32],
    right: &[f32],
    bit_depth: WavBitDepth,
) -> Result<(), String> {
    let frames = left.len().min(right.len());
    let sr = sample_rate.max(8_000);
    let channels: u16 = 2;

    let (format_tag, bits_per_sample): (u16, u16) = match bit_depth {
        WavBitDepth::Pcm16 => (1, 16),
        WavBitDepth::Pcm24 => (1, 24),
        WavBitDepth::Float32 => (3, 32),
    };

    let bytes_per_sample = (bits_per_sample / 8) as u32;
    let block_align = channels * (bits_per_sample / 8);
    let byte_rate = sr * block_align as u32;
    let data_bytes = (frames as u64)
        .checked_mul(channels as u64 * bytes_per_sample as u64)
        .ok_or_else(|| "WAV file exceeds maximum size".to_string())?;
    let data_size_u32 = u32::try_from(data_bytes)
        .map_err(|_| "WAV data chunk exceeds 4 GiB RIFF limit".to_string())?;
    let riff_size = 36_u32.saturating_add(data_size_u32);

    let file =
        File::create(path).map_err(|e| format!("Failed to create WAV {}: {e}", path.display()))?;
    let mut w = BufWriter::with_capacity(64 * 1024, file);

    // RIFF header
    w.write_all(b"RIFF").map_err(|e| e.to_string())?;
    w.write_all(&riff_size.to_le_bytes())
        .map_err(|e| e.to_string())?;
    w.write_all(b"WAVE").map_err(|e| e.to_string())?;

    // fmt chunk
    w.write_all(b"fmt ").map_err(|e| e.to_string())?;
    w.write_all(&16_u32.to_le_bytes())
        .map_err(|e| e.to_string())?;
    w.write_all(&format_tag.to_le_bytes())
        .map_err(|e| e.to_string())?;
    w.write_all(&channels.to_le_bytes())
        .map_err(|e| e.to_string())?;
    w.write_all(&sr.to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(&byte_rate.to_le_bytes())
        .map_err(|e| e.to_string())?;
    w.write_all(&block_align.to_le_bytes())
        .map_err(|e| e.to_string())?;
    w.write_all(&bits_per_sample.to_le_bytes())
        .map_err(|e| e.to_string())?;

    // data chunk
    w.write_all(b"data").map_err(|e| e.to_string())?;
    w.write_all(&data_size_u32.to_le_bytes())
        .map_err(|e| e.to_string())?;

    let mut dither = TpdfDither::new(0xD174_E816);
    match bit_depth {
        WavBitDepth::Pcm16 => {
            for i in 0..frames {
                let l = dither.quantize_i16(left[i]);
                let r = dither.quantize_i16(right[i]);
                w.write_all(&l.to_le_bytes()).map_err(|e| e.to_string())?;
                w.write_all(&r.to_le_bytes()).map_err(|e| e.to_string())?;
            }
        }
        WavBitDepth::Pcm24 => {
            for i in 0..frames {
                let l = dither.quantize_i24(left[i]).to_le_bytes();
                let r = dither.quantize_i24(right[i]).to_le_bytes();
                w.write_all(&l[0..3]).map_err(|e| e.to_string())?;
                w.write_all(&r[0..3]).map_err(|e| e.to_string())?;
            }
        }
        WavBitDepth::Float32 => {
            for i in 0..frames {
                let l = if left[i].is_finite() { left[i] } else { 0.0 };
                let r = if right[i].is_finite() { right[i] } else { 0.0 };
                w.write_all(&l.to_le_bytes()).map_err(|e| e.to_string())?;
                w.write_all(&r.to_le_bytes()).map_err(|e| e.to_string())?;
            }
        }
    }

    w.flush().map_err(|e| e.to_string())
}

/// Read a RIFF/WAVE file (16/24/32 PCM or 32-bit IEEE Float, mono/stereo) into a compact [`AudioAsset`].
pub fn read_wav_as_asset(
    path: &Path,
    id: u64,
    target_sample_rate: u32,
) -> Result<AudioAsset, String> {
    let file =
        File::open(path).map_err(|e| format!("Failed to open WAV {}: {e}", path.display()))?;
    let mut r = BufReader::new(file);
    let mut raw = Vec::new();
    r.read_to_end(&mut raw)
        .map_err(|e| format!("Failed to read WAV: {e}"))?;

    if raw.len() < 12 || &raw[0..4] != b"RIFF" || &raw[8..12] != b"WAVE" {
        return Err("Not a valid RIFF/WAVE file".to_string());
    }

    let mut pos = 12_usize;
    let mut fmt_tag = 0_u16;
    let mut channels = 0_u16;
    let mut sample_rate = 0_u32;
    let mut bits_per_sample = 0_u16;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= raw.len() {
        let chunk_id = &raw[pos..pos + 4];
        let chunk_size = u32::from_le_bytes(raw[pos + 4..pos + 8].try_into().unwrap()) as usize;
        pos += 8;
        let end = pos.saturating_add(chunk_size).min(raw.len());
        let payload = &raw[pos..end];

        if chunk_id == b"fmt " {
            if payload.len() < 16 {
                return Err("Truncated WAV fmt chunk".to_string());
            }
            fmt_tag = u16::from_le_bytes(payload[0..2].try_into().unwrap());
            channels = u16::from_le_bytes(payload[2..4].try_into().unwrap());
            sample_rate = u32::from_le_bytes(payload[4..8].try_into().unwrap());
            bits_per_sample = u16::from_le_bytes(payload[14..16].try_into().unwrap());
            // Support WAVE_FORMAT_EXTENSIBLE (0xFFFE)
            if fmt_tag == 0xFFFE && payload.len() >= 26 {
                fmt_tag = u16::from_le_bytes(payload[24..26].try_into().unwrap());
            }
        } else if chunk_id == b"data" {
            data_slice = Some(payload);
        }

        pos = end + (chunk_size & 1);
    }

    let data = data_slice.ok_or_else(|| "WAV missing data chunk".to_string())?;
    if channels == 0 || sample_rate == 0 {
        return Err("Invalid WAV fmt header".to_string());
    }

    let ch = channels as usize;
    let bytes_per_sample = match bits_per_sample {
        8 => 1,
        16 => 2,
        24 => 3,
        32 => 4,
        other => return Err(format!("Unsupported WAV bit depth: {other}")),
    };
    let frame_bytes = ch * bytes_per_sample;
    let frames = data.len() / frame_bytes;

    let mut left_f32 = Vec::with_capacity(frames);
    let mut right_f32 = Vec::with_capacity(frames);

    let decode_sample = |slice: &[u8]| -> f32 {
        match (fmt_tag, bits_per_sample) {
            (1, 8) => (slice[0] as f32 - 128.0) / 128.0,
            (1, 16) => i16::from_le_bytes([slice[0], slice[1]]) as f32 / 32768.0,
            (1, 24) => {
                let b0 = slice[0] as i32;
                let b1 = (slice[1] as i32) << 8;
                let b2 = ((slice[2] as i8) as i32) << 16;
                (b0 | b1 | b2) as f32 / 8_388_608.0
            }
            (1, 32) => {
                i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]) as f32
                    / 2_147_483_648.0
            }
            (3, 32) => {
                let v = f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
                if v.is_finite() {
                    v
                } else {
                    0.0
                }
            }
            _ => 0.0,
        }
    };

    if !matches!((fmt_tag, bits_per_sample), (1, 8 | 16 | 24 | 32) | (3, 32)) {
        return Err(format!(
            "Unsupported WAV format tag {fmt_tag} ({bits_per_sample}-bit)"
        ));
    }

    for f in 0..frames {
        let base = f * frame_bytes;
        let l = decode_sample(&data[base..base + bytes_per_sample]);
        let r_ch = if ch >= 2 {
            decode_sample(&data[base + bytes_per_sample..base + 2 * bytes_per_sample])
        } else {
            l
        };
        left_f32.push(l);
        right_f32.push(r_ch);
    }

    let (final_l, final_r, final_sr) =
        if target_sample_rate > 0 && sample_rate != target_sample_rate {
            (
                resample_mono(&left_f32, sample_rate, target_sample_rate),
                resample_mono(&right_f32, sample_rate, target_sample_rate),
                target_sample_rate,
            )
        } else {
            (left_f32, right_f32, sample_rate)
        };

    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Audio")
        .to_string();
    Ok(AudioAsset::from_stereo_f32(
        id, name, final_sr, &final_l, &final_r,
    ))
}

#[cfg(test)]
mod tests {
    use core::f32::consts::TAU;

    use super::*;

    #[test]
    fn wav_write_and_read_roundtrip_16_24_32() {
        let sr = 48_000_u32;
        let l: Vec<f32> = (0..4800)
            .map(|i| 0.5 * (TAU * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let r: Vec<f32> = (0..4800)
            .map(|i| 0.3 * (TAU * 660.0 * i as f32 / sr as f32).sin())
            .collect();

        for depth in WavBitDepth::ALL {
            let path = std::env::temp_dir().join(format!("midnight_wav_test_{:?}.wav", depth));
            write_wav_stereo(&path, sr, &l, &r, depth).unwrap();
            let asset = read_wav_as_asset(&path, 1, sr).unwrap();
            let _ = std::fs::remove_file(&path);
            assert_eq!(asset.frame_count(), 4800);
            assert_eq!(asset.sample_rate, sr);
            assert!(!asset.peak_mipmap.is_empty());
        }
    }
}
