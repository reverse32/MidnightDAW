//! Zero-`-dev`-header dynamic audio output backends:
//! - Linux: PulseAudio/PipeWire (`libpulse-simple.so.0`), ALSA (`libasound.so.2`)
//! - macOS: CoreAudio AudioQueue (`AudioToolbox.framework`)
//! - Windows: WASAPI Shared (`ole32.dll`), WinMM (`winmm.dll`)
//! - All platforms: Headless / Null

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use midnight_dsp::MAX_BLOCK_SIZE;

use crate::graph::{EngineCommand, EngineTelemetry, RenderGraph};
use crate::spsc::{spsc_channel, SpscConsumer, SpscProducer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AudioBackendKind {
    #[default]
    Auto,
    #[cfg(target_os = "linux")]
    PulseAudio,
    #[cfg(target_os = "linux")]
    Alsa,
    #[cfg(target_os = "macos")]
    CoreAudio,
    #[cfg(target_os = "windows")]
    Wasapi,
    #[cfg(target_os = "windows")]
    WinMm,
    Null,
}

impl AudioBackendKind {
    #[cfg(target_os = "linux")]
    pub const ALL: &'static [Self] = &[Self::Auto, Self::PulseAudio, Self::Alsa, Self::Null];

    #[cfg(target_os = "macos")]
    pub const ALL: &'static [Self] = &[Self::Auto, Self::CoreAudio, Self::Null];

    #[cfg(target_os = "windows")]
    pub const ALL: &'static [Self] = &[Self::Auto, Self::Wasapi, Self::WinMm, Self::Null];

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    pub const ALL: &'static [Self] = &[Self::Auto, Self::Null];

    pub const fn name(self) -> &'static str {
        match self {
            #[cfg(target_os = "linux")]
            Self::Auto => "Auto (PipeWire/Pulse -> ALSA)",
            #[cfg(target_os = "macos")]
            Self::Auto => "Auto (CoreAudio)",
            #[cfg(target_os = "windows")]
            Self::Auto => "Auto (WASAPI -> WinMM)",
            #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
            Self::Auto => "Auto (Null)",

            #[cfg(target_os = "linux")]
            Self::PulseAudio => "PulseAudio / PipeWire",
            #[cfg(target_os = "linux")]
            Self::Alsa => "ALSA (Direct)",
            #[cfg(target_os = "macos")]
            Self::CoreAudio => "CoreAudio (AudioQueue)",
            #[cfg(target_os = "windows")]
            Self::Wasapi => "WASAPI (Shared)",
            #[cfg(target_os = "windows")]
            Self::WinMm => "WinMM (WaveOut)",
            Self::Null => "Headless / Null",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AudioBackendInfo {
    pub kind: AudioBackendKind,
    pub name: &'static str,
    pub available: bool,
    pub detail: String,
}

// ============================================================================
// Linux Backends: PulseAudio/PipeWire (`libpulse-simple.so.0`) & ALSA (`libasound.so.2`)
// ============================================================================
#[cfg(target_os = "linux")]
mod linux {
    use core::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
    use std::ffi::CString;
    use std::ptr;

    use libloading::{Library, Symbol};

    use super::{AudioBackendInfo, AudioBackendKind};

    // --- PulseAudio C ABI definitions (`libpulse-simple.so.0`) ---
    const PA_STREAM_PLAYBACK: c_int = 1;
    const PA_SAMPLE_FLOAT32LE: c_int = 5;

    #[repr(C)]
    struct PaSampleSpec {
        format: c_int,
        rate: u32,
        channels: u8,
    }

    #[repr(C)]
    struct PaBufferAttr {
        maxlength: u32,
        tlength: u32,
        prebuf: u32,
        minreq: u32,
        fragsize: u32,
    }

    type PaSimpleNewFn = unsafe extern "C" fn(
        server: *const c_char,
        name: *const c_char,
        dir: c_int,
        dev: *const c_char,
        stream_name: *const c_char,
        ss: *const PaSampleSpec,
        map: *const c_void,
        attr: *const PaBufferAttr,
        error: *mut c_int,
    ) -> *mut c_void;
    type PaSimpleWriteFn = unsafe extern "C" fn(
        s: *mut c_void,
        data: *const c_void,
        bytes: usize,
        error: *mut c_int,
    ) -> c_int;
    type PaSimpleDrainFn = unsafe extern "C" fn(s: *mut c_void, error: *mut c_int) -> c_int;
    type PaSimpleFreeFn = unsafe extern "C" fn(s: *mut c_void);

    pub(super) struct PulseOutput {
        _lib: Library,
        handle: *mut c_void,
        write_fn: PaSimpleWriteFn,
        drain_fn: PaSimpleDrainFn,
        free_fn: PaSimpleFreeFn,
    }

    unsafe impl Send for PulseOutput {}

    impl PulseOutput {
        pub(super) fn open(sample_rate: u32, buffer_frames: usize) -> Result<Self, String> {
            unsafe {
                let lib = Library::new("libpulse-simple.so.0")
                    .map_err(|e| format!("libpulse-simple.so.0 unavailable: {e}"))?;

                let new_fn: Symbol<'_, PaSimpleNewFn> = lib
                    .get(b"pa_simple_new\0")
                    .map_err(|e| format!("pa_simple_new missing: {e}"))?;
                let write_fn: PaSimpleWriteFn =
                    *lib.get::<PaSimpleWriteFn>(b"pa_simple_write\0")
                        .map_err(|e| format!("pa_simple_write missing: {e}"))?;
                let drain_fn: PaSimpleDrainFn =
                    *lib.get::<PaSimpleDrainFn>(b"pa_simple_drain\0")
                        .map_err(|e| format!("pa_simple_drain missing: {e}"))?;
                let free_fn: PaSimpleFreeFn = *lib
                    .get::<PaSimpleFreeFn>(b"pa_simple_free\0")
                    .map_err(|e| format!("pa_simple_free missing: {e}"))?;

                let app_name = CString::new("MidnightDAW").unwrap();
                let stream_name = CString::new("Master Stereo Out").unwrap();
                let ss = PaSampleSpec {
                    format: PA_SAMPLE_FLOAT32LE,
                    rate: sample_rate,
                    channels: 2,
                };
                let bytes_per_block = (buffer_frames * 2 * 4) as u32;
                let attr = PaBufferAttr {
                    maxlength: bytes_per_block * 4,
                    tlength: bytes_per_block * 2,
                    prebuf: u32::MAX,
                    minreq: bytes_per_block,
                    fragsize: u32::MAX,
                };
                let mut err: c_int = 0;
                let handle = new_fn(
                    ptr::null(),
                    app_name.as_ptr(),
                    PA_STREAM_PLAYBACK,
                    ptr::null(),
                    stream_name.as_ptr(),
                    &ss,
                    ptr::null(),
                    &attr,
                    &mut err,
                );
                if handle.is_null() {
                    return Err(format!("pa_simple_new failed (err={err})"));
                }
                Ok(Self {
                    _lib: lib,
                    handle,
                    write_fn,
                    drain_fn,
                    free_fn,
                })
            }
        }

        pub(super) fn write_interleaved(&mut self, interleaved: &[f32]) -> Result<(), i32> {
            let mut err: c_int = 0;
            let bytes = std::mem::size_of_val(interleaved);
            let rc = unsafe {
                (self.write_fn)(
                    self.handle,
                    interleaved.as_ptr() as *const c_void,
                    bytes,
                    &mut err,
                )
            };
            if rc < 0 {
                Err(err)
            } else {
                Ok(())
            }
        }
    }

    impl Drop for PulseOutput {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                let mut err: c_int = 0;
                unsafe {
                    (self.drain_fn)(self.handle, &mut err);
                    (self.free_fn)(self.handle);
                }
                self.handle = ptr::null_mut();
            }
        }
    }

    // --- ALSA C ABI definitions (`libasound.so.2`) ---
    const SND_PCM_STREAM_PLAYBACK: c_int = 0;
    const SND_PCM_FORMAT_FLOAT_LE: c_int = 14;
    const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;

    type SndPcmOpenFn = unsafe extern "C" fn(
        pcmp: *mut *mut c_void,
        name: *const c_char,
        stream: c_int,
        mode: c_int,
    ) -> c_int;
    type SndPcmSetParamsFn = unsafe extern "C" fn(
        pcm: *mut c_void,
        format: c_int,
        access: c_int,
        channels: c_uint,
        rate: c_uint,
        soft_resample: c_int,
        latency: c_uint,
    ) -> c_int;
    type SndPcmWriteiFn =
        unsafe extern "C" fn(pcm: *mut c_void, buffer: *const c_void, size: c_ulong) -> c_long;
    type SndPcmRecoverFn =
        unsafe extern "C" fn(pcm: *mut c_void, err: c_int, silent: c_int) -> c_int;
    type SndPcmCloseFn = unsafe extern "C" fn(pcm: *mut c_void) -> c_int;

    pub(super) struct AlsaOutput {
        _lib: Library,
        handle: *mut c_void,
        writei_fn: SndPcmWriteiFn,
        recover_fn: SndPcmRecoverFn,
        close_fn: SndPcmCloseFn,
    }

    unsafe impl Send for AlsaOutput {}

    impl AlsaOutput {
        pub(super) fn open(sample_rate: u32, buffer_frames: usize) -> Result<Self, String> {
            unsafe {
                let lib = Library::new("libasound.so.2")
                    .map_err(|e| format!("libasound.so.2 unavailable: {e}"))?;
                let open_fn: Symbol<'_, SndPcmOpenFn> = lib
                    .get(b"snd_pcm_open\0")
                    .map_err(|e| format!("snd_pcm_open missing: {e}"))?;
                let set_params_fn: Symbol<'_, SndPcmSetParamsFn> = lib
                    .get(b"snd_pcm_set_params\0")
                    .map_err(|e| format!("snd_pcm_set_params missing: {e}"))?;
                let writei_fn: SndPcmWriteiFn = *lib
                    .get::<SndPcmWriteiFn>(b"snd_pcm_writei\0")
                    .map_err(|e| format!("snd_pcm_writei missing: {e}"))?;
                let recover_fn: SndPcmRecoverFn = *lib
                    .get::<SndPcmRecoverFn>(b"snd_pcm_recover\0")
                    .map_err(|e| format!("snd_pcm_recover missing: {e}"))?;
                let close_fn: SndPcmCloseFn = *lib
                    .get::<SndPcmCloseFn>(b"snd_pcm_close\0")
                    .map_err(|e| format!("snd_pcm_close missing: {e}"))?;

                let dev = CString::new("default").unwrap();
                let mut handle: *mut c_void = ptr::null_mut();
                let rc = open_fn(&mut handle, dev.as_ptr(), SND_PCM_STREAM_PLAYBACK, 0);
                if rc < 0 || handle.is_null() {
                    return Err(format!("snd_pcm_open('default') failed: {rc}"));
                }

                let latency_us =
                    ((buffer_frames as f64 / sample_rate as f64) * 2_000_000.0) as c_uint;
                let prc = set_params_fn(
                    handle,
                    SND_PCM_FORMAT_FLOAT_LE,
                    SND_PCM_ACCESS_RW_INTERLEAVED,
                    2,
                    sample_rate,
                    1,
                    latency_us.max(10_000),
                );
                if prc < 0 {
                    close_fn(handle);
                    return Err(format!("snd_pcm_set_params failed: {prc}"));
                }

                Ok(Self {
                    _lib: lib,
                    handle,
                    writei_fn,
                    recover_fn,
                    close_fn,
                })
            }
        }

        pub(super) fn write_interleaved(
            &mut self,
            interleaved: &[f32],
            frames: usize,
        ) -> Result<bool, i32> {
            let mut xrun = false;
            let mut written = 0_usize;
            while written < frames {
                let ptr = unsafe { interleaved.as_ptr().add(written * 2) as *const c_void };
                let rc =
                    unsafe { (self.writei_fn)(self.handle, ptr, (frames - written) as c_ulong) };
                if rc < 0 {
                    let rec = unsafe { (self.recover_fn)(self.handle, rc as c_int, 1) };
                    if rec < 0 {
                        return Err(rec);
                    }
                    xrun = true;
                } else {
                    written += rc as usize;
                }
            }
            Ok(xrun)
        }
    }

    impl Drop for AlsaOutput {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    (self.close_fn)(self.handle);
                }
                self.handle = ptr::null_mut();
            }
        }
    }

    pub(super) fn probe_platform_backends(out: &mut Vec<AudioBackendInfo>) {
        let pa_res = unsafe { Library::new("libpulse-simple.so.0") };
        out.push(match pa_res {
            Ok(lib) => {
                let has_sym = unsafe { lib.get::<PaSimpleNewFn>(b"pa_simple_new\0").is_ok() };
                AudioBackendInfo {
                    kind: AudioBackendKind::PulseAudio,
                    name: "PulseAudio / PipeWire",
                    available: has_sym,
                    detail: if has_sym {
                        "libpulse-simple.so.0 loaded".to_string()
                    } else {
                        "pa_simple_new symbol missing".to_string()
                    },
                }
            }
            Err(e) => AudioBackendInfo {
                kind: AudioBackendKind::PulseAudio,
                name: "PulseAudio / PipeWire",
                available: false,
                detail: e.to_string(),
            },
        });

        let alsa_res = unsafe { Library::new("libasound.so.2") };
        out.push(match alsa_res {
            Ok(lib) => {
                let has_sym = unsafe { lib.get::<SndPcmOpenFn>(b"snd_pcm_open\0").is_ok() };
                AudioBackendInfo {
                    kind: AudioBackendKind::Alsa,
                    name: "ALSA (Direct)",
                    available: has_sym,
                    detail: if has_sym {
                        "libasound.so.2 loaded".to_string()
                    } else {
                        "snd_pcm_open symbol missing".to_string()
                    },
                }
            }
            Err(e) => AudioBackendInfo {
                kind: AudioBackendKind::Alsa,
                name: "ALSA (Direct)",
                available: false,
                detail: e.to_string(),
            },
        });
    }

    pub(super) fn test_platform_live_audio(
        silence: &[f32],
        frames: usize,
    ) -> Result<&'static str, String> {
        if let Ok(mut pa) = PulseOutput::open(48_000, frames) {
            pa.write_interleaved(silence)
                .map_err(|e| format!("pa_simple_write failed: {e}"))?;
            return Ok("PulseAudio / PipeWire live stream open/write/close OK");
        }
        if let Ok(mut alsa) = AlsaOutput::open(48_000, frames) {
            alsa.write_interleaved(silence, frames)
                .map_err(|e| format!("snd_pcm_writei failed: {e}"))?;
            return Ok("ALSA live stream open/write/close OK");
        }
        Err("Neither PulseAudio/PipeWire nor ALSA stream could open on this host".to_string())
    }
}

