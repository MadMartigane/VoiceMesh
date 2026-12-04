//! Whisper log-mel features for Pipecat Smart Turn v3.
//!
//! A faithful port of what Smart Turn's `inference.py` does with the
//! `transformers` `WhisperFeatureExtractor(chunk_length=8)` (checked on
//! 2026-12-03 in `pipecat-ai/smart-turn` and `transformers`):
//!
//! 1. keep the last 8 s of 16 kHz audio, or pad with zeros at the start;
//! 2. normalise the 8 s to zero mean and unit variance (`do_normalize=True`);
//! 3. short-time Fourier transform: 400-sample periodic Hann window, hop 160,
//!    centred with reflect padding, power spectrum;
//! 4. 80 mel filters, Slaney scale and Slaney normalisation, 0 to 8 kHz;
//! 5. `log10(max(mel, 1e-10))`, drop the last frame (800 frames remain);
//! 6. clamp to `max - 8`, then `(x + 4) / 4`.
//!
//! The test compares the result with values computed by `transformers`.

use std::f64::consts::PI;
use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

/// Sample rate of the audio.
pub const SAMPLE_RATE: usize = 16_000;
/// Seconds of audio Smart Turn looks at.
pub const SECONDS: usize = 8;
/// Samples of audio Smart Turn looks at.
pub const SAMPLES: usize = SAMPLE_RATE * SECONDS;
/// Mel bands.
pub const N_MELS: usize = 80;
/// Frames of the feature matrix.
pub const FRAMES: usize = SAMPLES / HOP;

const N_FFT: usize = 400;
const HOP: usize = 160;
const BINS: usize = N_FFT / 2 + 1;

/// Computes the feature matrix; build it once and reuse it.
pub struct MelExtractor {
    window: Vec<f64>,
    /// For each mel band: its first frequency bin and its non-zero weights.
    bands: Vec<(usize, Vec<f64>)>,
    fft: Arc<dyn Fft<f64>>,
}

fn hertz_to_mel(frequency: f64) -> f64 {
    let min_log_hertz = 1_000.0;
    let min_log_mel = 15.0;
    let log_step = 27.0 / 6.4_f64.ln();
    if frequency >= min_log_hertz {
        min_log_mel + (frequency / min_log_hertz).ln() * log_step
    } else {
        3.0 * frequency / 200.0
    }
}

fn mel_to_hertz(mel: f64) -> f64 {
    let min_log_hertz = 1_000.0;
    let min_log_mel = 15.0;
    let log_step = 6.4_f64.ln() / 27.0;
    if mel >= min_log_mel {
        min_log_hertz * (log_step * (mel - min_log_mel)).exp()
    } else {
        200.0 * mel / 3.0
    }
}

fn linspace(start: f64, end: f64, count: usize) -> Vec<f64> {
    (0..count)
        .map(|index| start + (end - start) * index as f64 / (count - 1) as f64)
        .collect()
}

/// The Slaney mel filter bank of `transformers.audio_utils.mel_filter_bank`.
fn mel_filters() -> Vec<f64> {
    let fft_frequencies = linspace(0.0, (SAMPLE_RATE / 2) as f64, BINS);
    let mel_points = linspace(hertz_to_mel(0.0), hertz_to_mel(8_000.0), N_MELS + 2);
    let filter_frequencies: Vec<f64> = mel_points.into_iter().map(mel_to_hertz).collect();
    let mut filters = vec![0.0; BINS * N_MELS];
    for (bin, frequency) in fft_frequencies.iter().enumerate() {
        for mel in 0..N_MELS {
            let low = filter_frequencies[mel];
            let centre = filter_frequencies[mel + 1];
            let high = filter_frequencies[mel + 2];
            let down = (frequency - low) / (centre - low);
            let up = (high - frequency) / (high - centre);
            let weight = down.min(up).max(0.0);
            let norm = 2.0 / (high - low);
            filters[bin * N_MELS + mel] = weight * norm;
        }
    }
    filters
}

/// The last [`SAMPLES`] of `audio`, or `audio` padded with zeros at the start.
pub fn last_seconds(audio: &[f32]) -> Vec<f32> {
    if audio.len() >= SAMPLES {
        audio[audio.len() - SAMPLES..].to_vec()
    } else {
        let mut padded = vec![0.0; SAMPLES - audio.len()];
        padded.extend_from_slice(audio);
        padded
    }
}

impl MelExtractor {
    pub fn new() -> Self {
        let window = (0..N_FFT)
            .map(|n| 0.5 - 0.5 * (2.0 * PI * n as f64 / N_FFT as f64).cos())
            .collect();
        let filters = mel_filters();
        let bands = (0..N_MELS)
            .map(|mel| {
                let weights: Vec<f64> = (0..BINS).map(|bin| filters[bin * N_MELS + mel]).collect();
                let first = weights.iter().position(|w| *w > 0.0).unwrap_or(0);
                let last = weights.iter().rposition(|w| *w > 0.0).unwrap_or(0);
                (first, weights[first..=last.max(first)].to_vec())
            })
            .collect();
        Self {
            window,
            bands,
            fft: FftPlanner::new().plan_fft_forward(N_FFT),
        }
    }

