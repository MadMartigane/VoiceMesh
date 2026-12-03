//! Converts the microphone signal (any sample rate) to 16 kHz with a real
//! anti-aliasing low-pass filter.
//!
//! The filter is a Kaiser-windowed sinc evaluated at the fractional position of
//! every output sample (band-limited interpolation). One kernel serves every
//! ratio: when downsampling (44.1 or 48 kHz to 16 kHz) its cutoff sits below the
//! output Nyquist frequency (8 kHz), so the energy above 8 kHz is removed instead
//! of folding back into the speech band; when upsampling (a Bluetooth headset at
//! 8 kHz) its cutoff sits below the input Nyquist frequency.
//!
//! Milestone 1 averaged the input samples of each output sample in the worklet
//! (a box filter, a weak low-pass). The logic now lives here, in Rust, so that it
//! is tested by `cargo test` without a browser.

use std::f64::consts::PI;

/// Output sample rate expected by Scribe, the local VAD and Smart Turn.
pub const OUTPUT_RATE: u32 = 16_000;

/// Cutoff as a fraction of the lower of the two Nyquist frequencies' sample
/// rate: 0.45 × 16 kHz = 7.2 kHz, the middle of the transition band.
const CUTOFF_FRACTION: f64 = 0.45;

/// Half-width of the kernel, in periods of the lower sample rate. 24 periods of
/// 16 kHz are 1.5 ms, which puts the stop band edge just under 8 kHz.
const HALF_WIDTH_PERIODS: f64 = 24.0;

/// Kaiser window shape: about 80 dB of stop band attenuation.
const KAISER_BETA: f64 = 7.857;

/// Points of the kernel table per input sample (linear interpolation in between).
const TABLE_RESOLUTION: usize = 512;

/// Streaming resampler from `input_rate` to [`OUTPUT_RATE`].
pub struct Resampler {
    /// Input samples per output sample.
    step: f64,
    /// Half-width of the kernel, in input samples.
    half_width: f64,
    /// Kernel values from 0 to `half_width` input samples, `TABLE_RESOLUTION` per sample.
    table: Vec<f32>,
    /// Pending input: history for the left half of the kernel plus new samples.
    buffer: Vec<f32>,
    /// Output samples produced so far.
    produced: u64,
    /// Input samples dropped from the front of `buffer` so far.
    dropped: u64,
    passthrough: bool,
}

/// Zeroth-order modified Bessel function of the first kind (series expansion).
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half = x / 2.0;
    for k in 1..50 {
        let factor = half / f64::from(k);
        term *= factor * factor;
        sum += term;
        if term < sum * 1e-12 {
            break;
        }
    }
    sum
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

impl Resampler {
    /// A resampler for a device running at `input_rate` Hz.
    pub fn new(input_rate: u32) -> Self {
        let input = f64::from(input_rate.max(1));
        let output = f64::from(OUTPUT_RATE);
        let step = input / output;
        let lower = input.min(output);
        // Cutoff in cycles per input sample, and half-width in input samples.
        let cutoff = CUTOFF_FRACTION * lower / input;
        let half_width = (HALF_WIDTH_PERIODS * input / lower).ceil();
        let norm = bessel_i0(KAISER_BETA);
        let points = (half_width as usize) * TABLE_RESOLUTION + 2;
        let table = (0..points)
            .map(|index| {
                let distance = index as f64 / TABLE_RESOLUTION as f64;
                let ratio = (distance / half_width).min(1.0);
                let window = bessel_i0(KAISER_BETA * (1.0 - ratio * ratio).sqrt()) / norm;
                (2.0 * cutoff * sinc(2.0 * cutoff * distance) * window) as f32
            })
            .collect();
        let buffer = vec![0.0; half_width as usize];
        Self {
            step,
            half_width,
            table,
            buffer,
            produced: 0,
            dropped: 0,
            passthrough: input_rate == OUTPUT_RATE,
        }
    }

    /// Position of the next output sample, in input samples from `buffer[0]`.
    fn position(&self) -> f64 {
        self.half_width + self.produced as f64 * self.step - self.dropped as f64
    }

    /// Kernel value at `distance` input samples from the centre.
    fn kernel(&self, distance: f64) -> f32 {
        let distance = distance.abs();
        if distance >= self.half_width {
            return 0.0;
        }
        let scaled = distance * TABLE_RESOLUTION as f64;
        let index = scaled as usize;
        let fraction = (scaled - index as f64) as f32;
        let low = self.table[index];
        let high = self.table[index + 1];
        low + (high - low) * fraction
    }

