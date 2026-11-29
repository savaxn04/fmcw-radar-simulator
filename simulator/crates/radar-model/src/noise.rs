//! Seeded sample-domain AWGN, with a versioned algorithm and no global RNG.
use crate::{waveform::RampDirection, ModelError};
use std::f64::consts::TAU;

/// Standard deviation in the same relative IF units as the coherent scene sum.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Awgn {
    standard_deviation: f64,
    seed: u64,
}

impl Awgn {
    pub fn new(standard_deviation: f64, seed: u64) -> Result<Self, ModelError> {
        if !standard_deviation.is_finite() || standard_deviation < 0.0 {
            return Err(ModelError(
                "noise standard deviation must be finite and nonnegative",
            ));
        }
        Ok(Self {
            standard_deviation,
            seed,
        })
    }
    pub fn standard_deviation(self) -> f64 {
        self.standard_deviation
    }
    pub fn seed(self) -> u64 {
        self.seed
    }

    /// Distinct, reproducible slope streams. No state is reset at chirp boundaries.
    pub fn generator(self, direction: RampDirection) -> GaussianNoise {
        let salt = match direction {
            RampDirection::Up => 0,
            RampDirection::Down => 0xd1b54a32d192ed03,
        };
        GaussianNoise {
            state: self.seed ^ salt,
            spare: None,
            standard_deviation: self.standard_deviation,
        }
    }
}

/// SplitMix64 + Box-Muller v1. Same build/platform reproducibility; not cryptographic.
pub struct GaussianNoise {
    state: u64,
    spare: Option<f64>,
    standard_deviation: f64,
}

impl GaussianNoise {
    // SplitMix64 by Sebastiano Vigna, public-domain reference:
    // https://prng.di.unimi.it/splitmix64.c (accessed 2026-09-27).
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    fn uniform_open(&mut self) -> f64 {
        // Exactly representable 52-bit cell midpoints: neither endpoint is possible.
        ((self.next_u64() >> 12) as f64 + 0.5) / 4_503_599_627_370_496.0
    }

    pub fn sample(&mut self) -> Result<f64, ModelError> {
        if self.standard_deviation == 0.0 {
            return Ok(0.0);
        }
        let z = match self.spare.take() {
            Some(z) => z,
            None => {
                let radius = (-2.0 * self.uniform_open().ln()).sqrt();
                let angle = TAU * self.uniform_open();
                self.spare = Some(radius * angle.sin());
                radius * angle.cos()
            }
        };
        let value = self.standard_deviation * z;
        if !value.is_finite() {
            return Err(ModelError("noise sample overflow"));
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn splitmix_reference_sequence_and_open_uniforms() {
        let mut rng = Awgn::new(1.0, 0).unwrap().generator(RampDirection::Up);
        assert_eq!(rng.next_u64(), 0xe220a8397b1dcdaf);
        assert_eq!(rng.next_u64(), 0x6e789e6aa1b965f4);
        for _ in 0..1000 {
            let u = rng.uniform_open();
            assert!(u > 0.0 && u < 1.0);
        }
    }

    #[test]
    fn gaussian_mean_variance_and_lag_correlations() {
        let sigma = 0.2;
        let mut rng = Awgn::new(sigma, 0x5eed2026)
            .unwrap()
            .generator(RampDirection::Up);
        let x: Vec<_> = (0..160_000).map(|_| rng.sample().unwrap()).collect();
        let mean = x.iter().sum::<f64>() / x.len() as f64;
        let variance = x.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / x.len() as f64;
        assert!(mean.abs() < 6.0 * sigma / (x.len() as f64).sqrt());
        assert!((variance / sigma.powi(2) - 1.0).abs() < 0.03);
        for lag in [1, 2500] {
            let covariance = x[..x.len() - lag]
                .iter()
                .zip(&x[lag..])
                .map(|(a, b)| (a - mean) * (b - mean))
                .sum::<f64>()
                / (x.len() - lag) as f64;
            assert!((covariance / variance).abs() < 0.015);
        }
    }

    #[test]
    fn noise_validation_zero_and_reproducible_streams() {
        for sigma in [-1.0, f64::INFINITY, f64::NAN] {
            assert!(Awgn::new(sigma, 7).is_err());
        }
        assert_eq!(
            Awgn::new(0.0, 7)
                .unwrap()
                .generator(RampDirection::Up)
                .sample()
                .unwrap(),
            0.0
        );
        let sample = |seed, direction| {
            let mut rng = Awgn::new(0.2, seed).unwrap().generator(direction);
            (0..100).map(|_| rng.sample().unwrap()).collect::<Vec<_>>()
        };
        assert_eq!(sample(7, RampDirection::Up), sample(7, RampDirection::Up));
        assert_ne!(sample(7, RampDirection::Up), sample(8, RampDirection::Up));
        assert_ne!(sample(7, RampDirection::Up), sample(7, RampDirection::Down));
    }
}
