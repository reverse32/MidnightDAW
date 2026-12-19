//! Pure-Rust Zero-`-dev`-Header Hardware MIDI Input:
//! - Linux: ALSA Sequencer (`libasound.so.2`)
//! - macOS: CoreMIDI (`CoreMIDI.framework` + `CoreFoundation.framework`)
//! - Windows: WinMM MIDI (`winmm.dll`)

use crate::spsc::SpscConsumer;

#[derive(Clone, Copy, Debug)]
pub struct MidiInputEvent {
    pub note: u8,
    pub velocity: f32,
    pub is_note_on: bool,
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn decode_short_midi_note(status: u8, data1: u8, data2: u8) -> Option<MidiInputEvent> {
    let msg = status & 0xF0;
    if msg == 0x90 || msg == 0x80 {
        let is_on = msg == 0x90 && data2 > 0;
        let vel = (data2 as f32 / 127.0).clamp(0.05, 1.0);
        Some(MidiInputEvent {
            note: data1 & 0x7F,
            velocity: vel,
            is_note_on: is_on,
        })
    } else {
        None
    }
}

// ============================================================================
// Linux: ALSA Sequencer (`libasound.so.2`)
// ============================================================================
#[cfg(target_os = "linux")]
mod platform {
    use core::ffi::{c_char, c_int, c_uint, c_void};
    use std::ffi::CString;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use libloading::{Library, Symbol};

    use super::MidiInputEvent;
    use crate::spsc::{spsc_channel, SpscConsumer, SpscProducer};

    const SND_SEQ_OPEN_INPUT: c_int = 2;
    const SND_SEQ_NONBLOCK: c_int = 1;
    const SND_SEQ_PORT_CAP_WRITE: c_uint = 1 << 1;
    const SND_SEQ_PORT_CAP_SUBS_WRITE: c_uint = 1 << 6;
    const SND_SEQ_PORT_TYPE_MIDI_GENERIC: c_uint = 1 << 1;
    const SND_SEQ_PORT_TYPE_APPLICATION: c_uint = 1 << 20;
    const SND_SEQ_EVENT_NOTEON: u8 = 6;
    const SND_SEQ_EVENT_NOTEOFF: u8 = 7;

    #[repr(C)]
    struct SndSeqEvNote {
        channel: u8,
        note: u8,
        velocity: u8,
        off_velocity: u8,
        duration: u32,
    }

    #[repr(C)]
    union SndSeqEventData {
        note: core::mem::ManuallyDrop<SndSeqEvNote>,
        raw: [u8; 12],
    }

    #[repr(C)]
    struct SndSeqEvent {
        ev_type: u8,
        flags: u8,
        tag: u8,
        queue: u8,
        time: [u8; 8],
        source: [u8; 2],
        dest: [u8; 2],
        data: SndSeqEventData,
    }

    type SndSeqOpenFn = unsafe extern "C" fn(
        handle: *mut *mut c_void,
        name: *const c_char,
        streams: c_int,
        mode: c_int,
    ) -> c_int;
    type SndSeqSetClientNameFn =
        unsafe extern "C" fn(seq: *mut c_void, name: *const c_char) -> c_int;
    type SndSeqCreateSimplePortFn = unsafe extern "C" fn(
        seq: *mut c_void,
        name: *const c_char,
        caps: c_uint,
        port_type: c_uint,
    ) -> c_int;
    type SndSeqEventInputPendingFn =
        unsafe extern "C" fn(seq: *mut c_void, fetch_sequencer: c_int) -> c_int;
    type SndSeqEventInputFn =
        unsafe extern "C" fn(seq: *mut c_void, ev: *mut *mut SndSeqEvent) -> c_int;
    type SndSeqCloseFn = unsafe extern "C" fn(seq: *mut c_void) -> c_int;

    struct AlsaSeqHandle {
        _lib: Library,
        seq: *mut c_void,
        pending_fn: SndSeqEventInputPendingFn,
        input_fn: SndSeqEventInputFn,
        close_fn: SndSeqCloseFn,
    }

    unsafe impl Send for AlsaSeqHandle {}

