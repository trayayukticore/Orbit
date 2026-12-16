//! Offline spoken replies using WinRT `SpeechSynthesizer` rendered through WASAPI (§6.6).

use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceInformation};
use windows::Storage::Streams::DataReader;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

use super::parse_wav_pcm;
use super::render::AudioRenderHandle;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TtsVoice {
    pub id: String,
    pub display_name: String,
    pub language: String,
}

#[derive(Debug)]
enum TtsCmd {
    Speak {
        text: String,
        voice_id: Option<String>,
        rate: f64,
        gen_id: u64,
    },
    Shutdown,
}

pub struct TtsEngine {
    tx: Sender<TtsCmd>,
    render: AudioRenderHandle,
    join: Option<JoinHandle<()>>,
}

impl TtsEngine {
    pub fn start(render: AudioRenderHandle) -> Self {
        let (tx, rx) = channel();
        let render_clone = render.clone();
        let join = std::thread::Builder::new()
            .name("freefall-tts".into())
            .spawn(move || {
                let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
                let Ok(synth) = SpeechSynthesizer::new() else {
                    unsafe { RoUninitialize() };
                    return;
                };
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        TtsCmd::Shutdown => break,
                        TtsCmd::Speak {
                            text,
                            voice_id,
                            rate,
                            gen_id,
                        } => {
                            if gen_id != render_clone.current_generation() {
                                continue;
                            }
                            if let Ok(samples) = synthesize_wav_samples(&synth, &text, voice_id.as_deref(), rate) {
                                render_clone.push_pcm_24k(&samples, Some(gen_id));
                            }
                        }
                    }
                }
                unsafe { RoUninitialize() };
            })
            .ok();

        Self { tx, render, join }
    }

    pub fn speak(&self, text: &str, voice_id: Option<&str>, rate: f64) {
        if text.trim().is_empty() {
            return;
        }
        let gen_id = self.render.stop_now();
        let _ = self.tx.send(TtsCmd::Speak {
            text: text.to_string(),
            voice_id: voice_id.map(str::to_string),
            rate,
            gen_id,
        });
    }

    pub fn stop_now(&self) {
        self.render.stop_now();
    }

    pub fn stop(&mut self) {
        self.render.stop_now();
        let _ = self.tx.send(TtsCmd::Shutdown);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for TtsEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn list_voices() -> Vec<TtsVoice> {
    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    let mut out = Vec::new();
    if let Ok(voices) = SpeechSynthesizer::AllVoices() {
        for v in voices {
            if let Ok(info) = to_tts_voice(&v) {
                out.push(info);
            }
        }
    }
    unsafe { RoUninitialize() };
    out
}

fn to_tts_voice(v: &VoiceInformation) -> windows::core::Result<TtsVoice> {
    Ok(TtsVoice {
        id: v.Id()?.to_string(),
        display_name: v.DisplayName()?.to_string(),
        language: v.Language()?.to_string(),
    })
}

fn synthesize_wav_samples(
    synth: &SpeechSynthesizer,
    text: &str,
    voice_id: Option<&str>,
    rate: f64,
) -> Result<Vec<i16>, String> {
    if let Some(vid) = voice_id
        && !vid.is_empty()
        && let Ok(voices) = SpeechSynthesizer::AllVoices()
    {
        for v in voices {
            if v.Id().is_ok_and(|s| s == vid) {
                let _ = synth.SetVoice(&v);
                break;
            }
        }
    }
    if let Ok(opts) = synth.Options() {
        // Windows SpeechSynthesizer SpeakingRate range is 0.5..=6.0.
        let clamped = rate.clamp(0.5, 3.0);
        let _ = opts.SetSpeakingRate(clamped);
    }

    let op = synth
        .SynthesizeTextToStreamAsync(&windows::core::HSTRING::from(text))
        .map_err(|e| format!("SynthesizeTextToStreamAsync: {e}"))?;
    let stream = op.join().map_err(|e| format!("synth await: {e}"))?;
    let size = stream.Size().map_err(|e| format!("stream Size: {e}"))? as usize;
    if size == 0 {
        return Ok(Vec::new());
    }
    let input = stream
        .GetInputStreamAt(0)
        .map_err(|e| format!("GetInputStreamAt: {e}"))?;
    let reader =
        DataReader::CreateDataReader(&input).map_err(|e| format!("CreateDataReader: {e}"))?;
    let loaded = reader
        .LoadAsync(size as u32)
        .map_err(|e| format!("LoadAsync: {e}"))?
        .join()
        .map_err(|e| format!("LoadAsync await: {e}"))?;
    let mut bytes = vec![0u8; loaded as usize];
    reader
        .ReadBytes(&mut bytes)
        .map_err(|e| format!("ReadBytes: {e}"))?;
    let decoded = parse_wav_pcm(&bytes)?;
    Ok(decoded.samples_mono_24k)
}