    /// The `1 × 80 × 800` input of Smart Turn, flattened (mel-major), for the
    /// last 8 s of `audio` (16 kHz, -1.0 to 1.0).
    pub fn features(&self, audio: &[f32]) -> Vec<f32> {
        let audio = last_seconds(audio);
        let count = audio.len() as f64;
        let mean = audio.iter().map(|s| f64::from(*s)).sum::<f64>() / count;
        let variance = audio
            .iter()
            .map(|s| (f64::from(*s) - mean).powi(2))
            .sum::<f64>()
            / count;
        let scale = 1.0 / (variance + 1e-7).sqrt();
        let normalised: Vec<f64> = audio
            .iter()
            .map(|s| (f64::from(*s) - mean) * scale)
            .collect();

        // Centre the frames with reflect padding (numpy `mode="reflect"`).
        let half = N_FFT / 2;
        let length = normalised.len();
        let mut padded = Vec::with_capacity(length + 2 * half);
        padded.extend((1..=half).rev().map(|index| normalised[index]));
        padded.extend_from_slice(&normalised);
        padded.extend((1..=half).map(|offset| normalised[length - 1 - offset]));

        let frames = 1 + (padded.len() - N_FFT) / HOP;
        let mut log_mel = vec![0.0_f64; N_MELS * FRAMES];
        let mut buffer = vec![Complex::new(0.0, 0.0); N_FFT];
        let mut power = [0.0_f64; BINS];
        // 801 frames for 8 s; the last one is dropped, as in `transformers`.
        for frame in 0..(frames - 1).min(FRAMES) {
            let start = frame * HOP;
            for (index, value) in buffer.iter_mut().enumerate() {
                *value = Complex::new(padded[start + index] * self.window[index], 0.0);
            }
            self.fft.process(&mut buffer);
            for (bin, value) in power.iter_mut().enumerate() {
                *value = buffer[bin].norm_sqr();
            }
            for (mel, (first, weights)) in self.bands.iter().enumerate() {
                let energy: f64 = weights
                    .iter()
                    .zip(&power[*first..])
                    .map(|(weight, value)| weight * value)
                    .sum();
                log_mel[mel * FRAMES + frame] = energy.max(1e-10).log10();
            }
        }
        let max = log_mel.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        log_mel
            .into_iter()
            .map(|value| ((value.max(max - 8.0) + 4.0) / 4.0) as f32)
            .collect()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The reference signal of the test: 3 s of 440 Hz plus a rising 3 kHz tone.
    pub fn reference_signal() -> Vec<f32> {
        let count = 3 * SAMPLE_RATE;
        (0..count)
            .map(|n| {
                let t = n as f64 / SAMPLE_RATE as f64;
                let ramp = n as f64 / count as f64;
                (0.3 * (2.0 * PI * 440.0 * t).sin() + 0.1 * (2.0 * PI * 3_000.0 * t).sin() * ramp)
                    as f32
            })
            .collect()
    }

    #[test]
    fn filter_bank_matches_transformers() {
        let filters = mel_filters();
        let at = |bin: usize, mel: usize| filters[bin * N_MELS + mel];
        assert!((at(1, 0) - 0.024_862_59).abs() < 1e-7);
        assert!((at(190, 78) - 0.001_194_42).abs() < 1e-7);
        assert_eq!(at(3, 1), 0.0);
        assert!((filters.iter().sum::<f64>() - 1.999_024_102_9).abs() < 1e-6);
    }

    #[test]
    fn short_audio_is_padded_at_the_start() {
        let padded = last_seconds(&[1.0, 2.0]);
        assert_eq!(padded.len(), SAMPLES);
        assert_eq!(&padded[SAMPLES - 2..], &[1.0, 2.0]);
        assert_eq!(padded[0], 0.0);
        let long = vec![0.5; SAMPLES + 10];
        assert_eq!(last_seconds(&long).len(), SAMPLES);
    }

    #[test]
    fn features_match_transformers() {
        // Reference values from `WhisperFeatureExtractor(chunk_length=8)` with
        // `do_normalize=True`, on the same signal padded to 8 s at the start.
        let features = MelExtractor::new().features(&reference_signal());
        assert_eq!(features.len(), N_MELS * FRAMES);
        let at = |mel: usize, frame: usize| features[mel * FRAMES + frame];
        for (mel, frame, expected) in [
            (0, 0, -0.233_481),
            (10, 700, 1.677_053),
            (40, 799, 0.151_740),
            (79, 500, 0.096_109),
            (79, 799, -0.105_775),
            (1, 501, 0.653_429),
        ] {
            let value = at(mel, frame);
            assert!(
                (value - expected).abs() < 1e-3,
                "({mel}, {frame}): {value} instead of {expected}"
            );
        }
        let mean = features.iter().map(|v| f64::from(*v)).sum::<f64>() / features.len() as f64;
        assert!((mean - -0.182_658_8).abs() < 1e-4, "mean {mean}");
        let max = features.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!((max - 1.766_519).abs() < 1e-3, "max {max}");
    }
}
