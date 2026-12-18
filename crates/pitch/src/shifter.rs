use std::f32::consts::TAU;

use crate::fft::Fft;

/// 2048 samples is about 43 ms at 48 kHz: long enough to resolve the low
/// notes of a bass line, short enough to keep drum hits from smearing far.
pub const FRAME: usize = 2048;
const OVERSAMPLING: usize = 8;
const HOP: usize = FRAME / OVERSAMPLING;
const BINS: usize = FRAME / 2 + 1;

/// How many samples the output trails the input, at every speed.
pub const LATENCY: usize = FRAME - HOP;

/// The pitch arriving already moved by the playback speed is moved back by
/// its inverse. At normal speed the input passes through untouched.
pub fn shift_for(speed: f32) -> Option<f32> {
    ((speed - 1.0).abs() > f32::EPSILON).then(|| speed.recip())
}

#[allow(
    clippy::cast_precision_loss,
    reason = "bin indexes stay far below 2^24, which f32 holds exactly"
)]
fn bin_number(bin: usize) -> f32 {
    bin as f32
}

/// How many bins a peak at `bin` moves when its pitch is scaled by `shift`.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a bin count well inside isize, rounded to a whole bin"
)]
fn peak_offset(bin: usize, shift: f32) -> isize {
    (bin_number(bin) * (shift - 1.0)).round() as isize
}

/// Brings a phase difference into -π..=π.
fn wrap(phase: f32) -> f32 {
    phase - TAU * (phase / TAU).round()
}

/// One channel's history: the samples the next frame reads, the overlapping
/// synthesized frames still being added up, the samples ready to play, each
/// bin's phase in the last frame analyzed, and each bin's phase in the output.
struct Channel {
    input: Vec<f32>,
    accumulator: Vec<f32>,
    output: Vec<f32>,
    last_phase: Vec<f32>,
    phase_sum: Vec<f32>,
}

impl Channel {
    fn new() -> Channel {
        Channel {
            input: vec![0.0; FRAME],
            accumulator: vec![0.0; FRAME],
            output: vec![0.0; HOP],
            last_phase: vec![0.0; BINS],
            phase_sum: vec![0.0; BINS],
        }
    }
}

/// The work space every channel's frames share.
struct Vocoder {
    fft: Fft,
    window: Vec<f32>,
    scale: f32,
    real: Vec<f32>,
    imaginary: Vec<f32>,
    magnitudes: Vec<f32>,
    phases: Vec<f32>,
    peaks: Vec<usize>,
}

impl Vocoder {
    fn new() -> Vocoder {
        let window: Vec<f32> = (0..FRAME)
            .map(|index| 0.5 - 0.5 * (TAU * bin_number(index) / bin_number(FRAME)).cos())
            .collect();

        // Each output sample is the sum of OVERSAMPLING windowed frames, and
        // the inverse transform does not divide by the frame size.
        let overlap: f32 = (0..OVERSAMPLING)
            .map(|frame| window[frame * HOP].powi(2))
            .sum();
        let scale = 1.0 / (overlap * bin_number(FRAME));

        Vocoder {
            fft: Fft::new(FRAME),
            window,
            scale,
            real: vec![0.0; FRAME],
            imaginary: vec![0.0; FRAME],
            magnitudes: vec![0.0; BINS],
            phases: vec![0.0; BINS],
            peaks: Vec::with_capacity(BINS),
        }
    }

