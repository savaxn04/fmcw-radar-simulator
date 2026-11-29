use crate::window::Window;
use radar_model::{config::RadarConfig, ModelError};
use rustfft::{num_complex::Complex, FftPlanner};

#[derive(Debug, Clone, PartialEq)]
pub struct RangeSpectrum {
    /// Complex positive-frequency coefficients, coherent-gain normalized and
    /// one-sided scaled exactly like amplitudes. Phase is retained for Doppler.
    pub coefficients: Vec<Complex<f64>>,
    /// Positive-frequency bins including DC and (for even N) Nyquist.
    /// Forward FFT / sum(window); interior bins doubled for one-sided amplitude.
    pub amplitudes: Vec<f64>,
    pub frequency_bin_hz: f64,
    pub range_bin_m: f64,
    pub window: Window,
}

impl RangeSpectrum {
    /// Largest positive-frequency amplitude, including DC; ties choose lower bin.
    /// A validation utility, not a thresholded target detector.
    pub fn peak_bin(&self) -> Option<usize> {
        let mut peak = None;
        for (bin, &amplitude) in self.amplitudes.iter().enumerate() {
            if amplitude > 0.0 && peak.is_none_or(|p| amplitude > self.amplitudes[p]) {
                peak = Some(bin);
            }
        }
        peak
    }
}

/// N-point FFT with a rectangular window and no zero padding or peak interpolation.
/// The input is real; sign of beat frequency cannot be recovered from this spectrum.
pub fn range_fft(samples: &[f64], config: &RadarConfig) -> Result<RangeSpectrum, ModelError> {
    range_fft_with_window(samples, config, Window::Rectangular)
}

pub fn range_fft_with_window(
    samples: &[f64],
    config: &RadarConfig,
    window: Window,
) -> Result<RangeSpectrum, ModelError> {
    config.validate()?;
    let n = config.valid_samples();
    if samples.len() != n {
        return Err(ModelError(
            "FFT input length must match VALID samples, never RAW",
        ));
    }
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err(ModelError("FFT samples must be finite"));
    }
    let weights = window.weights(n)?;
    let coherent_sum: f64 = weights.iter().sum();
    let mut buffer: Vec<_> = samples
        .iter()
        .zip(&weights)
        .map(|(&x, &w)| Complex::new(x * w, 0.0))
        .collect();
    FftPlanner::<f64>::new()
        .plan_fft_forward(n)
        .process(&mut buffer);
    let coefficients: Vec<_> = buffer[..=n / 2]
        .iter()
        .enumerate()
        .map(|(k, x)| {
            let scale = if k == 0 || (n % 2 == 0 && k == n / 2) {
                1.0
            } else {
                2.0
            };
            x * (scale / coherent_sum)
        })
        .collect();
    let amplitudes: Vec<_> = coefficients.iter().map(|x| x.norm()).collect();
    if amplitudes.iter().any(|x| !x.is_finite()) {
        return Err(ModelError("FFT amplitude overflow"));
    }
    Ok(RangeSpectrum {
        coefficients,
        amplitudes,
        frequency_bin_hz: config.acquisition.sample_rate_hz / n as f64,
        range_bin_m: config.range_bin_spacing_m(),
        window,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    #[test]
    fn retained_complex_phase_and_hann_gain() {
        let c = RadarConfig::frozen_mvp();
        let n = c.acquisition.samples_per_ramp;
        let phase = 0.7;
        let samples: Vec<_> = (0..n)
            .map(|i| 0.8 * (TAU * 123.0 * i as f64 / n as f64 + phase).cos())
            .collect();
        for window in [Window::Rectangular, Window::PeriodicHann] {
            let spectrum = range_fft_with_window(&samples, &c, window).unwrap();
            assert!((spectrum.coefficients[123].arg() - phase).abs() < 1e-12);
            assert!((spectrum.amplitudes[123] - 0.8).abs() < 1e-12);
        }
    }

    #[test]
    fn bin_centered_tone_has_correct_bin_and_amplitude() {
        let c = RadarConfig::frozen_mvp();
        let n = c.acquisition.samples_per_ramp;
        let samples: Vec<_> = (0..n)
            .map(|i| 0.6 * (TAU * 123.0 * i as f64 / n as f64).cos())
            .collect();
        let spectrum = range_fft(&samples, &c).unwrap();
        assert_eq!(spectrum.peak_bin(), Some(123));
        assert_eq!(spectrum.amplitudes.len(), 1251);
        assert!((spectrum.amplitudes[123] - 0.6).abs() < 1e-12);
        assert_eq!(spectrum.frequency_bin_hz, 20_000.0);
    }

    #[test]
    fn dc_nyquist_and_zero_scaling() {
        let c = RadarConfig::frozen_mvp();
        let n = c.acquisition.samples_per_ramp;
        let dc = range_fft(&vec![0.3; n], &c).unwrap();
        assert_eq!(dc.peak_bin(), Some(0));
        assert!((dc.amplitudes[0] - 0.3).abs() < 1e-12);
        let samples: Vec<_> = (0..n)
            .map(|i| if i % 2 == 0 { 0.4 } else { -0.4 })
            .collect();
        let nyquist = range_fft(&samples, &c).unwrap();
        assert_eq!(nyquist.peak_bin(), Some(n / 2));
        assert!((nyquist.amplitudes[n / 2] - 0.4).abs() < 1e-12);
        assert_eq!(range_fft(&vec![0.0; n], &c).unwrap().peak_bin(), None);
    }

    #[test]
    fn rejects_wrong_length_and_nonfinite_samples() {
        let c = RadarConfig::frozen_mvp();
        assert!(range_fft(&[], &c).is_err());
        assert!(range_fft(&vec![f64::NAN; 2500], &c).is_err());
    }

    #[test]
    fn fft_matches_independent_direct_dft_for_odd_and_even_lengths() {
        for n in [15, 16] {
            let mut c = RadarConfig::frozen_mvp();
            c.acquisition.samples_per_ramp = n;
            c.waveform.ramp_duration_s = n as f64 / c.acquisition.sample_rate_hz;
            c.waveform.bandwidth_hz = 3e12 * c.waveform.ramp_duration_s;
            c.waveform.same_slope_pri_s =
                2.0 * (c.waveform.ramp_duration_s + c.waveform.turnaround_s);
            let samples: Vec<_> = (0..n).map(|i| (i as f64 * 0.73).sin()).collect();
            let spectrum = range_fft(&samples, &c).unwrap();
            for k in 0..=n / 2 {
                let (mut re, mut im) = (0.0, 0.0);
                for (i, &x) in samples.iter().enumerate() {
                    let angle = -TAU * k as f64 * i as f64 / n as f64;
                    re += x * angle.cos();
                    im += x * angle.sin();
                }
                let scale = if k == 0 || (n % 2 == 0 && k == n / 2) {
                    1.0
                } else {
                    2.0
                };
                assert!((spectrum.amplitudes[k] - re.hypot(im) * scale / n as f64).abs() < 1e-12);
            }
        }
    }
}
