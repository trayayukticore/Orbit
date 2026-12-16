//! Low-latency WASAPI shared-mode audio renderer for cloud `voice.out` and offline TTS
//! with immediate <= 20 ms barge-in cutoff (§6.6).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use freefall_ui_core::audio::TARGET_SAMPLE_RATE;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, IAudioClient, IAudioRenderClient,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
};
use windows::core::w;

struct RenderState {
    queue: VecDeque<i16>,
    generation: u64,
}

#[derive(Clone)]
pub struct AudioRenderHandle {
    state: Arc<Mutex<RenderState>>,
    generation: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
}

pub struct AudioRenderThread {
    pub handle: AudioRenderHandle,
    join: Option<JoinHandle<()>>,
}

impl AudioRenderThread {
    pub fn start() -> Self {
        let state = Arc::new(Mutex::new(RenderState {
            queue: VecDeque::with_capacity(48_000),
            generation: 0,
        }));
        let generation = Arc::new(AtomicU64::new(0));
        let playing = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(AtomicBool::new(false));

        let handle = AudioRenderHandle {
            state: state.clone(),
            generation: generation.clone(),
            playing: playing.clone(),
            shutdown: shutdown.clone(),
        };

        let join = std::thread::Builder::new()
            .name("freefall-audio-out".into())
            .spawn(move || run_render_loop(state, generation, playing, shutdown))
            .ok();

        Self { handle, join }
    }

    pub fn stop(&mut self) {
        self.handle.shutdown.store(true, Ordering::SeqCst);
        self.handle.stop_now();
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for AudioRenderThread {
    fn drop(&mut self) {
        self.stop();
    }
}

impl AudioRenderHandle {
    /// Queues 24 kHz mono PCM16 samples if `gen_id` matches the active generation.
    pub fn push_pcm_24k(&self, samples: &[i16], gen_id: Option<u64>) {
        if samples.is_empty() {
            return;
        }
        if let Some(g) = gen_id
            && g != self.generation.load(Ordering::Acquire)
        {
            return;
        }
        if let Ok(mut st) = self.state.lock() {
            if let Some(g) = gen_id
                && g != st.generation
            {
                return;
            }
            st.queue.extend(samples.iter().copied());
            self.playing.store(true, Ordering::Release);
        }
    }

    /// Immediately clears all queued playback (barge-in <= 20 ms WASAPI buffer).
    pub fn stop_now(&self) -> u64 {
        let next = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut st) = self.state.lock() {
            st.generation = next;
            st.queue.clear();
        }
        self.playing.store(false, Ordering::Release);
        next
    }

    pub fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Acquire)
    }
}

fn run_render_loop(
    state: Arc<Mutex<RenderState>>,
    generation: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut task_idx = 0u32;
    let mmcss = unsafe { AvSetMmThreadCharacteristicsW(w!("Audio"), &mut task_idx) }.ok();

    let _ = render_inner(state, generation, playing, shutdown);

    if let Some(h) = mmcss {
        let _ = unsafe { AvRevertMmThreadCharacteristics(h) };
    }
    unsafe { CoUninitialize() };
}

fn render_inner(
    state: Arc<Mutex<RenderState>>,
    _generation: Arc<AtomicU64>,
    playing: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
) -> Result<(), String> {
    let enm: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| format!("MMDeviceEnumerator: {e}"))?;
    let dev = unsafe { enm.GetDefaultAudioEndpoint(eRender, eConsole) }
        .map_err(|e| format!("GetDefaultAudioEndpoint: {e}"))?;
    let client: IAudioClient =
        unsafe { dev.Activate(CLSCTX_ALL, None) }.map_err(|e| format!("Activate: {e}"))?;

    let wfx = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: TARGET_SAMPLE_RATE,
        nAvgBytesPerSec: TARGET_SAMPLE_RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };

    // 20 ms shared-mode buffer guarantees barge-in latency <= 20 ms (§6.6).
    let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200_000, 0, &wfx, None) }
        .map_err(|e| format!("render Initialize: {e}"))?;

    let buf_frames = unsafe { client.GetBufferSize() }.unwrap_or(480);
    let render: IAudioRenderClient =
        unsafe { client.GetService() }.map_err(|e| format!("GetService render: {e}"))?;
    unsafe { client.Start() }.map_err(|e| format!("render Start: {e}"))?;

    while !shutdown.load(Ordering::Relaxed) {
        let pad = unsafe { client.GetCurrentPadding() }.unwrap_or(0);
        let avail = buf_frames.saturating_sub(pad) as usize;
        if avail > 0 {
            let mut pulled = Vec::new();
            let mut empty_after = false;
            if let Ok(mut st) = state.lock() {
                let n = avail.min(st.queue.len());
                pulled.extend(st.queue.drain(..n));
                empty_after = st.queue.is_empty();
            }
            if !pulled.is_empty() {
                if let Ok(ptr) = unsafe { render.GetBuffer(pulled.len() as u32) } {
                    let dst = unsafe { std::slice::from_raw_parts_mut(ptr as *mut i16, pulled.len()) };
                    dst.copy_from_slice(&pulled);
                    let _ = unsafe { render.ReleaseBuffer(pulled.len() as u32, 0) };
                }
            } else if empty_after {
                playing.store(false, Ordering::Release);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(8));
    }

    let _ = unsafe { client.Stop() };
    Ok(())
}