// ============================================================================
// macOS Backend: CoreAudio AudioQueue (`AudioToolbox.framework`)
// ============================================================================
#[cfg(target_os = "macos")]
mod macos {
    use core::ffi::c_void;
    use std::ptr;
    use std::thread;
    use std::time::{Duration, Instant};

    use libloading::{Library, Symbol};

    use super::{AudioBackendInfo, AudioBackendKind};
    use crate::spsc::{spsc_channel, SpscConsumer, SpscProducer};

    const AUDIO_TOOLBOX_PATH: &str =
        "/System/Library/Frameworks/AudioToolbox.framework/AudioToolbox";
    const K_AUDIO_FORMAT_LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
    const K_LINEAR_PCM_FORMAT_FLAG_IS_FLOAT: u32 = 1 << 0;
    const K_LINEAR_PCM_FORMAT_FLAG_IS_PACKED: u32 = 1 << 3;
    const NUM_BUFFERS: usize = 3;

    type OSStatus = i32;
    type AudioQueueRef = *mut c_void;
    type AudioQueueBufferRef = *mut AudioQueueBuffer;

    #[repr(C)]
    struct AudioStreamBasicDescription {
        m_sample_rate: f64,
        m_format_id: u32,
        m_format_flags: u32,
        m_bytes_per_packet: u32,
        m_frames_per_packet: u32,
        m_bytes_per_frame: u32,
        m_channels_per_frame: u32,
        m_bits_per_channel: u32,
        m_reserved: u32,
    }