    impl AlsaSeqHandle {
        fn open() -> Result<Self, String> {
            unsafe {
                let lib = Library::new("libasound.so.2")
                    .map_err(|e| format!("libasound.so.2 unavailable: {e}"))?;
                let open_fn: Symbol<'_, SndSeqOpenFn> = lib
                    .get(b"snd_seq_open\0")
                    .map_err(|e| format!("snd_seq_open missing: {e}"))?;
                let set_name_fn: Symbol<'_, SndSeqSetClientNameFn> = lib
                    .get(b"snd_seq_set_client_name\0")
                    .map_err(|e| format!("snd_seq_set_client_name missing: {e}"))?;
                let create_port_fn: Symbol<'_, SndSeqCreateSimplePortFn> = lib
                    .get(b"snd_seq_create_simple_port\0")
                    .map_err(|e| format!("snd_seq_create_simple_port missing: {e}"))?;
                let pending_fn: SndSeqEventInputPendingFn = *lib
                    .get::<SndSeqEventInputPendingFn>(b"snd_seq_event_input_pending\0")
                    .map_err(|e| format!("snd_seq_event_input_pending missing: {e}"))?;
                let input_fn: SndSeqEventInputFn = *lib
                    .get::<SndSeqEventInputFn>(b"snd_seq_event_input\0")
                    .map_err(|e| format!("snd_seq_event_input missing: {e}"))?;
                let close_fn: SndSeqCloseFn = *lib
                    .get::<SndSeqCloseFn>(b"snd_seq_close\0")
                    .map_err(|e| format!("snd_seq_close missing: {e}"))?;

                let dev = CString::new("default").unwrap();
                let mut seq: *mut c_void = ptr::null_mut();
                let rc = open_fn(&mut seq, dev.as_ptr(), SND_SEQ_OPEN_INPUT, SND_SEQ_NONBLOCK);
                if rc < 0 || seq.is_null() {
                    return Err(format!("snd_seq_open failed: {rc}"));
                }

                let client_name = CString::new("MidnightDAW").unwrap();
                set_name_fn(seq, client_name.as_ptr());

                let port_name = CString::new("MidnightDAW MIDI In").unwrap();
                let port = create_port_fn(
                    seq,
                    port_name.as_ptr(),
                    SND_SEQ_PORT_CAP_WRITE | SND_SEQ_PORT_CAP_SUBS_WRITE,
                    SND_SEQ_PORT_TYPE_MIDI_GENERIC | SND_SEQ_PORT_TYPE_APPLICATION,
                );
                if port < 0 {
                    close_fn(seq);
                    return Err(format!("snd_seq_create_simple_port failed: {port}"));
                }

                Ok(Self {
                    _lib: lib,
                    seq,
                    pending_fn,
                    input_fn,
                    close_fn,
                })
            }
        }

        fn poll_events(&mut self, tx: &SpscProducer<MidiInputEvent>) {
            unsafe {
                while (self.pending_fn)(self.seq, 1) > 0 {
                    let mut ev_ptr: *mut SndSeqEvent = ptr::null_mut();
                    let rc = (self.input_fn)(self.seq, &mut ev_ptr);
                    if rc < 0 || ev_ptr.is_null() {
                        break;
                    }
                    let ev = &*ev_ptr;
                    if ev.ev_type == SND_SEQ_EVENT_NOTEON || ev.ev_type == SND_SEQ_EVENT_NOTEOFF {
                        let note_ev = &*ev.data.note;
                        let is_on = ev.ev_type == SND_SEQ_EVENT_NOTEON && note_ev.velocity > 0;
                        let vel = (note_ev.velocity as f32 / 127.0).clamp(0.05, 1.0);
                        let _ = tx.try_push(MidiInputEvent {
                            note: note_ev.note & 0x7F,
                            velocity: vel,
                            is_note_on: is_on,
                        });
                    }
                }
            }
        }
    }

    impl Drop for AlsaSeqHandle {
        fn drop(&mut self) {
            if !self.seq.is_null() {
                unsafe {
                    (self.close_fn)(self.seq);
                }
                self.seq = ptr::null_mut();
            }
        }
    }

    pub(super) struct PlatformMidi {
        running: Arc<AtomicBool>,
        join_handle: Option<JoinHandle<()>>,
    }

    impl Drop for PlatformMidi {
        fn drop(&mut self) {
            self.running.store(false, Ordering::SeqCst);
            if let Some(jh) = self.join_handle.take() {
                let _ = jh.join();
            }
        }
    }

    pub(super) fn probe() -> (bool, String) {
        match AlsaSeqHandle::open() {
            Ok(_) => (
                true,
                "ALSA Sequencer 'MidnightDAW MIDI In' ready".to_string(),
            ),
            Err(e) => (false, e),
        }
    }

