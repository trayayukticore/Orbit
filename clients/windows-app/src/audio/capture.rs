//! WASAPI shared-mode event-driven 24 kHz mono PCM16 capture with MMCSS `"Audio"`,
//! polyphase fallback when a driver rejects `AUTOCONVERTPCM`, and blocked-mic detection (§6.6).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use freefall_ui_core::audio::{DEFAULT_CHUNK_MS, PcmChunker, PolyphaseResampler, TARGET_SAMPLE_RATE, level};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, DEVICE_STATE_ACTIVE,
    IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    WAVE_FORMAT_PCM, WAVEFORMATEX, eCapture, eConsole,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, SetEvent,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, w};

use super::{AudioDeviceInfo, MIC_BLOCKED_MESSAGE};

#[derive(Debug, Clone)]
pub enum CaptureAudioEvent {
    /// 40 ms little-endian 24 kHz mono PCM16 chunk (1,920 bytes).
    Chunk { pcm_le: Vec<u8>, seq: u32 },
    /// Smoothed/raw RMS meter normalized `0.0..=1.0`.
    Level(f64),
    /// > 500 ms of strictly-zero frames: Windows mic consent likely disabled.
    Blocked(&'static str),
    /// Non-fatal capture warning/error.
    Error(String),
}

pub struct MicCaptureHandle {
    stop_flag: Arc<AtomicBool>,
    wake_ev: isize,
    join: Option<JoinHandle<()>>,
    rx: Receiver<CaptureAudioEvent>,
}

impl MicCaptureHandle {
    pub fn start(device_id: Option<String>) -> Result<Self, String> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_flag.clone();
        let (tx, rx) = channel();
        let ev = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
            .map_err(|e| format!("CreateEventW mic: {e}"))?;
        let ev_raw = ev.0 as isize;
        let wake_raw = ev.0 as isize;

        let join = std::thread::Builder::new()
            .name("freefall-mic-capture".into())
            .spawn(move || {
                run_capture_loop(device_id.as_deref(), stop_clone, ev_raw, tx);
            })
            .map_err(|e| format!("spawn mic capture thread: {e}"))?;

        Ok(Self {
            stop_flag,
            wake_ev: wake_raw,
            join: Some(join),
            rx,
        })
    }

    pub fn drain(&self) -> Vec<CaptureAudioEvent> {
        self.rx.try_iter().collect()
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if self.wake_ev != 0 {
            unsafe {
                let _ = SetEvent(HANDLE(self.wake_ev as *mut _));
            }
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        if self.wake_ev != 0 {
            unsafe {
                let _ = CloseHandle(HANDLE(self.wake_ev as *mut _));
            }
            self.wake_ev = 0;
        }
    }
}

impl Drop for MicCaptureHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn list_capture_devices() -> Vec<AudioDeviceInfo> {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut out = Vec::new();
    let Ok(enm): windows::core::Result<IMMDeviceEnumerator> =
        (unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) })
    else {
        unsafe { CoUninitialize() };
        return out;
    };
    let default_id = unsafe { enm.GetDefaultAudioEndpoint(eCapture, eConsole) }
        .ok()
        .and_then(|d| device_id_string(&d));

    if let Ok(coll) = unsafe { enm.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) }
        && let Ok(count) = unsafe { coll.GetCount() }
    {
        for i in 0..count {
            if let Ok(dev) = unsafe { coll.Item(i) }
                && let Some(id) = device_id_string(&dev)
            {
                let name = device_friendly_name(&dev).unwrap_or_else(|| format!("Microphone {}", i + 1));
                let is_default = default_id.as_deref() == Some(id.as_str());
                out.push(AudioDeviceInfo {
                    id,
                    name,
                    is_default,
                });
            }
        }
    }
    unsafe { CoUninitialize() };
    out
}

fn device_id_string(dev: &IMMDevice) -> Option<String> {
    let pw = unsafe { dev.GetId() }.ok()?;
    let s = unsafe { pw.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(pw.0 as *const _)) };
    s
}

fn device_friendly_name(dev: &IMMDevice) -> Option<String> {
    let store = unsafe { dev.OpenPropertyStore(STGM_READ) }.ok()?;
    let pv = unsafe { store.GetValue(&PKEY_Device_FriendlyName) }.ok()?;
    let text = pv.to_string();
    if text.is_empty() { None } else { Some(text) }
}

fn open_capture_device(enm: &IMMDeviceEnumerator, preferred_id: Option<&str>) -> Result<IMMDevice, String> {
    if let Some(id) = preferred_id
        && !id.is_empty()
    {
        let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
        if let Ok(dev) = unsafe { enm.GetDevice(PCWSTR(wide.as_ptr())) } {
            return Ok(dev);
        }
    }
    unsafe { enm.GetDefaultAudioEndpoint(eCapture, eConsole) }
        .map_err(|e| format!("no default capture device: {e}"))
}

fn run_capture_loop(
    device_id: Option<&str>,
    stop_flag: Arc<AtomicBool>,
    event_raw: isize,
    tx: Sender<CaptureAudioEvent>,
) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut task_idx = 0u32;
    let mmcss = unsafe { AvSetMmThreadCharacteristicsW(w!("Audio"), &mut task_idx) }.ok();

    let res = capture_inner(device_id, &stop_flag, HANDLE(event_raw as *mut _), &tx);
    if let Err(e) = res {
        let _ = tx.send(CaptureAudioEvent::Error(e));
    }

    if let Some(h) = mmcss {
        let _ = unsafe { AvRevertMmThreadCharacteristics(h) };
    }
    unsafe { CoUninitialize() };
}