    /// Feeds input samples and returns the 16 kHz samples that are ready.
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if self.passthrough {
            return input.to_vec();
        }
        self.buffer.extend_from_slice(input);
        let available = self.buffer.len() as f64;
        let mut output = Vec::with_capacity((input.len() as f64 / self.step) as usize + 2);
        loop {
            // Computed from the counters, not accumulated, so that the block size
            // never changes the result.
            let centre = self.position();
            if centre + self.half_width >= available {
                break;
            }
            let first = (centre - self.half_width).ceil().max(0.0) as usize;
            let last = ((centre + self.half_width).floor() as usize).min(self.buffer.len() - 1);
            let mut sum = 0.0_f32;
            for index in first..=last {
                let distance = centre - index as f64;
                sum += self.buffer[index] * self.kernel(distance);
            }
            output.push(sum);
            self.produced += 1;
        }
        // Drop the input that no future output sample can reach.
        let keep_from =
            ((self.position() - self.half_width).floor().max(0.0) as usize).min(self.buffer.len());
        if keep_from > 0 {
            self.buffer.drain(..keep_from);
            self.dropped += keep_from as u64;
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, frequency: f64, seconds: f64) -> Vec<f32> {
        let count = (f64::from(rate) * seconds) as usize;
        (0..count)
            .map(|n| (0.5 * (2.0 * PI * frequency * n as f64 / f64::from(rate)).sin()) as f32)
            .collect()
    }

    /// RMS of the steady part (skips the filter's start-up and tail).
    fn steady_rms(samples: &[f32]) -> f64 {
        let skip = samples.len() / 10;
        let part = &samples[skip..samples.len() - skip];
        (part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64).sqrt()
    }

    fn gain_db(input_rate: u32, frequency: f64) -> f64 {
        let input = sine(input_rate, frequency, 1.0);
        let output = Resampler::new(input_rate).process(&input);
        20.0 * (steady_rms(&output) / steady_rms(&input)).log10()
    }

    #[test]
    fn speech_band_passes_at_44_1_and_48_khz() {
        for rate in [44_100, 48_000] {
            for frequency in [200.0, 1_000.0, 3_000.0, 6_000.0] {
                let gain = gain_db(rate, frequency);
                assert!(gain.abs() < 0.2, "{rate} Hz, {frequency} Hz: {gain:.2} dB");
            }
        }
    }

    #[test]
    fn energy_above_8_khz_is_removed() {
        for rate in [44_100, 48_000] {
            for frequency in [8_500.0, 10_000.0, 12_000.0, 15_000.0, 20_000.0] {
                let gain = gain_db(rate, frequency);
                assert!(gain < -60.0, "{rate} Hz, {frequency} Hz: {gain:.1} dB");
            }
        }
    }

    #[test]
    fn the_box_filter_of_milestone_1_let_aliasing_through() {
        // Reference point for the test above: averaging 3 samples at 48 kHz
        // attenuates a 12 kHz sine by only about 9.5 dB.
        let input = sine(48_000, 12_000.0, 1.0);
        let boxed: Vec<f32> = input
            .chunks(3)
            .map(|c| c.iter().sum::<f32>() / 3.0)
            .collect();
        let gain = 20.0 * (steady_rms(&boxed) / steady_rms(&input)).log10();
        assert!(gain > -20.0, "box filter: {gain:.1} dB");
    }

    #[test]
    fn sixteen_khz_input_is_untouched() {
        let input = sine(16_000, 1_000.0, 0.1);
        assert_eq!(Resampler::new(16_000).process(&input), input);
    }

    #[test]
    fn upsampling_from_8_khz_keeps_the_speech_band() {
        let input = sine(8_000, 1_000.0, 1.0);
        let output = Resampler::new(8_000).process(&input);
        assert!(
            (output.len() as i64 - 16_000).abs() < 100,
            "{}",
            output.len()
        );
        let gain = 20.0 * (steady_rms(&output) / steady_rms(&input)).log10();
        assert!(gain.abs() < 0.2, "{gain:.2} dB");
    }

    #[test]
    fn produces_16_000_samples_per_second() {
        for rate in [8_000, 22_050, 44_100, 48_000, 96_000] {
            let mut resampler = Resampler::new(rate);
            let input = vec![0.0; rate as usize];
            let mut produced = 0;
            for block in input.chunks(128) {
                produced += resampler.process(block).len();
            }
            // The kernel's half-width is still waiting in the buffer.
            assert!(
                (15_900..=16_000).contains(&produced),
                "{rate} Hz: {produced}"
            );
        }
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = sine(44_100, 440.0, 0.2);
        let whole = Resampler::new(44_100).process(&input);
        let mut resampler = Resampler::new(44_100);
        let mut pieces = Vec::new();
        for block in input.chunks(97) {
            pieces.extend(resampler.process(block));
        }
        assert_eq!(whole.len(), pieces.len());
        for (a, b) in whole.iter().zip(&pieces) {
            assert!((a - b).abs() < 1e-6);
        }
    }
}
