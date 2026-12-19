//! Pure-Rust Standard MIDI File (`.mid`) Type 0 & Type 1 reader and Type 1 writer.

use std::collections::HashMap;
use std::path::Path;

use crate::project::{ClipContent, MidiNote, Project, TrackKind};
use crate::time::PPQ;

fn write_vlq(out: &mut Vec<u8>, mut value: u32) {
    let mut buf = [0_u8; 5];
    let mut len = 0;
    buf[len] = (value & 0x7F) as u8;
    len += 1;
    value >>= 7;
    while value > 0 {
        buf[len] = ((value & 0x7F) as u8) | 0x80;
        len += 1;
        value >>= 7;
    }
    for i in (0..len).rev() {
        out.push(buf[i]);
    }
}

fn read_vlq(data: &[u8], pos: &mut usize) -> Result<u32, String> {
    let mut value = 0_u32;
    for _ in 0..4 {
        if *pos >= data.len() {
            return Err("Unexpected EOF reading MIDI VLQ".to_string());
        }
        let b = data[*pos];
        *pos += 1;
        value = (value << 7) | (b & 0x7F) as u32;
        if b & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err("MIDI VLQ exceeded 4 bytes".to_string())
}

fn push_track_chunk(out: &mut Vec<u8>, track_data: &[u8]) {
    out.extend_from_slice(b"MTrk");
    out.extend_from_slice(&(track_data.len() as u32).to_be_bytes());
    out.extend_from_slice(track_data);
}

/// Export all instrument tracks in `project` to a Standard MIDI File (Type 1).
pub fn export_midi_file(project: &Project, path: &Path) -> Result<(), String> {
    let mut midi_tracks: Vec<Vec<u8>> = Vec::new();

    // Track 0: Tempo & Time Signature meta track
    let mut meta = Vec::new();
    let us_per_quarter = (60_000_000.0 / project.bpm.clamp(20.0, 300.0)).round() as u32;
    write_vlq(&mut meta, 0);
    meta.extend_from_slice(&[
        0xFF,
        0x51,
        0x03,
        ((us_per_quarter >> 16) & 0xFF) as u8,
        ((us_per_quarter >> 8) & 0xFF) as u8,
        (us_per_quarter & 0xFF) as u8,
    ]);
    let denom_pow = (project.time_sig.denominator.max(1) as f32).log2().round() as u8;
    write_vlq(&mut meta, 0);
    meta.extend_from_slice(&[
        0xFF,
        0x58,
        0x04,
        project.time_sig.numerator,
        denom_pow,
        24,
        8,
    ]);
    write_vlq(&mut meta, 0);
    meta.extend_from_slice(&[0xFF, 0x2F, 0x00]);
    midi_tracks.push(meta);

    for (track_idx, track) in project.tracks.iter().enumerate() {
        let is_drums = matches!(
            &track.kind,
            TrackKind::Instrument(inst) if matches!(inst.as_ref(), midnight_dsp::synth::InstrumentParams::DrumKit(_))
        );
        if !matches!(track.kind, TrackKind::Instrument(_)) {
            continue;
        }
        let channel = if is_drums {
            9_u8
        } else {
            ((track_idx % 15) as u8) + u8::from((track_idx % 15) >= 9)
        };

        // Collect (tick, priority, status, data1, data2)
        // priority 0 = NoteOff before NoteOn at identical tick
        let mut events: Vec<(u32, u8, u8, u8, u8)> = Vec::new();
        for clip in &track.clips {
            match &clip.content {
                ClipContent::Midi(mc) => {
                    for note in &mc.notes {
                        if note.start_beat >= clip.length_beats {
                            continue;
                        }
                        let abs_start = clip.start_beat + note.start_beat;
                        let abs_end = clip.start_beat
                            + (note.start_beat + note.duration_beats).min(clip.length_beats);
                        let t0 = (abs_start.max(0.0) * PPQ as f64).round() as u32;
                        let t1 = ((abs_end.max(abs_start + 0.05)) * PPQ as f64).round() as u32;
                        let vel = (note.velocity.clamp(0.05, 1.0) * 127.0).round() as u8;
                        events.push((t0, 1, 0x90 | channel, note.pitch & 0x7F, vel.max(1)));
                        events.push((t1, 0, 0x80 | channel, note.pitch & 0x7F, 0));
                    }
                }
                ClipContent::Pattern(pat) => {
                    let steps_total =
                        (clip.length_beats / pat.step_beats.max(0.05)).floor() as usize;
                    for s in 0..steps_total {
                        let beat = clip.start_beat + s as f64 * pat.step_beats;
                        let t0 = (beat.max(0.0) * PPQ as f64).round() as u32;
                        let t1 = t0 + (pat.step_beats * 0.5 * PPQ as f64).round() as u32;
                        for lane in &pat.lanes {
                            let step_idx = s % lane.steps.max(1) as usize;
                            let vel = lane.velocities.get(step_idx).copied().unwrap_or(0);
                            if vel > 0 {
                                let note = lane.pad.default_midi_note();
                                events.push((t0, 1, 0x90 | channel, note, vel.min(127)));
                                events.push((t1, 0, 0x80 | channel, note, 0));
                            }
                        }
                    }
                }
                ClipContent::Audio(_) => {}
            }
        }

        events.sort_by_key(|e| (e.0, e.1, e.3));
        let mut trk = Vec::new();
        // Track Name meta event
        let name_bytes = track.name.as_bytes();
        write_vlq(&mut trk, 0);
        trk.push(0xFF);
        trk.push(0x03);
        write_vlq(&mut trk, name_bytes.len().min(127) as u32);
        trk.extend_from_slice(&name_bytes[..name_bytes.len().min(127)]);

        let mut prev_tick = 0_u32;
        for (tick, _, status, d1, d2) in events {
            let delta = tick.saturating_sub(prev_tick);
            prev_tick = tick;
            write_vlq(&mut trk, delta);
            trk.push(status);
            trk.push(d1);
            trk.push(d2);
        }
        write_vlq(&mut trk, 0);
        trk.extend_from_slice(&[0xFF, 0x2F, 0x00]);
        midi_tracks.push(trk);
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6_u32.to_be_bytes());
    out.extend_from_slice(&1_u16.to_be_bytes()); // Format 1
    out.extend_from_slice(&(midi_tracks.len() as u16).to_be_bytes());
    out.extend_from_slice(&(PPQ as u16).to_be_bytes());
    for trk in &midi_tracks {
        push_track_chunk(&mut out, trk);
    }

    std::fs::write(path, out).map_err(|e| format!("Failed to write MIDI {}: {e}", path.display()))
}

/// Import notes per track from a Standard MIDI File (Format 0 or 1).
pub fn import_midi_file(path: &Path) -> Result<Vec<(String, Vec<MidiNote>)>, String> {
    let data =
        std::fs::read(path).map_err(|e| format!("Failed to read MIDI {}: {e}", path.display()))?;
    if data.len() < 14 || &data[0..4] != b"MThd" {
        return Err("Not a valid Standard MIDI File".to_string());
    }
    let header_len = u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;
    let num_tracks = u16::from_be_bytes(data[10..12].try_into().unwrap()) as usize;
    let division = u16::from_be_bytes(data[12..14].try_into().unwrap());
    if division & 0x8000 != 0 || division == 0 {
        return Err("SMPTE timecode MIDI files are not supported".to_string());
    }
    let ppq = division as f64;

    let mut pos = 8 + header_len;
    let mut imported = Vec::new();
    let mut next_note_id = 1_u64;

    for trk_idx in 0..num_tracks {
        if pos + 8 > data.len() || &data[pos..pos + 4] != b"MTrk" {
            break;
        }
        let trk_len = u32::from_be_bytes(data[pos + 4..pos + 8].try_into().unwrap()) as usize;
        pos += 8;
        let trk_end = (pos + trk_len).min(data.len());
        let trk = &data[pos..trk_end];
        pos = trk_end;

        let mut p = 0_usize;
        let mut abs_tick = 0_u64;
        let mut running_status = 0_u8;
        let mut track_name = format!("MIDI Track {}", trk_idx + 1);
        let mut active: HashMap<(u8, u8), (u64, u8)> = HashMap::new();
        let mut notes = Vec::new();

        while p < trk.len() {
            let delta = read_vlq(trk, &mut p)?;
            abs_tick += delta as u64;
            if p >= trk.len() {
                break;
            }

            let status = if trk[p] & 0x80 != 0 {
                let s = trk[p];
                p += 1;
                if s < 0xF0 {
                    running_status = s;
                }
                s
            } else {
                running_status
            };

            if status == 0xFF {
                if p >= trk.len() {
                    break;
                }
                let meta_type = trk[p];
                p += 1;
                let len = read_vlq(trk, &mut p)? as usize;
                let end = (p + len).min(trk.len());
                if meta_type == 0x03 {
                    if let Ok(s) = std::str::from_utf8(&trk[p..end]) {
                        if !s.trim().is_empty() {
                            track_name = s.trim().to_string();
                        }
                    }
                }
                p = end;
                if meta_type == 0x2F {
                    break;
                }
            } else if status == 0xF0 || status == 0xF7 {
                let len = read_vlq(trk, &mut p)? as usize;
                p = (p + len).min(trk.len());
            } else {
                let kind = status & 0xF0;
                let ch = status & 0x0F;
                let data_len = match kind {
                    0xC0 | 0xD0 => 1,
                    0x80 | 0x90 | 0xA0 | 0xB0 | 0xE0 => 2,
                    _ => break,
                };
                if p + data_len > trk.len() {
                    break;
                }
                let d1 = trk[p];
                let d2 = if data_len == 2 { trk[p + 1] } else { 0 };
                p += data_len;

                if kind == 0x90 && d2 > 0 {
                    active.insert((ch, d1), (abs_tick, d2));
                } else if kind == 0x80 || (kind == 0x90 && d2 == 0) {
                    if let Some((start_tick, vel)) = active.remove(&(ch, d1)) {
                        let dur_ticks = abs_tick
                            .saturating_sub(start_tick)
                            .max((ppq * 0.0625) as u64);
                        notes.push(MidiNote {
                            id: next_note_id,
                            pitch: d1 & 0x7F,
                            start_beat: start_tick as f64 / ppq,
                            duration_beats: dur_ticks as f64 / ppq,
                            velocity: (vel as f32 / 127.0).clamp(0.05, 1.0),
                        });
                        next_note_id += 1;
                    }
                }
            }
        }

        if !notes.is_empty() {
            notes.sort_by(|a, b| {
                a.start_beat
                    .partial_cmp(&b.start_beat)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            imported.push((track_name, notes));
        }
    }

    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demos::{build_demo_project, DemoKind};

    #[test]
    fn midi_export_and_import_roundtrip() {
        let proj = build_demo_project(DemoKind::MidnightSkyline);
        let path = std::env::temp_dir().join("midnight_midi_roundtrip.mid");
        export_midi_file(&proj, &path).unwrap();
        let imported = import_midi_file(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(imported.len() >= 3);
        let total_notes: usize = imported.iter().map(|(_, n)| n.len()).sum();
        assert!(total_notes > 50);
    }
}