    pub(super) fn start() -> Result<(SpscConsumer<MidiInputEvent>, PlatformMidi, &'static str), ()>
    {
        let mut seq = AlsaSeqHandle::open().map_err(|_| ())?;
        let (tx, rx) = spsc_channel::<MidiInputEvent>(128);
        let running = Arc::new(AtomicBool::new(true));
        let run_flag = Arc::clone(&running);
        let jh = thread::Builder::new()
            .name("midnight-midi-in".to_string())
            .spawn(move || {
                while run_flag.load(Ordering::Relaxed) {
                    seq.poll_events(&tx);
                    thread::sleep(Duration::from_millis(2));
                }
            })
            .ok();
        Ok((
            rx,
            PlatformMidi {
                running,
                join_handle: jh,
            },
            "ALSA MIDI In",
        ))
    }
}

// ============================================================================
// macOS: CoreMIDI (`CoreMIDI.framework` + `CoreFoundation.framework`)
// ============================================================================
#[cfg(target_os = "macos")]
mod platform {
    use core::ffi::{c_char, c_void};
    use std::ffi::CString;
    use std::ptr;

    use libloading::{Library, Symbol};

    use super::{decode_short_midi_note, MidiInputEvent};
    use crate::spsc::{spsc_channel, SpscConsumer, SpscProducer};

    const COREMIDI_PATH: &str = "/System/Library/Frameworks/CoreMIDI.framework/CoreMIDI";
    const COREFOUNDATION_PATH: &str =
        "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation";
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

    type OSStatus = i32;
    type MIDIClientRef = u32;
    type MIDIPortRef = u32;
    type MIDIEndpointRef = u32;
    type CFStringRef = *const c_void;

    type CFStringCreateWithCStringFn =
        unsafe extern "C" fn(*const c_void, *const c_char, u32) -> CFStringRef;
    type CFReleaseFn = unsafe extern "C" fn(*const c_void);

    type MIDIReadProc = unsafe extern "C" fn(
        pktlist: *const u8,
        read_proc_ref_con: *mut c_void,
        src_conn_ref_con: *mut c_void,
    );

    type MIDIClientCreateFn = unsafe extern "C" fn(
        name: CFStringRef,
        notify_proc: *const c_void,
        notify_ref_con: *mut c_void,
        out_client: *mut MIDIClientRef,
    ) -> OSStatus;
    type MIDIInputPortCreateFn = unsafe extern "C" fn(
        client: MIDIClientRef,
        port_name: CFStringRef,
        read_proc: MIDIReadProc,
        ref_con: *mut c_void,
        out_port: *mut MIDIPortRef,
    ) -> OSStatus;
    type MIDIGetNumberOfSourcesFn = unsafe extern "C" fn() -> usize;
    type MIDIGetSourceFn = unsafe extern "C" fn(source_index: usize) -> MIDIEndpointRef;
    type MIDIPortConnectSourceFn = unsafe extern "C" fn(
        port: MIDIPortRef,
        source: MIDIEndpointRef,
        conn_ref_con: *mut c_void,
    ) -> OSStatus;
    type MIDIPortDisposeFn = unsafe extern "C" fn(port: MIDIPortRef) -> OSStatus;
    type MIDIClientDisposeFn = unsafe extern "C" fn(client: MIDIClientRef) -> OSStatus;

    unsafe extern "C" fn midi_read_proc(
        pktlist: *const u8,
        read_proc_ref_con: *mut c_void,
        _src_conn_ref_con: *mut c_void,
    ) {
        if pktlist.is_null() || read_proc_ref_con.is_null() {
            return;
        }
        let tx = &*(read_proc_ref_con as *const SpscProducer<MidiInputEvent>);
        let num_packets = ptr::read_unaligned(pktlist as *const u32);
        let mut pkt_ptr = pktlist.add(4);

        for _ in 0..num_packets {
            let length = ptr::read_unaligned(pkt_ptr.add(8) as *const u16) as usize;
            let data_ptr = pkt_ptr.add(10);
            let mut idx = 0_usize;
            while idx + 2 < length {
                let status = *data_ptr.add(idx);
                let msg = status & 0xF0;
                if msg == 0x90 || msg == 0x80 {
                    let d1 = *data_ptr.add(idx + 1);
                    let d2 = *data_ptr.add(idx + 2);
                    if let Some(ev) = decode_short_midi_note(status, d1, d2) {
                        let _ = tx.try_push(ev);
                    }
                    idx += 3;
                } else if msg == 0xC0 || msg == 0xD0 {
                    idx += 2;
                } else if msg == 0xA0 || msg == 0xB0 || msg == 0xE0 {
                    idx += 3;
                } else {
                    idx += 1;
                }
            }
            let next_raw = data_ptr.add(length) as usize;
            #[cfg(target_arch = "aarch64")]
            let next_aligned = (next_raw + 3) & !3;
            #[cfg(not(target_arch = "aarch64"))]
            let next_aligned = next_raw;
            pkt_ptr = next_aligned as *const u8;
        }
    }