    /// Analyzes the channel's latest frame, moves each spectral peak and the
    /// bins around it together by `shift`, and adds the rebuilt frame to the
    /// channel's output. Each peak's output phase advances at its measured
    /// frequency times `shift`, and the bins around it keep their phases
    /// relative to it, so a note keeps its shape and loudness.
    fn frame(&mut self, channel: &mut Channel, shift: f32) {
        let expected = TAU / bin_number(OVERSAMPLING);

        for index in 0..FRAME {
            self.real[index] = channel.input[index] * self.window[index];
            self.imaginary[index] = 0.0;
        }

        self.fft
            .transform(&mut self.real, &mut self.imaginary, false);

        for bin in 0..BINS {
            let phase = self.imaginary[bin].atan2(self.real[bin]);
            let advance = phase - channel.last_phase[bin] - bin_number(bin) * expected;
            let frequency = bin_number(bin) + wrap(advance) / expected;

            channel.last_phase[bin] = phase;
            channel.phase_sum[bin] =
                (channel.phase_sum[bin] + frequency * shift * expected).rem_euclid(TAU);

            self.magnitudes[bin] = 2.0 * self.real[bin].hypot(self.imaginary[bin]);
            self.phases[bin] = phase;
        }

        self.peaks.clear();
        self.peaks.extend((1..BINS - 1).filter(|bin| {
            self.magnitudes[*bin] > self.magnitudes[bin - 1]
                && self.magnitudes[*bin] >= self.magnitudes[bin + 1]
        }));

        self.real.fill(0.0);
        self.imaginary.fill(0.0);

        for (index, peak) in self.peaks.iter().enumerate() {
            let first = index
                .checked_sub(1)
                .map_or(0, |before| (self.peaks[before] + peak) / 2 + 1);
            let last = self
                .peaks
                .get(index + 1)
                .map_or(BINS, |after| (peak + after) / 2 + 1);

            let offset = peak_offset(*peak, shift);
            let rotation = channel.phase_sum[*peak] - self.phases[*peak];

            for bin in first..last {
                if let Some(target) = bin
                    .checked_add_signed(offset)
                    .filter(|target| *target < BINS)
                {
                    let phase = self.phases[bin] + rotation;

                    self.real[target] += self.magnitudes[bin] * phase.cos();
                    self.imaginary[target] += self.magnitudes[bin] * phase.sin();
                }
            }
        }

        self.fft
            .transform(&mut self.real, &mut self.imaginary, true);

        for index in 0..FRAME {
            channel.accumulator[index] += self.window[index] * self.real[index] * self.scale;
        }

        channel.output.copy_from_slice(&channel.accumulator[..HOP]);
        channel.accumulator.copy_within(HOP.., 0);
        channel.accumulator[FRAME - HOP..].fill(0.0);
        channel.input.copy_within(HOP.., 0);
    }
}

/// Moves the pitch of several channels of audio, one block at a time, back
/// by the speed it was played at.
pub struct Shifter {
    channels: Vec<Channel>,
    vocoder: Vocoder,
    /// Where the next sample goes in each channel's input, from LATENCY up
    /// to FRAME.
    filled: usize,
    /// One block of samples per channel, replaced by the output in place.
    pub buffers: Vec<Vec<f32>>,
}

impl Shifter {
    pub fn new(channels: usize, block: usize) -> Shifter {
        Shifter {
            channels: (0..channels).map(|_| Channel::new()).collect(),
            vocoder: Vocoder::new(),
            filled: LATENCY,
            buffers: vec![vec![0.0; block]; channels],
        }
    }

