//! Audio utilities (`Audio.swift` port + polyphase resampler fallback).
//! 24 kHz mono PCM16 little-endian, 20-40 ms chunks (default 40 ms = 960 samples).

use std::f64::consts::PI;

pub const TARGET_SAMPLE_RATE: u32 = 24_000;
pub const DEFAULT_CHUNK_MS: u32 = 40;
pub const SAMPLES_PER_40MS: usize = (TARGET_SAMPLE_RATE as usize * DEFAULT_CHUNK_MS as usize) / 1000;

/// RMS and normalized level in `[0, 1]` mapped linearly from `-50..0` dBFS.
pub fn rms(samples: &[i16]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples
        .iter()
        .map(|&s| {
            let f = s as f64 / 32768.0;
            f * f
        })
        .sum();
    (sum / samples.len() as f64).sqrt()
}

pub fn level(samples: &[i16]) -> f64 {
    let r = rms(samples);
    if r <= 0.0 {
        return 0.0;
    }
    let db = 20.0 * r.log10();
    ((db + 50.0) / 50.0).clamp(0.0, 1.0)
}

/// Exponential smoothing per frame: tau = 0.04 s rising, 0.18 s falling.
pub fn smooth_level(current: f64, raw: f64, dt: f64) -> f64 {
    let dt = dt.clamp(0.0, 0.05);
    let tau = if raw > current { 0.04 } else { 0.18 };
    let alpha = 1.0 - (-dt / tau).exp();
    current + (raw - current) * alpha
}

/// Collects 24 kHz mono PCM16 samples and emits fixed-size little-endian chunks.
#[derive(Debug, Clone)]
pub struct PcmChunker {
    pub samples_per_chunk: usize,
    pending: Vec<i16>,
}

impl Default for PcmChunker {
    fn default() -> Self {
        Self::new(DEFAULT_CHUNK_MS, TARGET_SAMPLE_RATE)
    }
}

impl PcmChunker {
    pub fn new(chunk_ms: u32, sample_rate: u32) -> Self {
        assert!((20..=40).contains(&chunk_ms), "chunks must be 20-40 ms");
        let samples_per_chunk = (sample_rate as usize * chunk_ms as usize) / 1000;
        Self {
            samples_per_chunk,
            pending: Vec::with_capacity(samples_per_chunk * 2),
        }
    }

    pub fn push(&mut self, samples: &[i16]) -> Vec<Vec<u8>> {
        self.pending.extend_from_slice(samples);
        let mut out = Vec::new();
        while self.pending.len() >= self.samples_per_chunk {
            let chunk: Vec<i16> = self.pending.drain(..self.samples_per_chunk).collect();
            out.push(Self::encode_le(&chunk));
        }
        out
    }

    pub fn flush(&mut self) -> Option<Vec<u8>> {
        if self.pending.is_empty() {
            return None;
        }
        let chunk = std::mem::take(&mut self.pending);
        Some(Self::encode_le(&chunk))
    }

    pub fn clear(&mut self) {
        self.pending.clear();
    }

    pub fn encode_le(samples: &[i16]) -> Vec<u8> {
        let mut out = Vec::with_capacity(samples.len() * 2);
        for &s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }
}

/// Reduced rational ratio `L / M` for `target_rate / source_rate`.
pub fn resample_ratio(source_rate: u32, target_rate: u32) -> (usize, usize) {
    fn gcd(mut a: u32, mut b: u32) -> u32 {
        while b != 0 {
            let t = a % b;
            a = b;
            b = t;
        }
        a.max(1)
    }
    let g = gcd(target_rate, source_rate);
    ((target_rate / g) as usize, (source_rate / g) as usize)
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half_x_sq = (x * 0.5) * (x * 0.5);
    for k in 1..=32 {
        term *= half_x_sq / ((k * k) as f64);
        sum += term;
        if term < 1e-16 * sum {
            break;
        }
    }
    sum
}

/// Streaming Kaiser-windowed sinc polyphase resampler (`beta = 8.6`).
#[derive(Debug, Clone)]
pub struct PolyphaseResampler {
    up: usize,
    down: usize,
    taps_per_phase: usize,
    phases: Vec<Vec<f64>>,
    history: Vec<f64>,
    phase_acc: usize,
}

impl PolyphaseResampler {
    /// Build a polyphase resampler for `source_rate -> target_rate`.
    /// Uses at least 32 taps per phase (scaled up when downsampling so the
    /// filter remains >= 32 taps at the lower rate for flat passband up to 10 kHz).
    pub fn new(source_rate: u32, target_rate: u32) -> Self {
        let (up, down) = resample_ratio(source_rate, target_rate);
        // Ensure enough taps at the lower rate for narrow transition near 10 kHz.
        let min_base_taps = 128;
        let taps_per_phase = ((min_base_taps * down).div_ceil(up)).max(32);
        let total_taps = taps_per_phase * up;
        let half = (total_taps - 1) as f64 * 0.5;
        let beta = 8.6;
        let denom = bessel_i0(beta);

        // Cutoff at 0.45 * min(fs_in, fs_out) in normalized upsampled cycles (Section 7.7).
        let min_rate = source_rate.min(target_rate) as f64;
        let up_rate = source_rate as f64 * up as f64;
        let fc = (0.45 * min_rate) / up_rate;

        let mut coeffs = vec![0.0f64; total_taps];
        for (i, c) in coeffs.iter_mut().enumerate() {
            let n = i as f64 - half;
            let sinc = if n.abs() < 1e-12 {
                2.0 * fc
            } else {
                (2.0 * PI * fc * n).sin() / (PI * n)
            };
            let ratio = n / half;
            let arg = (1.0 - ratio * ratio).max(0.0).sqrt();
            let win = bessel_i0(beta * arg) / denom;
            *c = sinc * win;
        }
        // Normalize total sum to `up` for unity gain across every polyphase branch.
        let sum: f64 = coeffs.iter().sum();
        let scale = up as f64 / sum;
        for c in &mut coeffs {
            *c *= scale;
        }

        // Split into `up` polyphase branches of length `taps_per_phase`.
        let mut phases = vec![vec![0.0f64; taps_per_phase]; up];
        for (p, branch) in phases.iter_mut().enumerate() {
            for (j, slot) in branch.iter_mut().enumerate() {
                *slot = coeffs[j * up + p];
            }
        }

        Self {
            up,
            down,
            taps_per_phase,
            phases,
            history: vec![0.0; taps_per_phase],
            phase_acc: 0,
        }
    }