    pub(super) struct PlatformMidi {
        _midi_lib: Library,
        _cf_lib: Library,
        client: MIDIClientRef,
        port: MIDIPortRef,
        tx_raw: *mut SpscProducer<MidiInputEvent>,
        port_dispose: MIDIPortDisposeFn,
        client_dispose: MIDIClientDisposeFn,
    }

    impl Drop for PlatformMidi {
        fn drop(&mut self) {
            unsafe {
                if self.port != 0 {
                    (self.port_dispose)(self.port);
                    self.port = 0;
                }
                if self.client != 0 {
                    (self.client_dispose)(self.client);
                    self.client = 0;
                }
                if !self.tx_raw.is_null() {
                    drop(Box::from_raw(self.tx_raw));
                    self.tx_raw = ptr::null_mut();
                }
            }
        }
    }

    pub(super) fn probe() -> (bool, String) {
        unsafe {
            let midi_lib = match Library::new(COREMIDI_PATH) {
                Ok(l) => l,
                Err(e) => return (false, format!("CoreMIDI.framework unavailable: {e}")),
            };
            let get_num: Symbol<'_, MIDIGetNumberOfSourcesFn> =
                match midi_lib.get(b"MIDIGetNumberOfSources\0") {
                    Ok(f) => f,
                    Err(e) => return (false, format!("MIDIGetNumberOfSources missing: {e}")),
                };
            let count = get_num();
            (
                true,
                format!("CoreMIDI ready ({count} hardware MIDI source(s) detected)"),
            )
        }
    }

    pub(super) fn start() -> Result<(SpscConsumer<MidiInputEvent>, PlatformMidi, &'static str), ()>
    {
        unsafe {
            let midi_lib = Library::new(COREMIDI_PATH).map_err(|_| ())?;
            let cf_lib = Library::new(COREFOUNDATION_PATH).map_err(|_| ())?;

            let cf_str_new: Symbol<'_, CFStringCreateWithCStringFn> =
                cf_lib.get(b"CFStringCreateWithCString\0").map_err(|_| ())?;
            let cf_release: Symbol<'_, CFReleaseFn> = cf_lib.get(b"CFRelease\0").map_err(|_| ())?;

            let client_create: Symbol<'_, MIDIClientCreateFn> =
                midi_lib.get(b"MIDIClientCreate\0").map_err(|_| ())?;
            let port_create: Symbol<'_, MIDIInputPortCreateFn> =
                midi_lib.get(b"MIDIInputPortCreate\0").map_err(|_| ())?;
            let get_num_sources: Symbol<'_, MIDIGetNumberOfSourcesFn> =
                midi_lib.get(b"MIDIGetNumberOfSources\0").map_err(|_| ())?;
            let get_source: Symbol<'_, MIDIGetSourceFn> =
                midi_lib.get(b"MIDIGetSource\0").map_err(|_| ())?;
            let connect_source: Symbol<'_, MIDIPortConnectSourceFn> =
                midi_lib.get(b"MIDIPortConnectSource\0").map_err(|_| ())?;
            let port_dispose: MIDIPortDisposeFn = *midi_lib
                .get::<MIDIPortDisposeFn>(b"MIDIPortDispose\0")
                .map_err(|_| ())?;
            let client_dispose: MIDIClientDisposeFn = *midi_lib
                .get::<MIDIClientDisposeFn>(b"MIDIClientDispose\0")
                .map_err(|_| ())?;

            let cname = CString::new("MidnightDAW").unwrap();
            let cf_client_name = cf_str_new(ptr::null(), cname.as_ptr(), K_CF_STRING_ENCODING_UTF8);
            let mut client: MIDIClientRef = 0;
            let rc = client_create(cf_client_name, ptr::null(), ptr::null_mut(), &mut client);
            if !cf_client_name.is_null() {
                cf_release(cf_client_name);
            }
            if rc != 0 || client == 0 {
                return Err(());
            }

            let (tx, rx) = spsc_channel::<MidiInputEvent>(128);
            let tx_raw = Box::into_raw(Box::new(tx));

            let pname = CString::new("MidnightDAW MIDI In").unwrap();
            let cf_port_name = cf_str_new(ptr::null(), pname.as_ptr(), K_CF_STRING_ENCODING_UTF8);
            let mut port: MIDIPortRef = 0;
            let prc = port_create(
                client,
                cf_port_name,
                midi_read_proc,
                tx_raw as *mut c_void,
                &mut port,
            );
            if !cf_port_name.is_null() {
                cf_release(cf_port_name);
            }
            if prc != 0 || port == 0 {
                client_dispose(client);
                drop(Box::from_raw(tx_raw));
                return Err(());
            }

            let num_sources = get_num_sources();
            for i in 0..num_sources {
                let src = get_source(i);
                if src != 0 {
                    let _ = connect_source(port, src, ptr::null_mut());
                }
            }

            Ok((
                rx,
                PlatformMidi {
                    _midi_lib: midi_lib,
                    _cf_lib: cf_lib,
                    client,
                    port,
                    tx_raw,
                    port_dispose,
                    client_dispose,
                },
                "CoreMIDI In",
            ))
        }
    }
}

// ============================================================================
// Windows: WinMM MIDI (`winmm.dll`)
// ============================================================================
#[cfg(target_os = "windows")]
mod platform {
    use core::ffi::c_void;
    use std::ptr;

