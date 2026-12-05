//! Doppler FFT of complex positive-range coefficients from exactly one slope.
use crate::{
    range::{range_fft_with_window, RangeSpectrum},
    window::Window,
};
use radar_model::{adc::RealAdcCpi, config::RadarConfig, waveform::RampDirection, ModelError};
use rustfft::{num_complex::Complex, FftPlanner};

/// Constructed only from a validated same-slope ADC CPI; preserves timing/config.
#[derive(Debug, Clone, PartialEq)]
pub struct RangeFftCpi {
    spectra: Vec<RangeSpectrum>,
    config: RadarConfig,
    direction: RampDirection,
}

impl RangeFftCpi {
    pub fn spectra(&self) -> &[RangeSpectrum] {
        &self.spectra
    }
    pub fn direction(&self) -> RampDirection {
        self.direction
    }
}

pub fn range_fft_cpi(
    adc: &RealAdcCpi,
    config: &RadarConfig,
    window: Window,
) -> Result<RangeFftCpi, ModelError> {
    adc.validate_layout(config)?;
    let spectra = adc
        .chirps
        .iter()
        .map(|samples| range_fft_with_window(&samples[config.valid_indices()], config, window))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(RangeFftCpi {
        spectra,
        config: *config,
        direction: adc.direction,
    })
}

/// Unpadded matrix indexed [shifted Doppler row][positive range bin].
/// Doppler sign is normalized for ramp direction; +velocity means receding.
#[derive(Debug, Clone, PartialEq)]
pub struct RangeDopplerMap {
    /// Actual VALID FFT length; positive-bin count alone cannot distinguish odd N.
    pub range_fft_len: usize,
    pub coefficients: Vec<Vec<Complex<f64>>>,
    pub range_axis_m: Vec<f64>,
    pub doppler_axis_hz: Vec<f64>,
    pub velocity_axis_m_s: Vec<f64>,
    pub signed_doppler_bins: Vec<isize>,
    pub range_window: Window,
    pub doppler_window: Window,
    pub direction: RampDirection,
}

impl RangeDopplerMap {
    pub fn dimensions(&self) -> (usize, usize) {
        (self.coefficients.len(), self.range_axis_m.len())
    }

    /// Global maximum for single-target validation; no detection threshold/CFAR.
    /// Returns (Doppler row, range bin). All-zero maps return None.
    pub fn peak_cell(&self) -> Option<(usize, usize)> {
        let mut best = None;
        let mut maximum = 0.0;
        for (d, row) in self.coefficients.iter().enumerate() {
            for (r, coefficient) in row.iter().enumerate() {
                let amplitude = coefficient.norm();
                if amplitude > maximum {
                    maximum = amplitude;
                    best = Some((d, r));
                }
            }
        }
        best
    }
}

/// Forward slow-time FFT, normalized by sum(window), then fftshift.
/// Down-ramp positive-range coefficients are conjugated before this transform:
/// a real negative-frequency beat otherwise reverses the slow-time phase sign.
pub fn doppler_fft(cpi: &RangeFftCpi, window: Window) -> Result<RangeDopplerMap, ModelError> {
    let m = cpi.spectra.len();
    let weights = window.weights(m)?;
    let coherent_sum: f64 = weights.iter().sum();
    let n_range = cpi.spectra[0].coefficients.len();
    let fft = FftPlanner::<f64>::new().plan_fft_forward(m);
    let signed_doppler_bins: Vec<_> = (0..m).map(|row| row as isize - (m / 2) as isize).collect();
    let mut coefficients = vec![vec![Complex::new(0.0, 0.0); n_range]; m];
    let mut column = vec![Complex::new(0.0, 0.0); m];
    for r in 0..n_range {
        for (chirp, x) in column.iter_mut().enumerate() {
            let raw = cpi.spectra[chirp].coefficients[r];
            *x = (if cpi.direction == RampDirection::Down {
                raw.conj()
            } else {
                raw
            }) * weights[chirp];
        }
        fft.process(&mut column);
        for (row, &q) in signed_doppler_bins.iter().enumerate() {
            coefficients[row][r] = column[q.rem_euclid(m as isize) as usize] / coherent_sum;
            if !coefficients[row][r].norm().is_finite() {
                return Err(ModelError("Doppler FFT amplitude overflow"));
            }
        }
    }
    let delta_f = 1.0 / (m as f64 * cpi.config.waveform.same_slope_pri_s);
    let doppler_axis_hz: Vec<_> = signed_doppler_bins
        .iter()
        .map(|&q| q as f64 * delta_f)
        .collect();
    let velocity_axis_m_s = doppler_axis_hz
        .iter()
        .map(|f| f * cpi.config.wavelength_m() / 2.0)
        .collect();
    Ok(RangeDopplerMap {
        range_fft_len: cpi.config.valid_samples(),
        coefficients,
        range_axis_m: (0..n_range)
            .map(|r| r as f64 * cpi.config.range_bin_spacing_m())
            .collect(),
        doppler_axis_hz,
        velocity_axis_m_s,
        signed_doppler_bins,
        range_window: cpi.spectra[0].window,
        doppler_window: window,
        direction: cpi.direction,
    })
}

