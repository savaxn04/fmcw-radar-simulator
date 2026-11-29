use radar_model::ModelError;
use std::f64::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Window {
    Rectangular,
    /// Periodic Hann: 0.5 - 0.5 cos(2 pi n/N), appropriate for spectral analysis.
    PeriodicHann,
}

impl Window {
    pub fn weights(self, length: usize) -> Result<Vec<f64>, ModelError> {
        if length < 2 {
            return Err(ModelError("window requires at least two samples"));
        }
        Ok((0..length)
            .map(|n| match self {
                Self::Rectangular => 1.0,
                Self::PeriodicHann => 0.5 - 0.5 * (TAU * n as f64 / length as f64).cos(),
            })
            .collect())
    }

    /// Ideal window main-lobe center-to-first-null width, in unpadded FFT bins.
    /// This describes a spectral window, not demonstrated two-target resolution.
    pub fn first_null_half_width_bins(self) -> f64 {
        match self {
            Self::Rectangular => 1.0,
            Self::PeriodicHann => 2.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn periodic_hann_weights_and_coherent_gain() {
        let w = Window::PeriodicHann.weights(64).unwrap();
        assert_eq!(w[0], 0.0);
        assert!((w[32] - 1.0).abs() < 1e-15);
        assert!((w.iter().sum::<f64>() - 32.0).abs() < 1e-12);
        assert_eq!(Window::Rectangular.weights(64).unwrap(), vec![1.0; 64]);
        assert!(Window::PeriodicHann.weights(1).is_err());
    }
}