    #[repr(C)]
    struct AudioQueueBuffer {
        m_audio_data_bytes_capacity: u32,
        m_audio_data: *mut c_void,
        m_audio_data_byte_size: u32,
        m_user_data: *mut c_void,
        m_packet_description_capacity: u32,
        m_packet_descriptions: *mut c_void,
        m_packet_description_count: u32,
    }

    type AudioQueueOutputCallback = unsafe extern "C" fn(
        in_user_data: *mut c_void,
        in_aq: AudioQueueRef,
        in_buffer: AudioQueueBufferRef,
    );

    type AudioQueueNewOutputFn = unsafe extern "C" fn(
        in_format: *const AudioStreamBasicDescription,
        in_callback_proc: AudioQueueOutputCallback,
        in_user_data: *mut c_void,
        in_callback_run_loop: *mut c_void,
        in_callback_run_loop_mode: *mut c_void,
        in_flags: u32,
        out_aq: *mut AudioQueueRef,
    ) -> OSStatus;

    type AudioQueueAllocateBufferFn = unsafe extern "C" fn(
        in_aq: AudioQueueRef,
        in_buffer_byte_size: u32,
        out_buffer: *mut AudioQueueBufferRef,
    ) -> OSStatus;

    type AudioQueueEnqueueBufferFn = unsafe extern "C" fn(
        in_aq: AudioQueueRef,
        in_buffer: AudioQueueBufferRef,
        in_num_packet_descs: u32,
        in_packet_descs: *const c_void,
    ) -> OSStatus;

    type AudioQueueStartFn =
        unsafe extern "C" fn(in_aq: AudioQueueRef, in_start_time: *const c_void) -> OSStatus;
    type AudioQueueStopFn =
        unsafe extern "C" fn(in_aq: AudioQueueRef, in_immediate: u8) -> OSStatus;
    type AudioQueueDisposeFn =
        unsafe extern "C" fn(in_aq: AudioQueueRef, in_immediate: u8) -> OSStatus;

    unsafe extern "C" fn aq_output_callback(
        in_user_data: *mut c_void,
        _in_aq: AudioQueueRef,
        in_buffer: AudioQueueBufferRef,
    ) {
        if in_user_data.is_null() || in_buffer.is_null() {
            return;
        }
        let free_tx = &*(in_user_data as *const SpscProducer<usize>);
        let idx = (*in_buffer).m_user_data as usize;
        let _ = free_tx.try_push(idx);
    }

    pub(super) struct CoreAudioOutput {
        _lib: Library,
        queue: AudioQueueRef,
        buffers: [AudioQueueBufferRef; NUM_BUFFERS],
        free_rx: SpscConsumer<usize>,
        cb_tx_raw: *mut SpscProducer<usize>,
        enqueue_fn: AudioQueueEnqueueBufferFn,
        stop_fn: AudioQueueStopFn,
        dispose_fn: AudioQueueDisposeFn,
    }

    unsafe impl Send for CoreAudioOutput {}

    impl CoreAudioOutput {
        pub(super) fn open(sample_rate: u32, buffer_frames: usize) -> Result<Self, String> {
            unsafe {
                let lib = Library::new(AUDIO_TOOLBOX_PATH)
                    .map_err(|e| format!("AudioToolbox.framework unavailable: {e}"))?;

                let new_output_fn: Symbol<'_, AudioQueueNewOutputFn> = lib
                    .get(b"AudioQueueNewOutput\0")
                    .map_err(|e| format!("AudioQueueNewOutput missing: {e}"))?;
                let alloc_fn: Symbol<'_, AudioQueueAllocateBufferFn> = lib
                    .get(b"AudioQueueAllocateBuffer\0")
                    .map_err(|e| format!("AudioQueueAllocateBuffer missing: {e}"))?;
                let enqueue_fn: AudioQueueEnqueueBufferFn = *lib
                    .get::<AudioQueueEnqueueBufferFn>(b"AudioQueueEnqueueBuffer\0")
                    .map_err(|e| format!("AudioQueueEnqueueBuffer missing: {e}"))?;
                let start_fn: Symbol<'_, AudioQueueStartFn> = lib
                    .get(b"AudioQueueStart\0")
                    .map_err(|e| format!("AudioQueueStart missing: {e}"))?;
                let stop_fn: AudioQueueStopFn =
                    *lib.get::<AudioQueueStopFn>(b"AudioQueueStop\0")
                        .map_err(|e| format!("AudioQueueStop missing: {e}"))?;
                let dispose_fn: AudioQueueDisposeFn = *lib
                    .get::<AudioQueueDisposeFn>(b"AudioQueueDispose\0")
                    .map_err(|e| format!("AudioQueueDispose missing: {e}"))?;

                let asbd = AudioStreamBasicDescription {
                    m_sample_rate: sample_rate as f64,
                    m_format_id: K_AUDIO_FORMAT_LINEAR_PCM,
                    m_format_flags: K_LINEAR_PCM_FORMAT_FLAG_IS_FLOAT
                        | K_LINEAR_PCM_FORMAT_FLAG_IS_PACKED,
                    m_bytes_per_packet: 8,
                    m_frames_per_packet: 1,
                    m_bytes_per_frame: 8,
                    m_channels_per_frame: 2,
                    m_bits_per_channel: 32,
                    m_reserved: 0,
                };

                let (free_tx, free_rx) = spsc_channel::<usize>(NUM_BUFFERS + 2);
                let cb_tx_raw = Box::into_raw(Box::new(free_tx));

                let mut queue: AudioQueueRef = ptr::null_mut();
                let rc = new_output_fn(
                    &asbd,
                    aq_output_callback,
                    cb_tx_raw as *mut c_void,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    0,
                    &mut queue,
                );
                if rc != 0 || queue.is_null() {
                    drop(Box::from_raw(cb_tx_raw));
                    return Err(format!("AudioQueueNewOutput failed (OSStatus={rc})"));
                }

                let byte_size = (buffer_frames * 2 * std::mem::size_of::<f32>()) as u32;
                let mut buffers = [ptr::null_mut(); NUM_BUFFERS];
                for (i, slot) in buffers.iter_mut().enumerate() {
                    let arc = alloc_fn(queue, byte_size, slot);
                    if arc != 0 || slot.is_null() {
                        dispose_fn(queue, 1);
                        drop(Box::from_raw(cb_tx_raw));
                        return Err(format!("AudioQueueAllocateBuffer failed (OSStatus={arc})"));
                    }
                    (**slot).m_user_data = i as *mut c_void;
                    (**slot).m_audio_data_byte_size = byte_size;
                    ptr::write_bytes((**slot).m_audio_data as *mut u8, 0, byte_size as usize);
                }

                // Prime CoreAudio with 2 silent buffers; keep the last buffer ready for immediate write.
                for &buf in &buffers[..NUM_BUFFERS - 1] {
                    let erc = enqueue_fn(queue, buf, 0, ptr::null());
                    if erc != 0 {
                        dispose_fn(queue, 1);
                        drop(Box::from_raw(cb_tx_raw));
                        return Err(format!("AudioQueueEnqueueBuffer prime failed ({erc})"));
                    }
                }
                let _ = (*cb_tx_raw).try_push(NUM_BUFFERS - 1);

                let src = start_fn(queue, ptr::null());
                if src != 0 {
                    dispose_fn(queue, 1);
                    drop(Box::from_raw(cb_tx_raw));
                    return Err(format!("AudioQueueStart failed (OSStatus={src})"));
                }

                Ok(Self {
                    _lib: lib,
                    queue,
                    buffers,
                    free_rx,
                    cb_tx_raw,
                    enqueue_fn,
                    stop_fn,
                    dispose_fn,
                })
            }
        }