    use libloading::{Library, Symbol};

    use super::{decode_short_midi_note, MidiInputEvent};
    use crate::spsc::{spsc_channel, SpscConsumer, SpscProducer};

    const CALLBACK_FUNCTION: u32 = 0x0003_0000;
    const MIM_DATA: u32 = 0x03C3;

    type MidiInProc = unsafe extern "system" fn(
        hmi: *mut c_void,
        w_msg: u32,
        dw_instance: usize,
        dw_param1: usize,
        dw_param2: usize,
    );

    type MidiInGetNumDevsFn = unsafe extern "system" fn() -> u32;
    type MidiInOpenFn = unsafe extern "system" fn(
        lphmi: *mut *mut c_void,
        u_device_id: u32,
        dw_callback: usize,
        dw_instance: usize,
        fdw_open: u32,
    ) -> u32;
    type MidiInStartFn = unsafe extern "system" fn(hmi: *mut c_void) -> u32;
    type MidiInStopFn = unsafe extern "system" fn(hmi: *mut c_void) -> u32;
    type MidiInResetFn = unsafe extern "system" fn(hmi: *mut c_void) -> u32;
    type MidiInCloseFn = unsafe extern "system" fn(hmi: *mut c_void) -> u32;

    unsafe extern "system" fn midi_in_proc(
        _hmi: *mut c_void,
        w_msg: u32,
        dw_instance: usize,
        dw_param1: usize,
        _dw_param2: usize,
    ) {
        if w_msg != MIM_DATA || dw_instance == 0 {
            return;
        }
        let tx = &*(dw_instance as *const SpscProducer<MidiInputEvent>);
        let status = (dw_param1 & 0xFF) as u8;
        let data1 = ((dw_param1 >> 8) & 0xFF) as u8;
        let data2 = ((dw_param1 >> 16) & 0xFF) as u8;
        if let Some(ev) = decode_short_midi_note(status, data1, data2) {
            let _ = tx.try_push(ev);
        }
    }

    pub(super) struct PlatformMidi {
        _lib: Library,
        handle: *mut c_void,
        tx_raw: *mut SpscProducer<MidiInputEvent>,
        stop_fn: MidiInStopFn,
        reset_fn: MidiInResetFn,
        close_fn: MidiInCloseFn,
    }

    impl Drop for PlatformMidi {
        fn drop(&mut self) {
            unsafe {
                if !self.handle.is_null() {
                    let _ = (self.stop_fn)(self.handle);
                    let _ = (self.reset_fn)(self.handle);
                    let _ = (self.close_fn)(self.handle);
                    self.handle = ptr::null_mut();
                }
                if !self.tx_raw.is_null() {
                    drop(Box::from_raw(self.tx_raw));
                    self.tx_raw = ptr::null_mut();
                }
            }
        }
    }

