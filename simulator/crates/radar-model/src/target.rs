use crate::{config::RadarConfig, ModelError, SPEED_OF_LIGHT_M_S};

/// A stationary point target with user-selected normalized IF amplitude and phase.
/// No RCS, path loss, RF carrier, or moving-target behavior is inferred.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StationaryTarget {
    pub range_m: f64,
    pub amplitude: f64,
    pub phase_rad: f64,
}

impl StationaryTarget {
    pub fn round_trip_delay_s(&self) -> f64 {
        2.0 * self.range_m / SPEED_OF_LIGHT_M_S
    }

    pub fn validate(&self, config: &RadarConfig) -> Result<(), ModelError> {
        config.validate()?;
        if !self.range_m.is_finite()
            || self.range_m < config.requirements.min_range_m
            || self.range_m > config.requirements.max_range_m
        {
            return Err(ModelError("target range outside configured requirements"));
        }
        if !self.amplitude.is_finite() || self.amplitude <= 0.0 || self.amplitude > 1.0 {
            return Err(ModelError("normalized target amplitude must be in (0, 1]"));
        }
        if !self.phase_rad.is_finite() {
            return Err(ModelError("target phase must be finite"));
        }
        Ok(())
    }
}

/// Constant radial motion: positive velocity means increasing range (receding).
/// Range is at global receive time zero, the start of the first up-ramp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MovingTarget {
    pub range_m: f64,
    pub radial_velocity_m_s: f64,
    pub amplitude: f64,
    /// Constant reflection phase; propagation phase is computed separately.
    pub reflection_phase_rad: f64,
}

impl MovingTarget {
    pub fn range_at(&self, receive_time_s: f64) -> f64 {
        self.range_m + self.radial_velocity_m_s * receive_time_s
    }

    /// Classical monostatic retardation: t_reflect = t_receive - R(t_reflect)/c.
    pub fn round_trip_delay_at(&self, receive_time_s: f64) -> f64 {
        2.0 * self.range_at(receive_time_s) / (SPEED_OF_LIGHT_M_S + self.radial_velocity_m_s)
    }

    pub fn delay_rate(&self) -> f64 {
        2.0 * self.radial_velocity_m_s / (SPEED_OF_LIGHT_M_S + self.radial_velocity_m_s)
    }

    pub fn validate(&self, config: &RadarConfig) -> Result<(), ModelError> {
        StationaryTarget {
            range_m: self.range_m,
            amplitude: self.amplitude,
            phase_rad: self.reflection_phase_rad,
        }
        .validate(config)?;
        if !self.radial_velocity_m_s.is_finite()
            || self.radial_velocity_m_s.abs() > config.requirements.max_abs_velocity_m_s
            || self.radial_velocity_m_s.abs() >= SPEED_OF_LIGHT_M_S
        {
            return Err(ModelError("velocity outside configured physical envelope"));
        }
        // Check the complete pair of slope CPIs, including the last down-ramp.
        let end = (config.waveform.same_slope_chirps - 1) as f64 * config.waveform.same_slope_pri_s
            + config.waveform.ramp_duration_s
            + config.waveform.turnaround_s
            + (config.acquisition.samples_per_ramp - 1) as f64 / config.acquisition.sample_rate_hz;
        let range = self.range_at(end);
        if !range.is_finite()
            || range < config.requirements.min_range_m
            || range > config.requirements.max_range_m
        {
            return Err(ModelError(
                "target leaves configured range envelope during frame",
            ));
        }
        Ok(())
    }
}
