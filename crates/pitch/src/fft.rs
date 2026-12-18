use std::f32::consts::TAU;

/// An in-place radix-2 FFT of one power-of-two size.
pub struct Fft {
    size: usize,
    cosines: Vec<f32>,
    sines: Vec<f32>,
    reversed: Vec<usize>,
}

#[allow(
    clippy::cast_precision_loss,
    reason = "indexes and sizes stay far below 2^24, which f32 holds exactly"
)]
fn angle(index: usize, size: usize) -> f32 {
    TAU * index as f32 / size as f32
}

impl Fft {
    pub fn new(size: usize) -> Fft {
        assert!(size.is_power_of_two(), "the FFT size is a power of two");

        let bits = size.trailing_zeros();
        let reversed = (0..size)
            .map(|index| index.reverse_bits() >> (usize::BITS - bits))
            .collect();

        let (cosines, sines) = (0..size / 2)
            .map(|index| {
                let angle = angle(index, size);
                (angle.cos(), angle.sin())
            })
            .unzip();

        Fft {
            size,
            cosines,
            sines,
            reversed,
        }
    }

    /// Transforms in place. The inverse turns the exponent's sign and does
    /// not divide by the size.
    pub fn transform(&self, real: &mut [f32], imaginary: &mut [f32], inverse: bool) {
        for index in 0..self.size {
            let target = self.reversed[index];

            if target > index {
                real.swap(index, target);
                imaginary.swap(index, target);
            }
        }

        let sign = if inverse { 1.0 } else { -1.0 };
        let mut length = 2;

        while length <= self.size {
            let half = length / 2;
            let stride = self.size / length;

            for start in (0..self.size).step_by(length) {
                for offset in 0..half {
                    let cosine = self.cosines[offset * stride];
                    let sine = sign * self.sines[offset * stride];
                    let even = start + offset;
                    let odd = even + half;

                    let odd_real = real[odd] * cosine - imaginary[odd] * sine;
                    let odd_imaginary = real[odd] * sine + imaginary[odd] * cosine;

                    real[odd] = real[even] - odd_real;
                    imaginary[odd] = imaginary[even] - odd_imaginary;
                    real[even] += odd_real;
                    imaginary[even] += odd_imaginary;
                }
            }

            length *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_impulse_has_a_flat_spectrum() {
        let fft = Fft::new(8);
        let mut real = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut imaginary = [0.0; 8];

        fft.transform(&mut real, &mut imaginary, false);

        assert!(real.iter().all(|value| (value - 1.0).abs() < 1e-6));
        assert!(imaginary.iter().all(|value| value.abs() < 1e-6));
    }

    #[test]
    fn a_cosine_lands_in_its_bin_and_the_mirror_bin() {
        let size = 16;
        let fft = Fft::new(size);
        let mut real: Vec<f32> = (0..size)
            .map(|index| angle(3 * index, size).cos())
            .collect();
        let mut imaginary = vec![0.0; size];

        fft.transform(&mut real, &mut imaginary, false);

        for (bin, value) in real.iter().enumerate() {
            let expected = if bin == 3 || bin == size - 3 {
                8.0
            } else {
                0.0
            };
            assert!((value - expected).abs() < 1e-4, "bin {bin}: {value}");
        }
    }

    #[test]
    fn the_inverse_returns_the_signal_times_the_size() {
        let fft = Fft::new(32);
        let signal: Vec<f32> = (0..32).map(|index| angle(index % 7, 7) - 3.0).collect();
        let mut real = signal.clone();
        let mut imaginary = vec![0.0; 32];

        fft.transform(&mut real, &mut imaginary, false);
        fft.transform(&mut real, &mut imaginary, true);

        for (restored, original) in real.iter().zip(&signal) {
            assert!((restored / 32.0 - original).abs() < 1e-4);
        }
    }

    #[test]
    #[should_panic(expected = "the FFT size is a power of two")]
    fn a_size_that_is_not_a_power_of_two_is_refused() {
        Fft::new(12);
    }
}