        pub(super) fn write_interleaved(&mut self, interleaved: &[f32]) -> Result<(), i32> {
            let deadline = Instant::now() + Duration::from_millis(250);
            let idx = loop {
                if let Some(i) = self.free_rx.try_pop() {
                    break i;
                }
                if Instant::now() >= deadline {
                    return Err(-1);
                }
                thread::sleep(Duration::from_micros(500));
            };

            let buf = self.buffers[idx];
            let byte_len = std::mem::size_of_val(interleaved);
            unsafe {
                let copy_bytes = byte_len.min((*buf).m_audio_data_bytes_capacity as usize);
                ptr::copy_nonoverlapping(
                    interleaved.as_ptr() as *const u8,
                    (*buf).m_audio_data as *mut u8,
                    copy_bytes,
                );
                (*buf).m_audio_data_byte_size = copy_bytes as u32;
                let rc = (self.enqueue_fn)(self.queue, buf, 0, ptr::null());
                if rc != 0 {
                    return Err(rc);
                }
            }
            Ok(())
        }
    }

    impl Drop for CoreAudioOutput {
        fn drop(&mut self) {
            unsafe {
                if !self.queue.is_null() {
                    (self.stop_fn)(self.queue, 1);
                    (self.dispose_fn)(self.queue, 1);
                    self.queue = ptr::null_mut();
                }
                if !self.cb_tx_raw.is_null() {
                    drop(Box::from_raw(self.cb_tx_raw));
                    self.cb_tx_raw = ptr::null_mut();
                }
            }
        }
    }

    pub(super) fn probe_platform_backends(out: &mut Vec<AudioBackendInfo>) {
        let ca_res = unsafe { Library::new(AUDIO_TOOLBOX_PATH) };
        out.push(match ca_res {
            Ok(lib) => {
                let has_sym = unsafe {
                    lib.get::<AudioQueueNewOutputFn>(b"AudioQueueNewOutput\0")
                        .is_ok()
                };
                AudioBackendInfo {
                    kind: AudioBackendKind::CoreAudio,
                    name: "CoreAudio (AudioQueue)",
                    available: has_sym,
                    detail: if has_sym {
                        "AudioToolbox.framework loaded".to_string()
                    } else {
                        "AudioQueueNewOutput symbol missing".to_string()
                    },
                }
            }
            Err(e) => AudioBackendInfo {
                kind: AudioBackendKind::CoreAudio,
                name: "CoreAudio (AudioQueue)",
                available: false,
                detail: e.to_string(),
            },
        });
    }

    pub(super) fn test_platform_live_audio(
        silence: &[f32],
        frames: usize,
    ) -> Result<&'static str, String> {
        let mut ca = CoreAudioOutput::open(48_000, frames)?;
        ca.write_interleaved(silence)
            .map_err(|e| format!("AudioQueueEnqueueBuffer failed: {e}"))?;
        Ok("CoreAudio (AudioQueue) live stream open/write/close OK")
    }
}

// ============================================================================
// Windows Backends: WASAPI Shared (`ole32.dll`) & WinMM (`winmm.dll`)
// ============================================================================
#[cfg(target_os = "windows")]
mod windows {
    use core::ffi::c_void;
    use std::ptr;
    use std::thread;
    use std::time::{Duration, Instant};

    use libloading::{Library, Symbol};

    use super::{AudioBackendInfo, AudioBackendKind};

    const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;