fn capture_inner(
    device_id: Option<&str>,
    stop_flag: &AtomicBool,
    ev: HANDLE,
    tx: &Sender<CaptureAudioEvent>,
) -> Result<(), String> {
    let enm: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| format!("MMDeviceEnumerator: {e}"))?;
    let dev = open_capture_device(&enm, device_id)?;
    let client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None) }
        .map_err(|e| format!("Activate IAudioClient: {e}"))?;

    let target_wfx = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: TARGET_SAMPLE_RATE,
        nAvgBytesPerSec: TARGET_SAMPLE_RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };

    let auto_flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    let hns_period = 200_000i64; // 20 ms

    let mut using_mix_resampler = false;
    let mut mix_rate = TARGET_SAMPLE_RATE;
    let mut mix_channels = 1u16;
    let mut mix_bits = 16u16;
    let mut mix_is_float = false;

    if unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            auto_flags,
            hns_period,
            0,
            &target_wfx,
            None,
        )
    }
    .is_err()
    {
        // Fallback: open in native mix format and downsample with PolyphaseResampler.
        let mix_ptr = unsafe { client.GetMixFormat() }
            .map_err(|e| format!("GetMixFormat: {e}"))?;
        let mix = unsafe { *mix_ptr };
        mix_rate = mix.nSamplesPerSec;
        mix_channels = mix.nChannels.max(1);
        mix_bits = mix.wBitsPerSample;
        mix_is_float = mix.wFormatTag == 3 || mix.wFormatTag == 0xFFFE;
        let hr = unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                hns_period,
                0,
                mix_ptr,
                None,
            )
        };
        unsafe { CoTaskMemFree(Some(mix_ptr as *const _)) };
        hr.map_err(|e| format!("IAudioClient::Initialize fallback: {e}"))?;
        using_mix_resampler = true;
    }

    unsafe { client.SetEventHandle(ev) }.map_err(|e| format!("SetEventHandle: {e}"))?;
    let cap: IAudioCaptureClient =
        unsafe { client.GetService() }.map_err(|e| format!("GetService capture: {e}"))?;
    unsafe { client.Start() }.map_err(|e| format!("capture Start: {e}"))?;

    let mut chunker = PcmChunker::new(DEFAULT_CHUNK_MS, TARGET_SAMPLE_RATE);
    let mut resampler = using_mix_resampler
        .then(|| PolyphaseResampler::new(mix_rate, TARGET_SAMPLE_RATE));
    let mut seq = 0u32;
    let started = Instant::now();
    let mut saw_nonzero = false;
    let mut warned_blocked = false;
    let mut total_samples = 0usize;

    while !stop_flag.load(Ordering::Relaxed) {
        let w = unsafe { WaitForSingleObject(ev, 50) };
        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        if w != WAIT_OBJECT_0 {
            continue;
        }
        loop {
            let pkt_frames = match unsafe { cap.GetNextPacketSize() } {
                Ok(n) if n > 0 => n,
                _ => break,
            };
            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut num_frames = 0u32;
            let mut flags = 0u32;
            if unsafe { cap.GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None) }.is_err() {
                break;
            }

            let mono_samples: Vec<i16> = if (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data_ptr.is_null() {
                vec![0i16; num_frames as usize]
            } else if !using_mix_resampler {
                let s = unsafe { std::slice::from_raw_parts(data_ptr as *const i16, num_frames as usize) };
                s.to_vec()
            } else if mix_is_float && mix_bits == 32 {
                let floats = unsafe {
                    std::slice::from_raw_parts(
                        data_ptr as *const f32,
                        num_frames as usize * mix_channels as usize,
                    )
                };
                let mut mono_f = Vec::with_capacity(num_frames as usize);
                for frame in floats.chunks_exact(mix_channels as usize) {
                    mono_f.push(frame.iter().sum::<f32>() / mix_channels as f32);
                }
                if let Some(r) = resampler.as_mut() {
                    r.process_f32(&mono_f)
                } else {
                    Vec::new()
                }
            } else {
                let i16s = unsafe {
                    std::slice::from_raw_parts(
                        data_ptr as *const i16,
                        num_frames as usize * mix_channels as usize,
                    )
                };
                let mut mono = Vec::with_capacity(num_frames as usize);
                for frame in i16s.chunks_exact(mix_channels as usize) {
                    let s: i32 = frame.iter().map(|&x| x as i32).sum();
                    mono.push((s / mix_channels as i32) as i16);
                }
                if let Some(r) = resampler.as_mut() {
                    r.process_i16(&mono)
                } else {
                    mono
                }
            };

            let _ = unsafe { cap.ReleaseBuffer(num_frames) };
            let _ = pkt_frames;

            if !mono_samples.is_empty() {
                total_samples += mono_samples.len();
                if mono_samples.iter().any(|&x| x != 0) {
                    saw_nonzero = true;
                }
                if !saw_nonzero
                    && !warned_blocked
                    && started.elapsed().as_millis() >= 500
                    && total_samples >= (TARGET_SAMPLE_RATE as usize / 2)
                {
                    warned_blocked = true;
                    let _ = tx.send(CaptureAudioEvent::Blocked(MIC_BLOCKED_MESSAGE));
                }

                let lv = level(&mono_samples);
                let _ = tx.send(CaptureAudioEvent::Level(lv));

                for chunk in chunker.push(&mono_samples) {
                    let _ = tx.send(CaptureAudioEvent::Chunk { pcm_le: chunk, seq });
                    seq = seq.wrapping_add(1);
                }
            }
        }
    }

    let _ = unsafe { client.Stop() };
    Ok(())
}
