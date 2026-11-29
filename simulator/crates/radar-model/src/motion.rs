//! Coherent ideal dechirping of a delayed, locally linear FMCW ramp.
//! See simulator/S2-model.md for derivation and the retained finite-ramp limitation.
use crate::{config::RadarConfig, target::MovingTarget, waveform::RampDirection, ModelError};
use std::f64::consts::TAU;

#[derive(Debug, Clone, Copy)]
pub struct MovingBeatSignal {
    config: RadarConfig,
    target: MovingTarget,
    direction: RampDirection,
}

impl MovingBeatSignal {
    pub fn new(
        config: &RadarConfig,
        target: MovingTarget,
        direction: RampDirection,
    ) -> Result<Self, ModelError> {
        target.validate(config)?;
        let signal = Self {
            config: *config,
            target,
            direction,
        };
        let last_time =
            (config.acquisition.samples_per_ramp - 1) as f64 / config.acquisition.sample_rate_hz;
        // Frequencies are affine in chirp start / fast time, so corners bound them.
        for chirp in [0, config.waveform.same_slope_chirps - 1] {
            for fast_time in [
                config.valid_indices().start as f64 / config.acquisition.sample_rate_hz,
                last_time,
            ] {
                let beat = signal.beat_frequency_hz_at(chirp, fast_time)?;
                if !beat.is_finite()
                    || beat * direction.sign() <= 0.0
                    || beat.abs() >= config.acquisition.sample_rate_hz / 2.0
                {
                    return Err(ModelError("moving beat crosses DC or real-ADC Nyquist"));
                }
                let doppler = signal.slow_time_frequency_hz_at(chirp, fast_time)?;
                if !doppler.is_finite() || doppler.abs() >= 0.5 / config.waveform.same_slope_pri_s {
                    return Err(ModelError("moving beat exceeds same-slope Doppler Nyquist"));
                }
            }
        }
        Ok(signal)
    }

    pub fn chirp_start_s(&self, chirp: usize) -> f64 {
        self.direction.start_offset_s(&self.config)
            + chirp as f64 * self.config.waveform.same_slope_pri_s
    }

    fn terms(&self, chirp: usize, fast_time_s: f64) -> Result<(f64, f64, f64), ModelError> {
        if chirp >= self.config.waveform.same_slope_chirps
            || !fast_time_s.is_finite()
            || fast_time_s < 0.0
            || fast_time_s >= self.config.waveform.ramp_duration_s
        {
            return Err(ModelError("sample time outside configured CPI/ramp"));
        }
        let slope = self.direction.sign() * self.config.slope_hz_per_s();
        let start_hz = self.config.waveform.carrier_hz
            - self.direction.sign() * self.config.waveform.bandwidth_hz / 2.0;
        let delay = self
            .target
            .round_trip_delay_at(self.chirp_start_s(chirp) + fast_time_s);
        Ok((slope, start_hz, delay))
    }

    /// Unwrapped phase in cycles from TX(t) - TX(t - tau), plus reflection phase.
    /// Same-ramp polynomial continuation is assumed even when fast_time < tau.
    pub fn phase_cycles_at(&self, chirp: usize, fast_time_s: f64) -> Result<f64, ModelError> {
        let (slope, start_hz, delay) = self.terms(chirp, fast_time_s)?;
        if self.config.finite_triangular {
            return Ok(crate::finite::phase_difference_cycles(
                &self.config,
                self.chirp_start_s(chirp) + fast_time_s,
                delay,
            ) + self.target.reflection_phase_rad.rem_euclid(TAU) / TAU);
        }
        Ok(
            (start_hz + slope * fast_time_s) * delay - 0.5 * slope * delay * delay
                + self.target.reflection_phase_rad.rem_euclid(TAU) / TAU,
        )
    }

    pub fn sample_at(&self, chirp: usize, fast_time_s: f64) -> Result<f64, ModelError> {
        Ok(self.target.amplitude
            * (TAU * self.phase_cycles_at(chirp, fast_time_s)?.rem_euclid(1.0)).cos())
    }

    /// Exact fast-time derivative of the implemented phase, in Hz.
    pub fn beat_frequency_hz_at(&self, chirp: usize, fast_time_s: f64) -> Result<f64, ModelError> {
        let (slope, start_hz, delay) = self.terms(chirp, fast_time_s)?;
        if self.config.finite_triangular {
            let t = self.chirp_start_s(chirp) + fast_time_s;
            return Ok(crate::finite::frequency_hz(&self.config, t)
                - crate::finite::frequency_hz(&self.config, t - delay)
                    * (1.0 - self.target.delay_rate()));
        }
        Ok(slope * delay + (start_hz + slope * (fast_time_s - delay)) * self.target.delay_rate())
    }

