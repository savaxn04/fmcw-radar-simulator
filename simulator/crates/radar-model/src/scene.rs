//! Relative-amplitude coherent scenes; no RCS, path loss, or absolute power model.
use crate::{
    config::RadarConfig, motion::MovingBeatSignal, target::MovingTarget, waveform::RampDirection,
    ModelError,
};

/// Peak IF amplitude in arbitrary simulation units, independent of ADC full scale.
/// Zero mutes a contribution; values above one are allowed. No power conversion.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct RelativeAmplitude(f64);

impl RelativeAmplitude {
    pub fn new(value: f64) -> Result<Self, ModelError> {
        if !value.is_finite() || value < 0.0 {
            return Err(ModelError(
                "relative amplitude must be finite and nonnegative",
            ));
        }
        Ok(Self(value))
    }
    pub fn value(self) -> f64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct SceneTarget {
    pub range_m: f64,
    /// Positive means receding, preserving the S2 convention.
    pub radial_velocity_m_s: f64,
    pub amplitude: RelativeAmplitude,
    pub reflection_phase_rad: f64,
}

impl SceneTarget {
    pub fn new(range_m: f64, radial_velocity_m_s: f64, amplitude: RelativeAmplitude) -> Self {
        Self {
            range_m,
            radial_velocity_m_s,
            amplitude,
            reflection_phase_rad: 0.0,
        }
    }

    /// Adapter to S2 propagation geometry; scene amplitude is applied separately.
    pub fn unit_amplitude_target(self) -> MovingTarget {
        MovingTarget {
            range_m: self.range_m,
            radial_velocity_m_s: self.radial_velocity_m_s,
            amplitude: 1.0,
            reflection_phase_rad: self.reflection_phase_rad,
        }
    }
}

/// Target order defines floating-point summation order. Empty scenes are valid.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Scene {
    pub targets: Vec<SceneTarget>,
}

/// Validated continuous-time ideal beat contributions evaluated before digitization.
pub struct SceneSignal {
    config: RadarConfig,
    signals: Vec<(MovingBeatSignal, RelativeAmplitude)>,
}

impl SceneSignal {
    pub fn new(
        config: &RadarConfig,
        scene: &Scene,
        direction: RampDirection,
    ) -> Result<Self, ModelError> {
        config.validate()?;
        let signals = scene
            .targets
            .iter()
            .map(|target| {
                Ok((
                    MovingBeatSignal::new(config, target.unit_amplitude_target(), direction)?,
                    target.amplitude,
                ))
            })
            .collect::<Result<Vec<_>, ModelError>>()?;
        Ok(Self {
            config: *config,
            signals,
        })
    }

    pub fn sample_at(&self, chirp: usize, fast_time_s: f64) -> Result<f64, ModelError> {
        if chirp >= self.config.waveform.same_slope_chirps
            || !fast_time_s.is_finite()
            || fast_time_s < 0.0
            || fast_time_s >= self.config.waveform.ramp_duration_s
        {
            return Err(ModelError("scene sample time outside configured CPI/ramp"));
        }
        let mut sum = 0.0;
        for (signal, amplitude) in &self.signals {
            sum += amplitude.value() * signal.sample_at(chirp, fast_time_s)?;
            if !sum.is_finite() {
                return Err(ModelError("coherent scene sum overflow"));
            }
        }
        Ok(sum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn amplitude_is_relative_and_validated() {
        assert_eq!(RelativeAmplitude::new(0.0).unwrap().value(), 0.0);
        assert_eq!(RelativeAmplitude::new(3.0).unwrap().value(), 3.0);
        for value in [-1.0, f64::NAN, f64::INFINITY] {
            assert!(RelativeAmplitude::new(value).is_err());
        }
    }

    #[test]
    fn coherent_phase_cancellation_and_empty_scene() {
        let c = RadarConfig::frozen_mvp();
        let a = SceneTarget::new(100.0, 10.0, RelativeAmplitude::new(0.7).unwrap());
        let mut b = a;
        b.reflection_phase_rad = std::f64::consts::PI;
        let signal = SceneSignal::new(
            &c,
            &Scene {
                targets: vec![a, b],
            },
            RampDirection::Up,
        )
        .unwrap();
        for (m, u) in [(0, 0.0), (17, 21e-6), (63, 49e-6)] {
            assert!(signal.sample_at(m, u).unwrap().abs() < 1e-9);
        }
        let empty = SceneSignal::new(&c, &Scene::default(), RampDirection::Down).unwrap();
        assert_eq!(empty.sample_at(0, 0.0).unwrap(), 0.0);
        assert!(empty.sample_at(64, 0.0).is_err());
    }
}
