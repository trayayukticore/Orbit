//! Audio subsystem: WASAPI 24 kHz PCM16 capture/render + offline WinRT SpeechSynthesizer (§6.6).

#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod render;
#[cfg(windows)]
pub mod tts;

pub const MIC_BLOCKED_MESSAGE: &str =
    "Windows is blocking the microphone. Turn on Microphone access for desktop apps.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedWav {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples_mono_24k: Vec<i16>,
}

/// Parses a standard RIFF/WAVE buffer (PCM16 or 32-bit float) and normalizes it
/// to mono 24 kHz `i16` samples for the WASAPI renderer.
pub fn parse_wav_pcm(wav: &[u8]) -> Result<DecodedWav, String> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("invalid WAV header".into());
    }
    let mut pos = 12usize;
    let mut fmt_tag = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes(wav[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.saturating_add(size).min(wav.len());
        if id == b"fmt " && payload_end >= payload_start + 16 {
            let b = &wav[payload_start..payload_end];
            fmt_tag = u16::from_le_bytes([b[0], b[1]]);
            channels = u16::from_le_bytes([b[2], b[3]]);
            sample_rate = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
            bits_per_sample = u16::from_le_bytes([b[14], b[15]]);
        } else if id == b"data" {
            data_slice = Some(&wav[payload_start..payload_end]);
        }
        pos = payload_start.saturating_add(size + (size & 1));
    }

    let data = data_slice.ok_or_else(|| "WAV missing data chunk".to_string())?;
    if channels == 0 || sample_rate == 0 {
        return Err("WAV missing valid fmt chunk".into());
    }

    let mut mono_src = Vec::new();
    match (fmt_tag, bits_per_sample) {
        (1, 16) => {
            let frame_bytes = (channels as usize) * 2;
            for frame in data.chunks_exact(frame_bytes) {
                let mut sum = 0i32;
                for ch in 0..channels as usize {
                    sum += i16::from_le_bytes([frame[ch * 2], frame[ch * 2 + 1]]) as i32;
                }
                mono_src.push((sum / channels as i32).clamp(-32768, 32767) as i16);
            }
        }
        (3, 32) => {
            let frame_bytes = (channels as usize) * 4;
            for frame in data.chunks_exact(frame_bytes) {
                let mut sum = 0.0f32;
                for ch in 0..channels as usize {
                    sum += f32::from_le_bytes(frame[ch * 4..ch * 4 + 4].try_into().unwrap());
                }
                let s = ((sum / channels as f32).clamp(-1.0, 1.0) * 32767.0).round() as i16;
                mono_src.push(s);
            }
        }
        other => return Err(format!("unsupported WAV format {other:?}")),
    }

    let samples_mono_24k = if sample_rate == freefall_ui_core::audio::TARGET_SAMPLE_RATE {
        mono_src
    } else {
        let mut res = freefall_ui_core::audio::PolyphaseResampler::new(
            sample_rate,
            freefall_ui_core::audio::TARGET_SAMPLE_RATE,
        );
        res.process_i16(&mono_src)
    };

    Ok(DecodedWav {
        sample_rate,
        channels,
        samples_mono_24k,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pcm16_wav_and_resamples_to_24k() {
        let sr = 16_000u32;
        let samples = vec![1000i16; 160]; // 10 ms at 16 kHz -> ~240 samples at 24 kHz
        let data_bytes = (samples.len() * 2) as u32;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&sr.to_le_bytes());
        wav.extend_from_slice(&(sr * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        for s in &samples {
            wav.extend_from_slice(&s.to_le_bytes());
        }
        let parsed = parse_wav_pcm(&wav).unwrap();
        assert_eq!(parsed.sample_rate, 16_000);
        assert_eq!(parsed.channels, 1);
        assert!(parsed.samples_mono_24k.len() >= 200);
    }
}
