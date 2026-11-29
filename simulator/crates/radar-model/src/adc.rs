use crate::{
    config::RadarConfig,
    target::StationaryTarget,
    waveform::{BeatSignal, RampDirection},
    ModelError,
};

/// Chirp-major real f64 samples in relative IF amplitude units. S1/S2 captures are
/// ideal; scene captures can contain noise and reconstructed quantized values.
#[derive(Debug, Clone, PartialEq)]
pub struct RealAdcCpi {
    pub chirps: Vec<Vec<f64>>,
    pub chirp_start_times_s: Vec<f64>,
    pub same_slope_pri_s: f64,
    pub sample_rate_hz: f64,
    pub direction: RampDirection,
}

pub fn capture_same_slope_cpi(
    config: &RadarConfig,
    target: StationaryTarget,
    direction: RampDirection,
) -> Result<RealAdcCpi, ModelError> {
    if config.finite_triangular {
        return capture_moving_cpi(
            config,
            crate::target::MovingTarget {
                range_m: target.range_m,
                radial_velocity_m_s: 0.0,
                amplitude: target.amplitude,
                reflection_phase_rad: target.phase_rad,
            },
            direction,
        );
    }
    let beat = BeatSignal::new(config, target, direction)?;
    let ramp: Vec<f64> = (0..config.acquisition.samples_per_ramp)
        .map(|n| beat.sample_at(n as f64 / config.acquisition.sample_rate_hz))
        .collect();
    // Identical fast-time records are intentional for this stationary ideal target.
    // Propagation-derived slow-time phase is provided by capture_moving_cpi.
    Ok(RealAdcCpi {
        chirps: vec![ramp; config.waveform.same_slope_chirps],
        chirp_start_times_s: (0..config.waveform.same_slope_chirps)
            .map(|m| direction.start_offset_s(config) + m as f64 * config.waveform.same_slope_pri_s)
            .collect(),
        same_slope_pri_s: config.waveform.same_slope_pri_s,
        sample_rate_hz: config.acquisition.sample_rate_hz,
        direction,
    })
}

impl RealAdcCpi {
    /// Require exactly one slope's uniformly spaced CPI, never a 55-us interleave.
    pub fn validate_layout(&self, config: &RadarConfig) -> Result<(), ModelError> {
        config.validate()?;
        let m = config.waveform.same_slope_chirps;
        if self.chirps.len() != m
            || self.chirp_start_times_s.len() != m
            || self.sample_rate_hz != config.acquisition.sample_rate_hz
            || self.same_slope_pri_s != config.waveform.same_slope_pri_s
        {
            return Err(ModelError("CPI dimensions or sample/PRI metadata mismatch"));
        }
        for (i, (&time, chirp)) in self
            .chirp_start_times_s
            .iter()
            .zip(&self.chirps)
            .enumerate()
        {
            let expected = self.direction.start_offset_s(config) + i as f64 * self.same_slope_pri_s;
            if !time.is_finite()
                || (time - expected).abs() > self.same_slope_pri_s * 1e-10
                || chirp.len() != config.acquisition.samples_per_ramp
            {
                return Err(ModelError(
                    "CPI must contain uniformly spaced same-slope ramps",
                ));
            }
        }
        Ok(())
    }
}

pub fn capture_moving_cpi(
    config: &RadarConfig,
    target: crate::target::MovingTarget,
    direction: RampDirection,
) -> Result<RealAdcCpi, ModelError> {
    let beat = crate::motion::MovingBeatSignal::new(config, target, direction)?;
    let chirps = (0..config.waveform.same_slope_chirps)
        .map(|m| {
            (0..config.acquisition.samples_per_ramp)
                .map(|n| beat.sample_at(m, n as f64 / config.acquisition.sample_rate_hz))
                .collect::<Result<Vec<_>, _>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(RealAdcCpi {
        chirps,
        chirp_start_times_s: (0..config.waveform.same_slope_chirps)
            .map(|m| beat.chirp_start_s(m))
            .collect(),
        same_slope_pri_s: config.waveform.same_slope_pri_s,
        sample_rate_hz: config.acquisition.sample_rate_hz,
        direction,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct SceneAcquisition {
    pub noise: Option<crate::noise::Awgn>,
    pub adc_mode: crate::quantization::AdcMode,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SceneCapture {
    pub adc: RealAdcCpi,
    /// Same chirp-major layout as adc; absent in ideal floating-point mode.
    pub codes: Option<Vec<Vec<i32>>>,
    pub clipped_samples: usize,
    pub peak_input_magnitude: f64,
    pub acquisition: SceneAcquisition,
}

/// Coherent sum -> independent sample-domain noise -> optional single quantizer.
/// Targets are never individually quantized or normalized before summation.
pub fn capture_scene_cpi(
    config: &RadarConfig,
    scene: &crate::scene::Scene,
    direction: RampDirection,
    acquisition: SceneAcquisition,
) -> Result<SceneCapture, ModelError> {
    use crate::{quantization::AdcMode, scene::SceneSignal};
    let signal = SceneSignal::new(config, scene, direction)?;
    let mut noise = acquisition.noise.map(|n| n.generator(direction));
    let mut chirps = Vec::with_capacity(config.waveform.same_slope_chirps);
    let mut codes = match acquisition.adc_mode {
        AdcMode::IdealFloat => None,
        AdcMode::Quantized(_) => Some(Vec::new()),
    };
    let mut clipped_samples = 0;
    let mut peak_input_magnitude: f64 = 0.0;
    for m in 0..config.waveform.same_slope_chirps {
        let mut samples = Vec::with_capacity(config.acquisition.samples_per_ramp);
        let mut code_row = Vec::new();
        for n in 0..config.acquisition.samples_per_ramp {
            let coherent = signal.sample_at(m, n as f64 / config.acquisition.sample_rate_hz)?;
            let input = coherent
                + match &mut noise {
                    Some(rng) => rng.sample()?,
                    None => 0.0,
                };
            if !input.is_finite() {
                return Err(ModelError("scene plus noise overflows ADC input"));
            }
            peak_input_magnitude = peak_input_magnitude.max(input.abs());
            match acquisition.adc_mode {
                AdcMode::IdealFloat => samples.push(input),
                AdcMode::Quantized(q) => {
                    let sample = q.quantize(input)?;
                    clipped_samples += usize::from(sample.clipped);
                    samples.push(sample.value);
                    code_row.push(sample.code);
                }
            }
        }
        chirps.push(samples);
        if let Some(rows) = &mut codes {
            rows.push(code_row);
        }
    }
    Ok(SceneCapture {
        adc: RealAdcCpi {
            chirps,
            chirp_start_times_s: (0..config.waveform.same_slope_chirps)
                .map(|m| {
                    direction.start_offset_s(config) + m as f64 * config.waveform.same_slope_pri_s
                })
                .collect(),
            same_slope_pri_s: config.waveform.same_slope_pri_s,
            sample_rate_hz: config.acquisition.sample_rate_hz,
            direction,
        },
        codes,
        clipped_samples,
        peak_input_magnitude,
        acquisition,
    })
}