/// Optional first-order correction only: R_corrected = R_apparent - sign(slope) fc v/S.
/// Does not correct range migration, finite-delay terms, or choose a reference epoch.
pub fn compensate_range_coupling(
    apparent_range_m: f64,
    velocity_m_s: f64,
    config: &RadarConfig,
    direction: RampDirection,
) -> Result<f64, ModelError> {
    config.validate()?;
    if !apparent_range_m.is_finite() || !velocity_m_s.is_finite() {
        return Err(ModelError("range compensation inputs must be finite"));
    }
    Ok(apparent_range_m
        - direction.sign() * config.waveform.carrier_hz * velocity_m_s / config.slope_hz_per_s())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    #[test]
    fn synthetic_complex_slow_time_matches_direct_dft_and_signed_axes() {
        // Small DSP-only fixture tests odd/even fftshift, independent of the model.
        for m in [7, 8] {
            for q in [-3, 0, 2] {
                let mut config = RadarConfig::frozen_mvp();
                config.waveform.same_slope_chirps = m;
                let samples: Vec<_> = (0..m)
                    .map(|i| Complex::from_polar(0.7, TAU * q as f64 * i as f64 / m as f64 + 0.2))
                    .collect();
                for direction in [RampDirection::Up, RampDirection::Down] {
                    let spectra = samples
                        .iter()
                        .map(|x| RangeSpectrum {
                            coefficients: vec![if direction == RampDirection::Down {
                                x.conj()
                            } else {
                                *x
                            }],
                            amplitudes: vec![x.norm()],
                            frequency_bin_hz: 20_000.0,
                            range_bin_m: config.range_bin_spacing_m(),
                            window: Window::Rectangular,
                        })
                        .collect();
                    let cpi = RangeFftCpi {
                        spectra,
                        config,
                        direction,
                    };
                    for window in [Window::Rectangular, Window::PeriodicHann] {
                        let map = doppler_fft(&cpi, window).unwrap();
                        let weights = window.weights(m).unwrap();
                        let (peak, _) = map.peak_cell().unwrap();
                        assert_eq!(map.signed_doppler_bins[peak], q);
                        assert!((map.coefficients[peak][0].norm() - 0.7).abs() < 1e-12);
                        for (row, &k) in map.signed_doppler_bins.iter().enumerate() {
                            let direct: Complex<f64> = samples
                                .iter()
                                .enumerate()
                                .map(|(i, x)| {
                                    x * weights[i]
                                        * Complex::from_polar(
                                            1.0,
                                            -TAU * k as f64 * i as f64 / m as f64,
                                        )
                                })
                                .sum();
                            assert!(
                                (map.coefficients[row][0] - direct / weights.iter().sum::<f64>())
                                    .norm()
                                    < 1e-12
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn compensation_is_explicit_and_slope_signed() {
        let c = RadarConfig::frozen_mvp();
        for direction in [RampDirection::Up, RampDirection::Down] {
            let apparent = 100.0 + direction.sign() * 0.20104166666666667;
            assert!(
                (compensate_range_coupling(apparent, 25.0, &c, direction).unwrap() - 100.0).abs()
                    < 1e-12
            );
        }
        assert!(compensate_range_coupling(100.0, f64::NAN, &c, RampDirection::Up).is_err());
    }
}