    /// Replaces the first `frames` samples of each buffer with the output.
    /// Frames are analyzed at every speed, so a change of speed carries on
    /// from the phases already measured.
    pub fn process(&mut self, frames: usize, speed: f32) {
        let shift = shift_for(speed);

        for index in 0..frames {
            for (channel, buffer) in self.channels.iter_mut().zip(&mut self.buffers) {
                channel.input[self.filled] = buffer[index];

                let ready = self.filled - LATENCY;
                buffer[index] = match shift {
                    Some(_) => channel.output[ready],
                    None => channel.input[ready],
                };
            }

            self.filled += 1;

            if self.filled == FRAME {
                self.filled = LATENCY;

                for channel in &mut self.channels {
                    self.vocoder.frame(channel, shift.unwrap_or(1.0));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;
    const SECOND: usize = 48_000;
    const BLOCK: usize = 128;

    fn sine(frequency: f32, length: usize) -> Vec<f32> {
        (0..length)
            .map(|index| 0.5 * (TAU * frequency * bin_number(index) / SAMPLE_RATE).sin())
            .collect()
    }

    /// Runs one channel through a shifter in blocks.
    fn run(input: &[f32], speed: f32) -> Vec<f32> {
        let mut shifter = Shifter::new(1, BLOCK);

        input
            .chunks(BLOCK)
            .flat_map(|block| {
                shifter.buffers[0][..block.len()].copy_from_slice(block);
                shifter.process(block.len(), speed);
                shifter.buffers[0][..block.len()].to_vec()
            })
            .collect()
    }

    /// The frequency of a steady tone, from how often it crosses zero going up.
    fn frequency(samples: &[f32]) -> f32 {
        let rising = samples
            .windows(2)
            .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
            .count();

        bin_number(rising) * SAMPLE_RATE / bin_number(samples.len())
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / bin_number(samples.len()))
            .sqrt()
    }

    /// The part of the output after the shifter has settled.
    fn settled(output: &[f32]) -> &[f32] {
        &output[FRAME * 4..]
    }

    #[test]
    fn normal_speed_passes_the_input_through_after_the_latency() {
        let input = sine(440.0, FRAME * 4);

        let output = run(&input, 1.0);

        assert!(output[..LATENCY].iter().all(|sample| *sample == 0.0));
        assert_eq!(output[LATENCY..], input[..input.len() - LATENCY]);
    }

    #[test]
    fn double_speed_moves_the_pitch_down_an_octave() {
        let output = run(&sine(880.0, SECOND), 2.0);

        assert!((frequency(settled(&output)) - 440.0).abs() < 10.0);
    }

    #[test]
    fn half_speed_moves_the_pitch_up_an_octave() {
        let output = run(&sine(220.0, SECOND), 0.5);

        assert!((frequency(settled(&output)) - 440.0).abs() < 10.0);
    }

    #[test]
    fn a_small_change_of_speed_moves_the_pitch_by_its_inverse() {
        let output = run(&sine(500.0, SECOND), 1.25);

        assert!((frequency(settled(&output)) - 400.0).abs() < 10.0);
    }

    #[test]
    fn a_shifted_tone_stays_within_a_decibel_of_its_loudness() {
        let input = sine(660.0, SECOND);

        for speed in [0.5, 0.75, 1.25, 1.5, 2.0] {
            let output = run(&input, speed);

            let decibels = 20.0 * (rms(settled(&output)) / rms(&input)).log10();
            assert!(decibels.abs() < 1.0, "{speed}: {decibels} dB");
        }
    }

    #[test]
    fn silence_stays_silent_at_every_speed() {
        for speed in [0.5, 1.0, 1.5, 2.0] {
            let output = run(&vec![0.0; FRAME * 3], speed);

            assert!(output.iter().all(|sample| *sample == 0.0), "{speed}");
        }
    }

    #[test]
    fn energy_moved_past_the_top_bin_is_dropped() {
        let output = run(&sine(16_000.0, FRAME * 6), 0.5);

        assert!(rms(settled(&output)) < 0.01);
    }

    #[test]
    fn channels_are_shifted_separately() {
        let mut shifter = Shifter::new(2, BLOCK);
        let tone = sine(880.0, SECOND);
        let mut left = Vec::new();
        let mut right = Vec::new();

        for block in tone.chunks(BLOCK) {
            shifter.buffers[0].copy_from_slice(block);
            shifter.buffers[1].fill(0.0);
            shifter.process(BLOCK, 2.0);
            left.extend_from_slice(&shifter.buffers[0]);
            right.extend_from_slice(&shifter.buffers[1]);
        }

        assert!((frequency(settled(&left)) - 440.0).abs() < 10.0);
        assert!(right.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn only_normal_speed_passes_through() {
        assert_eq!(shift_for(1.0), None);
        assert_eq!(shift_for(2.0), Some(0.5));
        assert_eq!(shift_for(0.5), Some(2.0));
    }

    #[test]
    fn phase_differences_wrap_into_a_half_turn_either_way() {
        assert!((wrap(3.0 * PI).abs() - PI).abs() < 1e-5);
        assert!((wrap(-0.5) + 0.5).abs() < 1e-6);
    }
}
