use crate::{ModelError, SPEED_OF_LIGHT_M_S};

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct WaveformConfig {
    /// Nominal sweep center, not a device calibration measurement.
    pub carrier_hz: f64,
    pub bandwidth_hz: f64,
    pub ramp_duration_s: f64,
    pub turnaround_s: f64,
    pub same_slope_pri_s: f64,
    pub same_slope_chirps: usize,
    pub frame_rate_hz: f64,
}

/// Exactly one real differential channel (the two pins are not complex I/Q).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct AcquisitionConfig {
    pub sample_rate_hz: f64,
    /// RAW count, including discarded boundary samples.
    pub samples_per_ramp: usize,
    /// None is the historical full-ramp fixture; Some is [start,end).
    pub valid_range: Option<[usize; 2]>,
}

/// System requirements, distinct from measured performance or window resolution.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct RadarRequirements {
    pub min_range_m: f64,
    pub max_range_m: f64,
    pub max_abs_velocity_m_s: f64,
    pub nominal_range_resolution_m: f64,
    pub nominal_velocity_resolution_m_s: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct RadarConfig {
    pub waveform: WaveformConfig,
    pub acquisition: AcquisitionConfig,
    pub requirements: RadarRequirements,
    pub finite_triangular: bool,
}

impl RadarConfig {
    /// DD-006/DD-007 contract plus the nominal S2 center carrier (DD-010).
    /// Not a claim of hardware feasibility or calibrated carrier frequency.
    pub fn frozen_mvp() -> Self {
        Self {
            waveform: WaveformConfig {
                carrier_hz: 24.125e9,
                bandwidth_hz: 150e6,
                ramp_duration_s: 50e-6,
                turnaround_s: 5e-6,
                same_slope_pri_s: 110e-6,
                same_slope_chirps: 64,
                frame_rate_hz: 10.0,
            },
            acquisition: AcquisitionConfig {
                sample_rate_hz: 50e6,
                samples_per_ramp: 2500,
                valid_range: None,
            },
            finite_triangular: false,
            requirements: RadarRequirements {
                min_range_m: 10.0,
                max_range_m: 1000.0,
                max_abs_velocity_m_s: 25.0,
                nominal_range_resolution_m: 1.0,
                nominal_velocity_resolution_m_s: 1.0,
            },
        }
    }

    /// DD-019. Reversal is an explicitly idealized endpoint-frequency hold.
    /// The oscillator is phase-continuous and periodic before the capture epoch.
    pub fn approved_s7() -> Self {
        let mut c = Self::frozen_mvp();
        c.waveform.bandwidth_hz = 175e6;
        c.acquisition.valid_range = Some([340, 2490]);
        c.finite_triangular = true;
        c
    }

    pub fn valid_indices(&self) -> std::ops::Range<usize> {
        let [start, end] = self
            .acquisition
            .valid_range
            .unwrap_or([0, self.acquisition.samples_per_ramp]);
        start..end
    }

    pub fn valid_samples(&self) -> usize {
        self.valid_indices().len()
    }

    pub fn slope_hz_per_s(&self) -> f64 {
        self.waveform.bandwidth_hz / self.waveform.ramp_duration_s
    }

    pub fn wavelength_m(&self) -> f64 {
        SPEED_OF_LIGHT_M_S / self.waveform.carrier_hz
    }

    pub fn velocity_bin_spacing_m_s(&self) -> f64 {
        self.wavelength_m()
            / (2.0 * self.waveform.same_slope_chirps as f64 * self.waveform.same_slope_pri_s)
    }

    pub fn unambiguous_velocity_m_s(&self) -> f64 {
        self.wavelength_m() / (4.0 * self.waveform.same_slope_pri_s)
    }

    pub fn range_bin_spacing_m(&self) -> f64 {
        SPEED_OF_LIGHT_M_S * self.acquisition.sample_rate_hz
            / (2.0 * self.slope_hz_per_s() * self.valid_samples() as f64)
    }

