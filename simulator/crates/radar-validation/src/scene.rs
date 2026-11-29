//! Truth-conditioned scene checks, not a detector. No full-map peak search/CFAR.
use crate::moving::{centroid, expected_frequencies, validate_velocity_contract};
use radar_dsp::{
    doppler::{doppler_fft, range_fft_cpi, RangeDopplerMap, RangeFftCpi},
    window::Window,
};
use radar_model::{
    adc::{capture_scene_cpi, SceneAcquisition, SceneCapture},
    config::RadarConfig,
    noise::Awgn,
    quantization::{AdcMode, IdealQuantizer},
    scene::{RelativeAmplitude, Scene, SceneTarget},
    waveform::RampDirection,
    ModelError, SPEED_OF_LIGHT_M_S,
};

pub struct SceneRun {
    pub capture: SceneCapture,
    pub range_ffts: RangeFftCpi,
    pub map: RangeDopplerMap,
}

pub fn simulate_scene(
    config: &RadarConfig,
    scene: &Scene,
    acquisition: SceneAcquisition,
    direction: RampDirection,
    range_window: Window,
    doppler_window: Window,
) -> Result<SceneRun, ModelError> {
    let capture = capture_scene_cpi(config, scene, direction, acquisition)?;
    let range_ffts = range_fft_cpi(&capture.adc, config, range_window)?;
    let map = doppler_fft(&range_ffts, doppler_window)?;
    Ok(SceneRun {
        capture,
        range_ffts,
        map,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExpectedPeakCheck {
    pub target_index: usize,
    pub range_bin: usize,
    pub signed_doppler_bin: isize,
    pub estimated_range_m: f64,
    pub estimated_velocity_m_s: f64,
    pub expected_apparent_range_m: f64,
    pub predicted_coupling_m: f64,
    pub range_error_m: f64,
    pub velocity_error_m_s: f64,
    pub peak_amplitude: f64,
    pub amplitude_fraction: f64,
}

/// Scenario assertion against supplied ground truth, with fixed +/-1 bin gates.
/// Each gate must contain a local maximum >= 25% of that target's input amplitude.
/// This is a test visibility bound, not a data-driven detection threshold or Pd/Pfa.
/// Overlapping gates are rejected rather than claiming unresolved targets are found.
pub fn check_expected_peaks(
    config: &RadarConfig,
    map: &RangeDopplerMap,
    targets: &[SceneTarget],
) -> Result<Vec<ExpectedPeakCheck>, ModelError> {
    validate_velocity_contract(config)?;
    let m = config.waveform.same_slope_chirps;
    let n = config.valid_samples() / 2 + 1;
    if map.dimensions() != (m, n)
        || map.coefficients.iter().any(|row| row.len() != n)
        || map.velocity_axis_m_s.len() != m
        || map.signed_doppler_bins.len() != m
    {
        return Err(ModelError(
            "scene map dimensions do not match the configuration",
        ));
    }
    let u = (config.valid_indices().start as f64
        + centroid(map.range_window, config.valid_samples())?)
        / config.acquisition.sample_rate_hz;
    let start = map.direction.start_offset_s(config)
        + centroid(map.doppler_window, m)? * config.waveform.same_slope_pri_s;
    let mut checks: Vec<ExpectedPeakCheck> = Vec::new();
    let mut centers: Vec<(usize, usize)> = Vec::new();
    for (target_index, target) in targets.iter().enumerate() {
        target.unit_amplitude_target().validate(config)?;
        if target.amplitude.value() <= 0.0 {
            return Err(ModelError("a muted target has no expected peak"));
        }
        let (fb, fd, geometric_range) = expected_frequencies(
            config,
            target.unit_amplitude_target(),
            map.direction,
            start,
            u,
        );
        let expected_range = fb.abs() * SPEED_OF_LIGHT_M_S / (2.0 * config.slope_hz_per_s());
        let r_center = (expected_range / config.range_bin_spacing_m()).round() as usize;
        let q_center = (fd * m as f64 * config.waveform.same_slope_pri_s).round() as isize;
        let d_signed = q_center + (m / 2) as isize;
        if r_center < 1 || r_center + 1 >= n || d_signed < 1 || d_signed + 1 >= m as isize {
            return Err(ModelError(
                "expected validation gate crosses a map boundary",
            ));
        }
        let d_center = d_signed as usize;
        if centers
            .iter()
            .any(|&(d, r)| d.abs_diff(d_center) <= 2 && r.abs_diff(r_center) <= 2)
        {
            return Err(ModelError(
                "expected target gates overlap; scene check cannot resolve them",
            ));
        }
        centers.push((d_center, r_center));
        let mut best = (d_center, r_center);
        let mut maximum = 0.0;
        for d in d_center - 1..=d_center + 1 {
            for r in r_center - 1..=r_center + 1 {
                let amplitude = map.coefficients[d][r].norm();
                if !amplitude.is_finite() {
                    return Err(ModelError("nonfinite expected-peak gate"));
                }
                if amplitude > maximum {
                    maximum = amplitude;
                    best = (d, r);
                }
            }
        }
        if maximum < 0.25 * target.amplitude.value() {
            return Err(ModelError(
                "expected target peak below scenario visibility bound",
            ));
        }
        let (d, r) = best;
        for neighbor_d in d.saturating_sub(1)..=(d + 1).min(m - 1) {
            for neighbor_r in r.saturating_sub(1)..=(r + 1).min(n - 1) {
                if map.coefficients[neighbor_d][neighbor_r].norm() > maximum {
                    return Err(ModelError("expected gate maximum is not a local peak"));
                }
            }
        }
        if checks
            .iter()
            .any(|p| p.range_bin == r && p.signed_doppler_bin == map.signed_doppler_bins[d])
        {
            return Err(ModelError(
                "same spectral peak matched to multiple expected targets",
            ));
        }
        let range_error = (map.range_axis_m[r] - expected_range).abs();
        let velocity_error = (map.velocity_axis_m_s[d] - target.radial_velocity_m_s).abs();
        let model_bias = fd * config.wavelength_m() / 2.0 - target.radial_velocity_m_s;
        if range_error > config.range_bin_spacing_m() + 1e-8
            || velocity_error > config.velocity_bin_spacing_m_s() + model_bias.abs() + 1e-9
        {
            return Err(ModelError("scene peak exceeds one-bin scenario tolerance"));
        }
        checks.push(ExpectedPeakCheck {
            target_index,
            range_bin: r,
            signed_doppler_bin: map.signed_doppler_bins[d],
            estimated_range_m: map.range_axis_m[r],
            estimated_velocity_m_s: map.velocity_axis_m_s[d],
            expected_apparent_range_m: expected_range,
            predicted_coupling_m: expected_range - geometric_range,
            range_error_m: range_error,
            velocity_error_m_s: velocity_error,
            peak_amplitude: maximum,
            amplitude_fraction: maximum / target.amplitude.value(),
        });
    }
    Ok(checks)
}

pub struct SceneScenario {
    pub name: &'static str,
    pub scene: Scene,
    pub acquisition: SceneAcquisition,
}

/// Two coincident, in-phase contributions test aggregate clipping, not resolution.
pub fn s3_clipping_scenario() -> Result<SceneScenario, ModelError> {
    let target = SceneTarget::new(100.0, 0.0, RelativeAmplitude::new(0.8)?);
    Ok(SceneScenario {
        name: "clipping",
        scene: Scene {
            targets: vec![target, target],
        },
        acquisition: SceneAcquisition {
            noise: None,
            adc_mode: AdcMode::Quantized(IdealQuantizer::new(8, 1.0)?),
        },
    })
}

/// Explicit synthetic stimuli; amplitudes/noise/bits are not hardware specifications.
pub fn s3_scenarios() -> Result<Vec<SceneScenario>, ModelError> {
    let target = |range, velocity, amplitude, phase| -> Result<SceneTarget, ModelError> {
        Ok(SceneTarget {
            range_m: range,
            radial_velocity_m_s: velocity,
            amplitude: RelativeAmplitude::new(amplitude)?,
            reflection_phase_rad: phase,
        })
    };
    let separated = Scene {
        targets: vec![
            target(100.0, 10.0, 0.55, 0.3)?,
            target(347.2, -13.4, 0.35, 1.1)?,
        ],
    };
    let ideal = SceneAcquisition::default();
    Ok(vec![
        SceneScenario {
            name: "separated",
            scene: separated.clone(),
            acquisition: ideal,
        },
        SceneScenario {
            name: "same-range",
            scene: Scene {
                targets: vec![
                    target(200.3, -12.0, 0.45, 0.2)?,
                    target(200.3, 14.2, 0.35, 0.8)?,
                ],
            },
            acquisition: ideal,
        },
        SceneScenario {
            name: "similar-velocity",
            scene: Scene {
                targets: vec![target(120.2, 8.0, 0.5, 0.4)?, target(450.4, 8.2, 0.3, 1.2)?],
            },
            acquisition: ideal,
        },
        SceneScenario {
            name: "unequal-amplitude",
            scene: Scene {
                targets: vec![
                    target(300.2, 6.0, 0.8, 0.3)?,
                    target(312.2, 6.0, 0.12, 0.7)?,
                ],
            },
            acquisition: ideal,
        },
        SceneScenario {
            name: "noisy",
            scene: separated.clone(),
            acquisition: SceneAcquisition {
                noise: Some(Awgn::new(0.2, 0x5eed2026)?),
                adc_mode: AdcMode::IdealFloat,
            },
        },
        SceneScenario {
            name: "quantized-noisy",
            scene: separated,
            acquisition: SceneAcquisition {
                noise: Some(Awgn::new(0.1, 0x5eed2026)?),
                adc_mode: AdcMode::Quantized(IdealQuantizer::new(10, 2.0)?),
            },
        },
    ])
}
