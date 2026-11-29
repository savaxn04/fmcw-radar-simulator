use crate::{config::RadarConfig, target::StationaryTarget, ModelError};
use std::f64::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum RampDirection {
    Up,
    Down,
}

impl RampDirection {
    pub fn sign(self) -> f64 {
        match self {
            Self::Up => 1.0,
            Self::Down => -1.0,
        }
    }

    /// Down-chirps start one ramp plus turnaround after each up-chirp.
    pub fn start_offset_s(self, config: &RadarConfig) -> f64 {
        match self {
            Self::Up => 0.0,
            Self::Down => config.waveform.ramp_duration_s + config.waveform.turnaround_s,
        }
    }
}

/// Analytically dechirped ideal IF: A cos(2 pi S tau t + phase).
/// The linear ramp is extended across the observation window; no reversal transient
/// or finite TX/RX overlap is modeled. Phase is an explicit synthetic input.
#[derive(Debug, Clone, Copy)]
pub struct BeatSignal {
    frequency_hz: f64,
    amplitude: f64,
    phase_rad: f64,
}

impl BeatSignal {
    pub fn new(
        config: &RadarConfig,
        target: StationaryTarget,
        direction: RampDirection,
    ) -> Result<Self, ModelError> {
        target.validate(config)?;
        if config.finite_triangular {
            return Err(ModelError("BeatSignal is a legacy infinite-ramp fixture; use MovingBeatSignal for finite triangular TX"));
        }
        let sign = match direction {
            RampDirection::Up => 1.0,
            RampDirection::Down => -1.0,
        };
        Ok(Self {
            frequency_hz: sign * config.slope_hz_per_s() * target.round_trip_delay_s(),
            amplitude: target.amplitude,
            phase_rad: target.phase_rad.rem_euclid(TAU),
        })
    }

    pub fn frequency_hz(&self) -> f64 {
        self.frequency_hz
    }

    /// Fast time relative to ramp start, in seconds.
    pub fn sample_at(&self, time_s: f64) -> f64 {
        self.amplitude * (TAU * self.frequency_hz * time_s + self.phase_rad).cos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expected_frequency_and_sample_phase() {
        let c = RadarConfig::frozen_mvp();
        let target = StationaryTarget {
            range_m: 1000.0,
            amplitude: 0.75,
            phase_rad: 0.0,
        };
        let up = BeatSignal::new(&c, target, RampDirection::Up).unwrap();
        let down = BeatSignal::new(&c, target, RampDirection::Down).unwrap();
        assert!((up.frequency_hz() - 20_013_845.71188912).abs() < 1e-7);
        assert_eq!(down.frequency_hz(), -up.frequency_hz());
        assert_eq!(up.sample_at(0.0), 0.75);
        assert!(up.sample_at(0.25 / up.frequency_hz()).abs() < 1e-14);
        assert!((up.sample_at(0.5 / up.frequency_hz()) + 0.75).abs() < 1e-14);
    }

    #[test]
    fn rejects_invalid_targets() {
        let c = RadarConfig::frozen_mvp();
        for target in [
            StationaryTarget {
                range_m: 9.0,
                amplitude: 1.0,
                phase_rad: 0.0,
            },
            StationaryTarget {
                range_m: 1001.0,
                amplitude: 1.0,
                phase_rad: 0.0,
            },
            StationaryTarget {
                range_m: 100.0,
                amplitude: 1.1,
                phase_rad: 0.0,
            },
            StationaryTarget {
                range_m: 100.0,
                amplitude: 1.0,
                phase_rad: f64::NAN,
            },
        ] {
            assert!(BeatSignal::new(&c, target, RampDirection::Up).is_err());
        }
    }
}