    #[repr(C, packed(2))]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    fn stereo_f32_format(sample_rate: u32) -> WaveFormatEx {
        WaveFormatEx {
            w_format_tag: WAVE_FORMAT_IEEE_FLOAT,
            n_channels: 2,
            n_samples_per_sec: sample_rate,
            n_avg_bytes_per_sec: sample_rate * 8,
            n_block_align: 8,
            w_bits_per_sample: 32,
            cb_size: 0,
        }
    }

    // --- WASAPI Shared Mode via `ole32.dll` COM vtables ---
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const CLSID_MM_DEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xBCDE_0395,
        data2: 0xE52F,
        data3: 0x467C,
        data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
    };
    const IID_IMM_DEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xA956_64D2,
        data2: 0x9614,
        data3: 0x4F35,
        data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
    };
    const IID_IAUDIO_CLIENT: Guid = Guid {
        data1: 0x1CB9_AD4C,
        data2: 0xDBFA,
        data3: 0x4C32,
        data4: [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2],
    };
    const IID_IAUDIO_RENDER_CLIENT: Guid = Guid {
        data1: 0xF294_ACFC,
        data2: 0x3146,
        data3: 0x4483,
        data4: [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2],
    };

    const COINIT_MULTITHREADED: u32 = 0x0;
    const CLSCTX_ALL: u32 = 0x17;
    const E_RENDER: u32 = 0;
    const E_CONSOLE: u32 = 0;
    const AUDCLNT_SHAREMODE_SHARED: u32 = 0;
    const AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM: u32 = 0x8000_0000;
    const AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;
    const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;

    type CoInitializeExFn = unsafe extern "system" fn(*mut c_void, u32) -> i32;
    type CoCreateInstanceFn = unsafe extern "system" fn(
        *const Guid,
        *mut c_void,
        u32,
        *const Guid,
        *mut *mut c_void,
    ) -> i32;
    type CoUninitializeFn = unsafe extern "system" fn();

    #[repr(C)]
    struct ComObject {
        vtbl: *const *const c_void,
    }

    unsafe fn com_release(obj: *mut ComObject) {
        if !obj.is_null() {
            let release: unsafe extern "system" fn(*mut ComObject) -> u32 =
                std::mem::transmute(*(*obj).vtbl.add(2));
            release(obj);
        }
    }

    pub(super) struct WasapiOutput {
        _lib: Library,
        co_uninit: Option<CoUninitializeFn>,
        enumerator: *mut ComObject,
        device: *mut ComObject,
        audio_client: *mut ComObject,
        render_client: *mut ComObject,
        buffer_frame_count: u32,
    }

    unsafe impl Send for WasapiOutput {}

    impl WasapiOutput {
        pub(super) fn open(sample_rate: u32, buffer_frames: usize) -> Result<Self, String> {
            unsafe {
                let lib =
                    Library::new("ole32.dll").map_err(|e| format!("ole32.dll unavailable: {e}"))?;
                let co_init: Symbol<'_, CoInitializeExFn> = lib
                    .get(b"CoInitializeEx\0")
                    .map_err(|e| format!("CoInitializeEx missing: {e}"))?;
                let co_create: Symbol<'_, CoCreateInstanceFn> = lib
                    .get(b"CoCreateInstance\0")
                    .map_err(|e| format!("CoCreateInstance missing: {e}"))?;
                let co_uninit_fn: CoUninitializeFn = *lib
                    .get::<CoUninitializeFn>(b"CoUninitialize\0")
                    .map_err(|e| format!("CoUninitialize missing: {e}"))?;

                let hr_init = co_init(ptr::null_mut(), COINIT_MULTITHREADED);
                let co_uninit = if hr_init == 0 || hr_init == 1 {
                    Some(co_uninit_fn)
                } else if hr_init == RPC_E_CHANGED_MODE {
                    None
                } else {
                    return Err(format!(
                        "CoInitializeEx failed (hr=0x{:08X})",
                        hr_init as u32
                    ));
                };

                let mut enumerator_raw: *mut c_void = ptr::null_mut();
                let hr = co_create(
                    &CLSID_MM_DEVICE_ENUMERATOR,
                    ptr::null_mut(),
                    CLSCTX_ALL,
                    &IID_IMM_DEVICE_ENUMERATOR,
                    &mut enumerator_raw,
                );
                if hr < 0 || enumerator_raw.is_null() {
                    if let Some(u) = co_uninit {
                        u();
                    }
                    return Err(format!(
                        "CoCreateInstance(MMDeviceEnumerator) failed (0x{:08X})",
                        hr as u32
                    ));
                }
                let enumerator = enumerator_raw as *mut ComObject;

                let get_default: unsafe extern "system" fn(
                    *mut ComObject,
                    u32,
                    u32,
                    *mut *mut ComObject,
                ) -> i32 = std::mem::transmute(*(*enumerator).vtbl.add(4));
                let mut device: *mut ComObject = ptr::null_mut();
                let hr = get_default(enumerator, E_RENDER, E_CONSOLE, &mut device);
                if hr < 0 || device.is_null() {
                    com_release(enumerator);
                    if let Some(u) = co_uninit {
                        u();
                    }
                    return Err(format!(
                        "GetDefaultAudioEndpoint failed (0x{:08X})",
                        hr as u32
                    ));
                }

                let activate: unsafe extern "system" fn(
                    *mut ComObject,
                    *const Guid,
                    u32,
                    *mut c_void,
                    *mut *mut c_void,
                ) -> i32 = std::mem::transmute(*(*device).vtbl.add(3));
                let mut client_raw: *mut c_void = ptr::null_mut();
                let hr = activate(
                    device,
                    &IID_IAUDIO_CLIENT,
                    CLSCTX_ALL,
                    ptr::null_mut(),
                    &mut client_raw,
                );
                if hr < 0 || client_raw.is_null() {
                    com_release(device);
                    com_release(enumerator);
                    if let Some(u) = co_uninit {
                        u();
                    }
                    return Err(format!(
                        "IMMDevice::Activate(IAudioClient) failed (0x{:08X})",
                        hr as u32
                    ));
                }
                let audio_client = client_raw as *mut ComObject;

                let initialize: unsafe extern "system" fn(
                    *mut ComObject,
                    u32,
                    u32,
                    i64,
                    i64,
                    *const WaveFormatEx,
                    *const Guid,
                ) -> i32 = std::mem::transmute(*(*audio_client).vtbl.add(3));
                let wf = stereo_f32_format(sample_rate);
                let hns_duration =
                    ((buffer_frames as i64 * 3).max(1024) * 10_000_000) / sample_rate as i64;
                let hr = initialize(
                    audio_client,
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                    hns_duration,
                    0,
                    &wf,
                    ptr::null(),
                );
                if hr < 0 {
                    com_release(audio_client);
                    com_release(device);
                    com_release(enumerator);
                    if let Some(u) = co_uninit {
                        u();
                    }
                    return Err(format!(
                        "IAudioClient::Initialize failed (0x{:08X})",
                        hr as u32
                    ));
                }

                let get_buffer_size: unsafe extern "system" fn(*mut ComObject, *mut u32) -> i32 =
                    std::mem::transmute(*(*audio_client).vtbl.add(4));
                let mut buffer_frame_count: u32 = 0;
                let hr = get_buffer_size(audio_client, &mut buffer_frame_count);
                if hr < 0 || buffer_frame_count == 0 {
                    com_release(audio_client);
                    com_release(device);
                    com_release(enumerator);
                    if let Some(u) = co_uninit {
                        u();
                    }
                    return Err(format!(
                        "IAudioClient::GetBufferSize failed (0x{:08X})",
                        hr as u32
                    ));
                }

                let get_service: unsafe extern "system" fn(
                    *mut ComObject,
                    *const Guid,
                    *mut *mut c_void,
                ) -> i32 = std::mem::transmute(*(*audio_client).vtbl.add(14));
                let mut render_raw: *mut c_void = ptr::null_mut();
                let hr = get_service(audio_client, &IID_IAUDIO_RENDER_CLIENT, &mut render_raw);
                if hr < 0 || render_raw.is_null() {
                    com_release(audio_client);
                    com_release(device);
                    com_release(enumerator);
                    if let Some(u) = co_uninit {
                        u();
                    }
                    return Err(format!(
                        "IAudioClient::GetService failed (0x{:08X})",
                        hr as u32
                    ));
                }
                let render_client = render_raw as *mut ComObject;

                let start_fn: unsafe extern "system" fn(*mut ComObject) -> i32 =
                    std::mem::transmute(*(*audio_client).vtbl.add(10));
                let hr = start_fn(audio_client);
                if hr < 0 {
                    com_release(render_client);
                    com_release(audio_client);
                    com_release(device);
                    com_release(enumerator);
                    if let Some(u) = co_uninit {
                        u();
                    }
                    return Err(format!("IAudioClient::Start failed (0x{:08X})", hr as u32));
                }

                Ok(Self {
                    _lib: lib,
                    co_uninit,
                    enumerator,
                    device,
                    audio_client,
                    render_client,
                    buffer_frame_count,
                })
            }
        }

        pub(super) fn write_interleaved(
            &mut self,
            interleaved: &[f32],
            frames: usize,
        ) -> Result<(), i32> {
            let mut written = 0_usize;
            let deadline = Instant::now() + Duration::from_millis(300);

            unsafe {
                let get_padding: unsafe extern "system" fn(*mut ComObject, *mut u32) -> i32 =
                    std::mem::transmute(*(*self.audio_client).vtbl.add(6));
                let get_buffer: unsafe extern "system" fn(
                    *mut ComObject,
                    u32,
                    *mut *mut u8,
                ) -> i32 = std::mem::transmute(*(*self.render_client).vtbl.add(3));
                let release_buffer: unsafe extern "system" fn(*mut ComObject, u32, u32) -> i32 =
                    std::mem::transmute(*(*self.render_client).vtbl.add(4));

                while written < frames {
                    let mut padding: u32 = 0;
                    let hr = get_padding(self.audio_client, &mut padding);
                    if hr < 0 {
                        return Err(hr);
                    }
                    let available = self.buffer_frame_count.saturating_sub(padding) as usize;
                    if available == 0 {
                        if Instant::now() >= deadline {
                            return Err(-1);
                        }
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    let chunk = (frames - written).min(available);
                    let mut dst: *mut u8 = ptr::null_mut();
                    let hr = get_buffer(self.render_client, chunk as u32, &mut dst);
                    if hr < 0 || dst.is_null() {
                        return Err(hr);
                    }
                    let src = interleaved.as_ptr().add(written * 2) as *const u8;
                    ptr::copy_nonoverlapping(src, dst, chunk * 8);
                    let hr = release_buffer(self.render_client, chunk as u32, 0);
                    if hr < 0 {
                        return Err(hr);
                    }
                    written += chunk;
                }
            }
            Ok(())
        }
    }

    impl Drop for WasapiOutput {
        fn drop(&mut self) {
            unsafe {
                if !self.audio_client.is_null() {
                    let stop_fn: unsafe extern "system" fn(*mut ComObject) -> i32 =
                        std::mem::transmute(*(*self.audio_client).vtbl.add(11));
                    let _ = stop_fn(self.audio_client);
                }
                com_release(self.render_client);
                com_release(self.audio_client);
                com_release(self.device);
                com_release(self.enumerator);
                self.render_client = ptr::null_mut();
                self.audio_client = ptr::null_mut();
                self.device = ptr::null_mut();
                self.enumerator = ptr::null_mut();
                if let Some(u) = self.co_uninit.take() {
                    u();
                }
            }
        }
    }

    // --- WinMM (`winmm.dll`) fallback ---
    const WAVE_MAPPER: u32 = u32::MAX;
    const WHDR_DONE: u32 = 0x0000_0001;
    const NUM_WINMM_BUFFERS: usize = 3;

    #[repr(C)]
    struct WaveHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_recorded: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_loops: u32,
        lp_next: *mut WaveHdr,
        reserved: usize,
    }

    type WaveOutOpenFn = unsafe extern "system" fn(
        phwo: *mut *mut c_void,
        u_device_id: u32,
        pwfx: *const WaveFormatEx,
        dw_callback: usize,
        dw_instance: usize,
        fdw_open: u32,
    ) -> u32;
    type WaveOutPrepareHeaderFn =
        unsafe extern "system" fn(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    type WaveOutWriteFn =
        unsafe extern "system" fn(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    type WaveOutUnprepareHeaderFn =
        unsafe extern "system" fn(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    type WaveOutResetFn = unsafe extern "system" fn(hwo: *mut c_void) -> u32;
    type WaveOutCloseFn = unsafe extern "system" fn(hwo: *mut c_void) -> u32;

    pub(super) struct WinMmOutput {
        _lib: Library,
        handle: *mut c_void,
        headers: Vec<Box<WaveHdr>>,
        buffers: Vec<Box<[f32]>>,
        in_flight: [bool; NUM_WINMM_BUFFERS],
        next_idx: usize,
        write_fn: WaveOutWriteFn,
        unprepare_fn: WaveOutUnprepareHeaderFn,
        reset_fn: WaveOutResetFn,
        close_fn: WaveOutCloseFn,
    }

    unsafe impl Send for WinMmOutput {}

    impl WinMmOutput {
        pub(super) fn open(sample_rate: u32, buffer_frames: usize) -> Result<Self, String> {
            unsafe {
                let lib =
                    Library::new("winmm.dll").map_err(|e| format!("winmm.dll unavailable: {e}"))?;
                let open_fn: Symbol<'_, WaveOutOpenFn> = lib
                    .get(b"waveOutOpen\0")
                    .map_err(|e| format!("waveOutOpen missing: {e}"))?;
                let prepare_fn: Symbol<'_, WaveOutPrepareHeaderFn> = lib
                    .get(b"waveOutPrepareHeader\0")
                    .map_err(|e| format!("waveOutPrepareHeader missing: {e}"))?;
                let write_fn: WaveOutWriteFn = *lib
                    .get::<WaveOutWriteFn>(b"waveOutWrite\0")
                    .map_err(|e| format!("waveOutWrite missing: {e}"))?;
                let unprepare_fn: WaveOutUnprepareHeaderFn = *lib
                    .get::<WaveOutUnprepareHeaderFn>(b"waveOutUnprepareHeader\0")
                    .map_err(|e| format!("waveOutUnprepareHeader missing: {e}"))?;
                let reset_fn: WaveOutResetFn = *lib
                    .get::<WaveOutResetFn>(b"waveOutReset\0")
                    .map_err(|e| format!("waveOutReset missing: {e}"))?;
                let close_fn: WaveOutCloseFn = *lib
                    .get::<WaveOutCloseFn>(b"waveOutClose\0")
                    .map_err(|e| format!("waveOutClose missing: {e}"))?;

                let wf = stereo_f32_format(sample_rate);
                let mut handle: *mut c_void = ptr::null_mut();
                let rc = open_fn(&mut handle, WAVE_MAPPER, &wf, 0, 0, 0);
                if rc != 0 || handle.is_null() {
                    return Err(format!("waveOutOpen failed (MMRESULT={rc})"));
                }

                let mut buffers = Vec::with_capacity(NUM_WINMM_BUFFERS);
                let mut headers = Vec::with_capacity(NUM_WINMM_BUFFERS);
                let byte_len = (buffer_frames * 2 * std::mem::size_of::<f32>()) as u32;
                let hdr_size = std::mem::size_of::<WaveHdr>() as u32;

                for _ in 0..NUM_WINMM_BUFFERS {
                    let mut buf = vec![0.0_f32; buffer_frames * 2].into_boxed_slice();
                    let mut hdr = Box::new(WaveHdr {
                        lp_data: buf.as_mut_ptr() as *mut u8,
                        dw_buffer_length: byte_len,
                        dw_bytes_recorded: 0,
                        dw_user: 0,
                        dw_flags: 0,
                        dw_loops: 0,
                        lp_next: ptr::null_mut(),
                        reserved: 0,
                    });
                    let prc = prepare_fn(handle, &mut *hdr, hdr_size);
                    if prc != 0 {
                        for h in &mut headers {
                            unprepare_fn(handle, &mut **h, hdr_size);
                        }
                        close_fn(handle);
                        return Err(format!("waveOutPrepareHeader failed (MMRESULT={prc})"));
                    }
                    buffers.push(buf);
                    headers.push(hdr);
                }

                Ok(Self {
                    _lib: lib,
                    handle,
                    headers,
                    buffers,
                    in_flight: [false; NUM_WINMM_BUFFERS],
                    next_idx: 0,
                    write_fn,
                    unprepare_fn,
                    reset_fn,
                    close_fn,
                })
            }
        }

        pub(super) fn write_interleaved(&mut self, interleaved: &[f32]) -> Result<(), u32> {
            let idx = self.next_idx;
            let deadline = Instant::now() + Duration::from_millis(300);
            while self.in_flight[idx] {
                let flags = unsafe { ptr::read_volatile(&self.headers[idx].dw_flags) };
                if (flags & WHDR_DONE) != 0 {
                    break;
                }
                if Instant::now() >= deadline {
                    return Err(u32::MAX);
                }
                thread::sleep(Duration::from_micros(500));
            }

            let dst = &mut self.buffers[idx];
            let count = interleaved.len().min(dst.len());
            dst[..count].copy_from_slice(&interleaved[..count]);
            self.headers[idx].dw_buffer_length = (count * std::mem::size_of::<f32>()) as u32;

            let rc = unsafe {
                (self.write_fn)(
                    self.handle,
                    &mut *self.headers[idx],
                    std::mem::size_of::<WaveHdr>() as u32,
                )
            };
            if rc != 0 {
                return Err(rc);
            }
            self.in_flight[idx] = true;
            self.next_idx = (idx + 1) % NUM_WINMM_BUFFERS;
            Ok(())
        }
    }

    impl Drop for WinMmOutput {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    (self.reset_fn)(self.handle);
                    let hdr_size = std::mem::size_of::<WaveHdr>() as u32;
                    for hdr in &mut self.headers {
                        (self.unprepare_fn)(self.handle, &mut **hdr, hdr_size);
                    }
                    (self.close_fn)(self.handle);
                }
                self.handle = ptr::null_mut();
            }
        }
    }

    pub(super) fn probe_platform_backends(out: &mut Vec<AudioBackendInfo>) {
        let ole_res = unsafe { Library::new("ole32.dll") };
        out.push(match ole_res {
            Ok(lib) => {
                let has_sym =
                    unsafe { lib.get::<CoCreateInstanceFn>(b"CoCreateInstance\0").is_ok() };
                AudioBackendInfo {
                    kind: AudioBackendKind::Wasapi,
                    name: "WASAPI (Shared)",
                    available: has_sym,
                    detail: if has_sym {
                        "ole32.dll COM audio loaded".to_string()
                    } else {
                        "CoCreateInstance symbol missing".to_string()
                    },
                }
            }
            Err(e) => AudioBackendInfo {
                kind: AudioBackendKind::Wasapi,
                name: "WASAPI (Shared)",
                available: false,
                detail: e.to_string(),
            },
        });

        let winmm_res = unsafe { Library::new("winmm.dll") };
        out.push(match winmm_res {
            Ok(lib) => {
                let has_sym = unsafe { lib.get::<WaveOutOpenFn>(b"waveOutOpen\0").is_ok() };
                AudioBackendInfo {
                    kind: AudioBackendKind::WinMm,
                    name: "WinMM (WaveOut)",
                    available: has_sym,
                    detail: if has_sym {
                        "winmm.dll loaded".to_string()
                    } else {
                        "waveOutOpen symbol missing".to_string()
                    },
                }
            }
            Err(e) => AudioBackendInfo {
                kind: AudioBackendKind::WinMm,
                name: "WinMM (WaveOut)",
                available: false,
                detail: e.to_string(),
            },
        });
    }

    pub(super) fn test_platform_live_audio(
        silence: &[f32],
        frames: usize,
    ) -> Result<&'static str, String> {
        if let Ok(mut wasapi) = WasapiOutput::open(48_000, frames) {
            wasapi
                .write_interleaved(silence, frames)
                .map_err(|e| format!("WASAPI write failed: 0x{:08X}", e as u32))?;
            return Ok("WASAPI (Shared) live stream open/write/close OK");
        }
        if let Ok(mut winmm) = WinMmOutput::open(48_000, frames) {
            winmm
                .write_interleaved(silence)
                .map_err(|e| format!("waveOutWrite failed: {e}"))?;
            return Ok("WinMM (WaveOut) live stream open/write/close OK");
        }
        Err("Neither WASAPI nor WinMM stream could open on this host".to_string())
    }
}