    /// Derivative with respect to chirp start time at fixed fast time, before
    /// real-positive-frequency conjugation on down-ramps.
    pub fn slow_time_frequency_hz_at(
        &self,
        chirp: usize,
        fast_time_s: f64,
    ) -> Result<f64, ModelError> {
        let (slope, start_hz, delay) = self.terms(chirp, fast_time_s)?;
        if self.config.finite_triangular {
            let t = self.chirp_start_s(chirp) + fast_time_s;
            return Ok(
                crate::finite::frequency_hz(&self.config, t - delay) * self.target.delay_rate()
            );
        }
        Ok((start_hz + slope * (fast_time_s - delay)) * self.target.delay_rate())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SPEED_OF_LIGHT_M_S;

    fn target(v: f64) -> MovingTarget {
        MovingTarget {
            range_m: 347.2,
            radial_velocity_m_s: v,
            amplitude: 0.8,
            reflection_phase_rad: 0.3,
        }
    }

    #[test]
    fn phase_matches_independent_delayed_chirp_and_propagation_geometry() {
        let c = RadarConfig::frozen_mvp();
        for direction in [RampDirection::Up, RampDirection::Down] {
            for v in [-25.0, 0.0, 25.0] {
                let t = target(v);
                let signal = MovingBeatSignal::new(&c, t, direction).unwrap();
                let u = 21e-6;
                let receive = signal.chirp_start_s(17) + u;
                let delay = t.round_trip_delay_at(receive);
                let reflection_range = t.range_at(receive - delay / 2.0);
                assert!((delay * SPEED_OF_LIGHT_M_S / 2.0 - reflection_range).abs() < 1e-10);
                let s = direction.sign() * c.slope_hz_per_s();
                let f0 = c.waveform.carrier_hz - direction.sign() * c.waveform.bandwidth_hz / 2.0;
                let tx = |time: f64| f0 * time + 0.5 * s * time * time;
                let expected = tx(u) - tx(u - delay) + 0.3 / TAU;
                assert!((signal.phase_cycles_at(17, u).unwrap() - expected).abs() < 2e-10);
            }
        }
    }

    #[test]
    fn coherent_slow_time_phase_and_fast_time_derivative() {
        let c = RadarConfig::frozen_mvp();
        let signal = MovingBeatSignal::new(&c, target(13.4), RampDirection::Up).unwrap();
        let u = 25e-6;
        let h = 1e-8;
        let derivative = (signal.phase_cycles_at(12, u + h).unwrap()
            - signal.phase_cycles_at(12, u - h).unwrap())
            / (2.0 * h);
        assert!((derivative - signal.beat_frequency_hz_at(12, u).unwrap()).abs() < 0.01);
        let phase_step =
            signal.phase_cycles_at(13, u).unwrap() - signal.phase_cycles_at(12, u).unwrap();
        let mean_frequency = (signal.slow_time_frequency_hz_at(12, u).unwrap()
            + signal.slow_time_frequency_hz_at(13, u).unwrap())
            / 2.0;
        assert!((phase_step - mean_frequency * c.waveform.same_slope_pri_s).abs() < 1e-9);
        assert!(phase_step > 0.0);
    }

    #[test]
    fn rejects_invalid_motion_and_aliasing() {
        let c = RadarConfig::frozen_mvp();
        for v in [25.01, -25.01, f64::NAN] {
            assert!(MovingBeatSignal::new(&c, target(v), RampDirection::Up).is_err());
        }
        let mut t = target(25.0);
        t.range_m = 1000.0;
        assert!(MovingBeatSignal::new(&c, t, RampDirection::Up).is_err());
        t = target(-25.0);
        t.range_m = 10.0;
        assert!(MovingBeatSignal::new(&c, t, RampDirection::Up).is_err());
        let mut slow = c;
        slow.waveform.turnaround_s = 100e-6;
        slow.waveform.same_slope_pri_s = 300e-6;
        assert!(MovingBeatSignal::new(&slow, target(25.0), RampDirection::Up).is_err());
        let signal = MovingBeatSignal::new(&c, target(0.0), RampDirection::Up).unwrap();
        assert!(signal.sample_at(64, 0.0).is_err());
        assert!(signal.sample_at(0, f64::NAN).is_err());
    }
}