    pub fn validate(&self) -> Result<(), ModelError> {
        let w = self.waveform;
        let a = self.acquisition;
        let r = self.requirements;
        let valid = self.valid_indices();
        if valid.start >= valid.end || valid.end > a.samples_per_ramp || valid.len() < 2 {
            return Err(ModelError("invalid RAW/VALID sample interval"));
        }
        for value in [
            w.carrier_hz,
            w.bandwidth_hz,
            w.ramp_duration_s,
            w.same_slope_pri_s,
            w.frame_rate_hz,
            a.sample_rate_hz,
            r.min_range_m,
            r.max_range_m,
            r.max_abs_velocity_m_s,
            r.nominal_range_resolution_m,
            r.nominal_velocity_resolution_m_s,
        ] {
            if !value.is_finite() || value <= 0.0 {
                return Err(ModelError(
                    "configuration values must be finite and positive",
                ));
            }
        }
        if w.carrier_hz <= w.bandwidth_hz / 2.0 {
            return Err(ModelError("sweep start frequency must be positive"));
        }
        if !w.turnaround_s.is_finite() || w.turnaround_s < 0.0 {
            return Err(ModelError("turnaround must be finite and nonnegative"));
        }
        if a.samples_per_ramp < 2 || w.same_slope_chirps == 0 {
            return Err(ModelError("need at least two samples and one chirp"));
        }
        let samples = a.sample_rate_hz * w.ramp_duration_s;
        if !samples.is_finite() || (samples - a.samples_per_ramp as f64).abs() > 1e-6 {
            return Err(ModelError("sample count must equal Fs * Tr"));
        }
        let pri = 2.0 * (w.ramp_duration_s + w.turnaround_s);
        if !pri.is_finite() || (pri - w.same_slope_pri_s).abs() > w.same_slope_pri_s * 1e-12 {
            return Err(ModelError(
                "triangular same-slope PRI must equal 2 * (Tr + turnaround)",
            ));
        }
        if w.same_slope_chirps as f64 * w.same_slope_pri_s > 1.0 / w.frame_rate_hz {
            return Err(ModelError("CPI does not fit within frame period"));
        }
        if r.min_range_m > r.max_range_m {
            return Err(ModelError("minimum range exceeds maximum range"));
        }
        if self.finite_triangular {
            let max_delay = 2.0 * r.max_range_m / (SPEED_OF_LIGHT_M_S - r.max_abs_velocity_m_s);
            if r.max_abs_velocity_m_s >= SPEED_OF_LIGHT_M_S
                || valid.start as f64 / a.sample_rate_hz < max_delay
            {
                return Err(ModelError(
                    "VALID window must start after worst-case same-ramp echo delay",
                ));
            }
        }
        let slope = self.slope_hz_per_s();
        let max_beat = 2.0 * slope * r.max_range_m / SPEED_OF_LIGHT_M_S;
        if !slope.is_finite()
            || slope <= 0.0
            || !max_beat.is_finite()
            || max_beat >= a.sample_rate_hz / 2.0
        {
            return Err(ModelError(
                "stationary maximum-range beat must be below real-ADC Nyquist",
            ));
        }
        if !self.range_bin_spacing_m().is_finite() || self.range_bin_spacing_m() <= 0.0 {
            return Err(ModelError("invalid derived range-bin spacing"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frozen_contract_arithmetic() {
        let c = RadarConfig::frozen_mvp();
        c.validate().unwrap();
        assert_eq!(c.acquisition.samples_per_ramp, 2500);
        assert_eq!(c.waveform.same_slope_chirps, 64);
        assert_eq!(
            c.acquisition.samples_per_ramp * c.waveform.same_slope_chirps * 2,
            320_000
        );
        assert!((c.slope_hz_per_s() - 3e12).abs() < 1.0);
        assert!((c.waveform.same_slope_pri_s * 64.0 - 0.00704).abs() < 1e-15);
        assert!((c.range_bin_spacing_m() - 0.9993081933333333).abs() < 1e-12);
        assert_eq!(c.requirements.max_abs_velocity_m_s, 25.0);
    }

    #[test]
    fn rejects_inconsistent_and_nonfinite_configuration() {
        let base = RadarConfig::frozen_mvp();
        let mut c = base;
        c.acquisition.samples_per_ramp = 2499;
        assert!(c.validate().is_err());
        c = base;
        c.waveform.same_slope_pri_s = 100e-6;
        assert!(c.validate().is_err());
        c = base;
        c.waveform.bandwidth_hz = f64::NAN;
        assert!(c.validate().is_err());
        c = base;
        c.requirements.max_range_m = 2000.0;
        assert!(c.validate().is_err());
        c = base;
        c.waveform.same_slope_chirps = 1000;
        assert!(c.validate().is_err());
    }
}