// ============================================================================
// Unified ActiveOutput & Engine Thread
// ============================================================================
enum ActiveOutput {
    #[cfg(target_os = "linux")]
    Pulse(linux::PulseOutput),
    #[cfg(target_os = "linux")]
    Alsa(linux::AlsaOutput),
    #[cfg(target_os = "macos")]
    CoreAudio(macos::CoreAudioOutput),
    #[cfg(target_os = "windows")]
    Wasapi(windows::WasapiOutput),
    #[cfg(target_os = "windows")]
    WinMm(windows::WinMmOutput),
    Null,
}

impl ActiveOutput {
    fn name(&self) -> &'static str {
        match self {
            #[cfg(target_os = "linux")]
            Self::Pulse(_) => "PulseAudio / PipeWire",
            #[cfg(target_os = "linux")]
            Self::Alsa(_) => "ALSA (Direct)",
            #[cfg(target_os = "macos")]
            Self::CoreAudio(_) => "CoreAudio (AudioQueue)",
            #[cfg(target_os = "windows")]
            Self::Wasapi(_) => "WASAPI (Shared)",
            #[cfg(target_os = "windows")]
            Self::WinMm(_) => "WinMM (WaveOut)",
            Self::Null => "Null (Headless)",
        }
    }

    fn open_preferred(preferred: AudioBackendKind, sr: u32, frames: usize) -> Self {
        match preferred {
            AudioBackendKind::Null => Self::Null,
            #[cfg(target_os = "linux")]
            AudioBackendKind::PulseAudio => linux::PulseOutput::open(sr, frames)
                .map(Self::Pulse)
                .unwrap_or(Self::Null),
            #[cfg(target_os = "linux")]
            AudioBackendKind::Alsa => linux::AlsaOutput::open(sr, frames)
                .map(Self::Alsa)
                .unwrap_or(Self::Null),
            #[cfg(target_os = "linux")]
            AudioBackendKind::Auto => linux::PulseOutput::open(sr, frames)
                .map(Self::Pulse)
                .or_else(|_| linux::AlsaOutput::open(sr, frames).map(Self::Alsa))
                .unwrap_or(Self::Null),

            #[cfg(target_os = "macos")]
            AudioBackendKind::CoreAudio | AudioBackendKind::Auto => {
                macos::CoreAudioOutput::open(sr, frames)
                    .map(Self::CoreAudio)
                    .unwrap_or(Self::Null)
            }

            #[cfg(target_os = "windows")]
            AudioBackendKind::Wasapi => windows::WasapiOutput::open(sr, frames)
                .map(Self::Wasapi)
                .unwrap_or(Self::Null),
            #[cfg(target_os = "windows")]
            AudioBackendKind::WinMm => windows::WinMmOutput::open(sr, frames)
                .map(Self::WinMm)
                .unwrap_or(Self::Null),
            #[cfg(target_os = "windows")]
            AudioBackendKind::Auto => windows::WasapiOutput::open(sr, frames)
                .map(Self::Wasapi)
                .or_else(|_| windows::WinMmOutput::open(sr, frames).map(Self::WinMm))
                .unwrap_or(Self::Null),

            #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
            AudioBackendKind::Auto => Self::Null,
        }
    }
}