    pub fn process_f32(&mut self, input: &[f32]) -> Vec<i16> {
        let mut out = Vec::with_capacity((input.len() * self.up) / self.down + 4);
        for &s in input {
            self.history.remove(0);
            self.history.push(s as f64);
            while self.phase_acc < self.up {
                let p = self.phase_acc;
                let branch = &self.phases[p];
                let mut acc = 0.0;
                for (j, &h) in branch.iter().enumerate() {
                    acc += h * self.history[self.taps_per_phase - 1 - j];
                }
                let clamped = (acc * 32767.0).round().clamp(-32768.0, 32767.0);
                out.push(clamped as i16);
                self.phase_acc += self.down;
            }
            self.phase_acc -= self.up;
        }
        out
    }

    pub fn process_i16(&mut self, input: &[i16]) -> Vec<i16> {
        let f32s: Vec<f32> = input.iter().map(|&x| x as f32 / 32768.0).collect();
        self.process_f32(&f32s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunker_emits_40ms_le_chunks_and_flushes_tail() {
        let mut c = PcmChunker::default();
        assert_eq!(c.samples_per_chunk, 960);
        let input = vec![1000i16; 1000];
        let chunks = c.push(&input);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].len(), 1920);
        let tail = c.flush().unwrap();
        assert_eq!(tail.len(), 80);
        assert!(c.flush().is_none());
    }

    #[test]
    fn level_mapping_matches_dbfs_spec() {
        assert_eq!(level(&[]), 0.0);
        assert_eq!(level(&[0; 100]), 0.0);
        let full = level(&[32767; 100]);
        assert!(full > 0.99);
        // -25 dBFS -> level ~ 0.5.
        let amp = (32768.0 * 10.0f64.powf(-25.0 / 20.0)).round() as i16;
        let mid = level(&[amp; 100]);
        assert!((mid - 0.5).abs() < 0.02);
    }

    #[test]
    fn ratios_reduce_correctly() {
        assert_eq!(resample_ratio(48_000, 24_000), (1, 2));
        assert_eq!(resample_ratio(44_100, 24_000), (80, 147));
        assert_eq!(resample_ratio(16_000, 24_000), (3, 2));
    }

    fn measure_sine_snr_db(src_rate: u32, freq_hz: f64) -> (f64, f64) {
        let mut r = PolyphaseResampler::new(src_rate, TARGET_SAMPLE_RATE);
        let n_in = src_rate as usize; // 1 second
        let input: Vec<f32> = (0..n_in)
            .map(|i| 0.5 * (2.0 * PI * freq_hz * (i as f64 / src_rate as f64)).sin() as f32)
            .collect();
        let out = r.process_f32(&input);
        // Skip startup transient and use an exact multiple of 24 samples (integer cycles at 1 kHz & 10 kHz).
        let skip = 2400;
        let len = ((out.len() - skip - 480) / 24) * 24;
        let sig = &out[skip..skip + len];
        let mut s_dot = 0.0f64;
        let mut c_dot = 0.0f64;
        for (k, &sample) in sig.iter().enumerate() {
            let y = sample as f64 / 32767.0;
            let ph = 2.0 * PI * freq_hz * ((k as f64) / TARGET_SAMPLE_RATE as f64);
            s_dot += y * ph.sin();
            c_dot += y * ph.cos();
        }
        let n = sig.len() as f64;
        let a = (2.0 / n) * s_dot;
        let b = (2.0 / n) * c_dot;
        let amp = a.hypot(b);
        let mut sig_energy = 0.0f64;
        let mut noise_energy = 0.0f64;
        for (k, &sample) in sig.iter().enumerate() {
            let y = sample as f64 / 32767.0;
            let ph = 2.0 * PI * freq_hz * ((k as f64) / TARGET_SAMPLE_RATE as f64);
            let fit = a * ph.sin() + b * ph.cos();
            let err = y - fit;
            sig_energy += fit * fit;
            noise_energy += err * err;
        }
        let snr_db = 10.0 * (sig_energy / noise_energy.max(1e-15)).log10();
        let gain_db = 20.0 * (amp / 0.5).log10();
        (snr_db, gain_db)
    }

    #[test]
    fn resampler_meets_snr_and_passband_flatness() {
        for rate in [48_000u32, 44_100, 16_000] {
            let (snr, gain) = measure_sine_snr_db(rate, 1000.0);
            assert!(snr >= 60.0, "rate {rate} 1 kHz SNR = {snr:.2} dB (< 60)");
            assert!(gain.abs() <= 0.5, "rate {rate} 1 kHz gain = {gain:.3} dB");
        }
        for rate in [48_000u32, 44_100] {
            let (snr, gain) = measure_sine_snr_db(rate, 10_000.0);
            assert!(snr >= 60.0, "rate {rate} 10 kHz SNR = {snr:.2} dB (< 60)");
            assert!(gain.abs() <= 0.5, "rate {rate} 10 kHz gain = {gain:.3} dB");
        }
    }
}