    pub(super) fn probe() -> (bool, String) {
        unsafe {
            let lib = match Library::new("winmm.dll") {
                Ok(l) => l,
                Err(e) => return (false, format!("winmm.dll unavailable: {e}")),
            };
            let get_num: Symbol<'_, MidiInGetNumDevsFn> = match lib.get(b"midiInGetNumDevs\0") {
                Ok(f) => f,
                Err(e) => return (false, format!("midiInGetNumDevs missing: {e}")),
            };
            let count = get_num();
            (
                count > 0,
                format!("WinMM MIDI ({count} input device(s) detected)"),
            )
        }
    }

    pub(super) fn start() -> Result<(SpscConsumer<MidiInputEvent>, PlatformMidi, &'static str), ()>
    {
        unsafe {
            let lib = Library::new("winmm.dll").map_err(|_| ())?;
            let get_num: Symbol<'_, MidiInGetNumDevsFn> =
                lib.get(b"midiInGetNumDevs\0").map_err(|_| ())?;
            let open_fn: Symbol<'_, MidiInOpenFn> = lib.get(b"midiInOpen\0").map_err(|_| ())?;
            let start_fn: Symbol<'_, MidiInStartFn> = lib.get(b"midiInStart\0").map_err(|_| ())?;
            let stop_fn: MidiInStopFn =
                *lib.get::<MidiInStopFn>(b"midiInStop\0").map_err(|_| ())?;
            let reset_fn: MidiInResetFn =
                *lib.get::<MidiInResetFn>(b"midiInReset\0").map_err(|_| ())?;
            let close_fn: MidiInCloseFn =
                *lib.get::<MidiInCloseFn>(b"midiInClose\0").map_err(|_| ())?;

            let count = get_num();
            if count == 0 {
                return Err(());
            }

            let (tx, rx) = spsc_channel::<MidiInputEvent>(128);
            let tx_raw = Box::into_raw(Box::new(tx));

            let mut opened: *mut c_void = ptr::null_mut();
            for dev_id in 0..count {
                let mut h: *mut c_void = ptr::null_mut();
                let rc = open_fn(
                    &mut h,
                    dev_id,
                    midi_in_proc as *const () as usize,
                    tx_raw as usize,
                    CALLBACK_FUNCTION,
                );
                if rc == 0 && !h.is_null() {
                    opened = h;
                    break;
                }
            }
            if opened.is_null() {
                drop(Box::from_raw(tx_raw));
                return Err(());
            }

            if start_fn(opened) != 0 {
                close_fn(opened);
                drop(Box::from_raw(tx_raw));
                return Err(());
            }

            Ok((
                rx,
                PlatformMidi {
                    _lib: lib,
                    handle: opened,
                    tx_raw,
                    stop_fn,
                    reset_fn,
                    close_fn,
                },
                "WinMM MIDI In",
            ))
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod platform {
    use super::MidiInputEvent;
    use crate::spsc::SpscConsumer;

    pub(super) struct PlatformMidi;

    pub(super) fn probe() -> (bool, String) {
        (
            false,
            "Hardware MIDI not implemented on this OS".to_string(),
        )
    }

    pub(super) fn start() -> Result<(SpscConsumer<MidiInputEvent>, PlatformMidi, &'static str), ()>
    {
        Err(())
    }
}

pub fn probe_midi_input() -> (bool, String) {
    platform::probe()
}

/// Non-blocking hardware MIDI input handle (gracefully disabled if platform MIDI is unavailable).
pub struct MidiInputHandle {
    rx: Option<SpscConsumer<MidiInputEvent>>,
    _platform: Option<platform::PlatformMidi>,
    pub available: bool,
    pub status_label: &'static str,
}

impl MidiInputHandle {
    pub fn start() -> Self {
        match platform::start() {
            Ok((rx, plat, label)) => Self {
                rx: Some(rx),
                _platform: Some(plat),
                available: true,
                status_label: label,
            },
            Err(()) => Self {
                rx: None,
                _platform: None,
                available: false,
                status_label: "No HW MIDI",
            },
        }
    }

    pub fn poll_event(&self) -> Option<MidiInputEvent> {
        self.rx.as_ref()?.try_pop()
    }
}