/// Probe which audio backends are dynamically loadable on this host without opening a stream.
pub fn probe_audio_backends() -> Vec<AudioBackendInfo> {
    let mut out = Vec::new();
    #[cfg(target_os = "linux")]
    linux::probe_platform_backends(&mut out);
    #[cfg(target_os = "macos")]
    macos::probe_platform_backends(&mut out);
    #[cfg(target_os = "windows")]
    windows::probe_platform_backends(&mut out);

    out.push(AudioBackendInfo {
        kind: AudioBackendKind::Null,
        name: "Null (Headless)",
        available: true,
        detail: "Always available".to_string(),
    });
    out
}

/// Open the best live audio output stream, write one silent 512-frame block, and close cleanly.
pub fn test_live_audio_open_close() -> Result<&'static str, String> {
    let silence = [0.0_f32; 512 * 2];
    #[cfg(target_os = "linux")]
    {
        linux::test_platform_live_audio(&silence, 512)
    }
    #[cfg(target_os = "macos")]
    {
        macos::test_platform_live_audio(&silence, 512)
    }
    #[cfg(target_os = "windows")]
    {
        windows::test_platform_live_audio(&silence, 512)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = silence;
        Err("No live audio backend implemented for this OS".to_string())
    }
}

/// Handle returned by [`AudioEngine::start`]. Safely shuts down the audio thread on `Drop`.
pub struct EngineHandle {
    cmd_tx: SpscProducer<EngineCommand>,
    telemetry_rx: SpscConsumer<EngineTelemetry>,
    playground_rec_rx: SpscConsumer<[i16; 2]>,
    running: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<()>>,
    last_telemetry: EngineTelemetry,
    pub backend_name: &'static str,
    pub sample_rate: u32,
    pub buffer_size: usize,
}

impl EngineHandle {
    pub fn send(&self, cmd: EngineCommand) -> bool {
        self.cmd_tx.try_push(cmd).is_ok()
    }

    pub fn poll_telemetry(&mut self) -> &EngineTelemetry {
        if let Some(latest) = self.telemetry_rx.pop_latest() {
            self.last_telemetry = latest;
        }
        &self.last_telemetry
    }

    pub fn drain_playground_recording(
        &mut self,
        left: &mut Vec<i16>,
        right: &mut Vec<i16>,
        max_frames: usize,
    ) -> usize {
        let mut count = 0_usize;
        while left.len() < max_frames {
            let Some([l, r]) = self.playground_rec_rx.try_pop() else {
                break;
            };
            left.push(l);
            right.push(r);
            count += 1;
        }
        while self.playground_rec_rx.try_pop().is_some() && left.len() >= max_frames {
            // Discard overflow beyond 60s cap so the ring stays drained.
        }
        count
    }
}

impl Drop for EngineHandle {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(jh) = self.join_handle.take() {
            let _ = jh.join();
        }
    }
}

pub struct AudioEngine;

impl AudioEngine {
    /// Start the real-time audio thread with automatic platform-native backend -> Null fallback.
    pub fn start(
        preferred: AudioBackendKind,
        buffer_frames: usize,
        sample_rate: u32,
    ) -> EngineHandle {
        let frames = buffer_frames.clamp(128, MAX_BLOCK_SIZE);
        let sr = sample_rate.clamp(22_050, 96_000);

        let (cmd_tx, cmd_rx) = spsc_channel::<EngineCommand>(128);
        let (telemetry_tx, telemetry_rx) = spsc_channel::<EngineTelemetry>(4);
        let (rec_tx, rec_rx) = spsc_channel::<[i16; 2]>(16_384);
        let running = Arc::new(AtomicBool::new(true));
        let running_thread = Arc::clone(&running);
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<&'static str>(1);

        let join_handle = thread::Builder::new()
            .name("midnight-audio".to_string())
            .spawn(move || {
                // Open the platform audio backend directly on the audio thread so COM (WASAPI)
                // and OS handles live and drop on the exact same thread.
                let mut output = ActiveOutput::open_preferred(preferred, sr, frames);
                let _ = ready_tx.send(output.name());
                let mut graph = RenderGraph::new(sr as f32);
                graph.attach_playground_recorder(rec_tx);
                let mut out_l = vec![0.0_f32; frames];
                let mut out_r = vec![0.0_f32; frames];
                let mut interleaved = vec![0.0_f32; frames * 2];

                let block_duration = Duration::from_secs_f64(frames as f64 / sr as f64);
                let mut xruns = 0_u64;
                let mut cpu_smooth = 0.0_f32;
                let mut telemetry_tick = 0_usize;

                while running_thread.load(Ordering::Relaxed) {
                    while let Some(cmd) = cmd_rx.try_pop() {
                        graph.apply_command(cmd);
                    }

                    let t_start = Instant::now();
                    graph.process_block(&mut out_l, &mut out_r);
                    for i in 0..frames {
                        interleaved[i * 2] = out_l[i];
                        interleaved[i * 2 + 1] = out_r[i];
                    }
                    let elapsed = t_start.elapsed();
                    let block_cpu = (elapsed.as_secs_f32() / block_duration.as_secs_f32()) * 100.0;
                    cpu_smooth = cpu_smooth * 0.85 + block_cpu * 0.15;

                    match &mut output {
                        #[cfg(target_os = "linux")]
                        ActiveOutput::Pulse(pa) => {
                            if pa.write_interleaved(&interleaved).is_err() {
                                xruns += 1;
                                output = ActiveOutput::Null;
                            }
                        }
                        #[cfg(target_os = "linux")]
                        ActiveOutput::Alsa(alsa) => {
                            match alsa.write_interleaved(&interleaved, frames) {
                                Ok(had_xrun) => {
                                    if had_xrun {
                                        xruns += 1;
                                    }
                                }
                                Err(_) => {
                                    xruns += 1;
                                    output = ActiveOutput::Null;
                                }
                            }
                        }
                        #[cfg(target_os = "macos")]
                        ActiveOutput::CoreAudio(ca) => {
                            if ca.write_interleaved(&interleaved).is_err() {
                                xruns += 1;
                                output = ActiveOutput::Null;
                            }
                        }
                        #[cfg(target_os = "windows")]
                        ActiveOutput::Wasapi(wasapi) => {
                            if wasapi.write_interleaved(&interleaved, frames).is_err() {
                                xruns += 1;
                                output = ActiveOutput::Null;
                            }
                        }
                        #[cfg(target_os = "windows")]
                        ActiveOutput::WinMm(winmm) => {
                            if winmm.write_interleaved(&interleaved).is_err() {
                                xruns += 1;
                                output = ActiveOutput::Null;
                            }
                        }
                        ActiveOutput::Null => {
                            if elapsed < block_duration {
                                thread::sleep(block_duration - elapsed);
                            }
                        }
                    }

                    telemetry_tick += 1;
                    if telemetry_tick >= 2 {
                        telemetry_tick = 0;
                        let snap =
                            graph.snapshot_telemetry(cpu_smooth, xruns, frames, output.name());
                        let _ = telemetry_tx.try_push(snap);
                    }
                }
            })
            .expect("Failed to spawn midnight-audio thread");

        let backend_name = ready_rx.recv().unwrap_or("Null (Headless)");

        EngineHandle {
            cmd_tx,
            telemetry_rx,
            playground_rec_rx: rec_rx,
            running,
            join_handle: Some(join_handle),
            last_telemetry: EngineTelemetry {
                sample_rate: sr,
                buffer_size: frames,
                backend_name,
                ..Default::default()
            },
            backend_name,
            sample_rate: sr,
            buffer_size: frames,
        }
    }
}

#[cfg(test)]
mod tests {
    use midnight_model::{build_demo_project, DemoKind};

    use super::*;

    #[test]
    fn probe_backends_and_null_engine_stream_telemetry() {
        let backends = probe_audio_backends();
        assert!(!backends.is_empty());
        assert!(backends
            .iter()
            .any(|b| b.kind == AudioBackendKind::Null && b.available));

        let mut handle = AudioEngine::start(AudioBackendKind::Null, 256, 48_000);
        let proj = build_demo_project(DemoKind::MidnightSkyline);
        assert!(handle.send(EngineCommand::LoadProject {
            project: Box::new(proj),
            assets: Vec::new(),
        }));
        assert!(handle.send(EngineCommand::Play));
        thread::sleep(Duration::from_millis(80));
        let tel = handle.poll_telemetry();
        assert!(tel.playing);
        assert!(tel.playhead_beat > 0.05);
        assert!(tel.master_meter.peak_l_db > -96.0);
    }
}
