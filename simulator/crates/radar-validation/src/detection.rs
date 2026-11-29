//! S4 full-map detection, truth association, and empirical validation.
use crate::{
    moving::{centroid, expected_frequencies},
    scene::{s3_scenarios, simulate_scene, SceneScenario},
};
use radar_dsp::{
    cfar::CaCfarConfig,
    detection::{detect, Detection, DetectionRun, DetectorConfig, PeakSuppression},
    doppler::RangeDopplerMap,
    window::Window,
};
use radar_model::{
    adc::SceneAcquisition,
    config::RadarConfig,
    noise::Awgn,
    scene::{RelativeAmplitude, Scene, SceneTarget},
    waveform::RampDirection,
    ModelError, SPEED_OF_LIGHT_M_S,
};

/// Simulation policy, not a frozen hardware requirement. Counts are per side.
pub fn s4_cfar_config() -> CaCfarConfig {
    CaCfarConfig {
        training_range: 4,
        training_doppler: 4,
        guard_range: 2,
        guard_doppler: 2,
        pfa: 1e-5,
    }
}
pub fn s4_suppression() -> PeakSuppression {
    PeakSuppression {
        range_radius: 2,
        doppler_radius: 2,
    }
}

pub fn s4_detector_config() -> DetectorConfig {
    DetectorConfig {
        cfar: s4_cfar_config(),
        suppression: s4_suppression(),
        minimum_power: 1e-12,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct AssociationGates {
    pub range_m: f64,
    pub velocity_m_s: f64,
}
impl AssociationGates {
    pub fn one_bin(config: &RadarConfig) -> Result<Self, ModelError> {
        config.validate()?;
        Ok(Self {
            range_m: config.range_bin_spacing_m(),
            velocity_m_s: config.velocity_bin_spacing_m_s(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct TargetTruth {
    pub apparent_range_m: f64,
    pub geometric_range_m: f64,
    pub velocity_m_s: f64,
}

/// Expected single-slope apparent range at the two windows' temporal centroids.
/// Retains geometric range separately; no implicit coupling compensation.
pub fn scene_truth(
    config: &RadarConfig,
    map: &RangeDopplerMap,
    scene: &Scene,
) -> Result<Vec<TargetTruth>, ModelError> {
    config.validate()?;
    if map.dimensions()
        != (
            config.waveform.same_slope_chirps,
            config.valid_samples() / 2 + 1,
        )
    {
        return Err(ModelError(
            "truth map dimensions do not match configuration",
        ));
    }
    let u = (config.valid_indices().start as f64
        + centroid(map.range_window, config.valid_samples())?)
        / config.acquisition.sample_rate_hz;
    let start = map.direction.start_offset_s(config)
        + centroid(map.doppler_window, config.waveform.same_slope_chirps)?
            * config.waveform.same_slope_pri_s;
    scene
        .targets
        .iter()
        .map(|t| {
            t.unit_amplitude_target().validate(config)?;
            let (fb, _, geometric_range_m) =
                expected_frequencies(config, t.unit_amplitude_target(), map.direction, start, u);
            Ok(TargetTruth {
                apparent_range_m: fb.abs() * SPEED_OF_LIGHT_M_S / (2.0 * config.slope_hz_per_s()),
                geometric_range_m,
                velocity_m_s: t.radial_velocity_m_s,
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TargetMatch {
    pub truth_index: usize,
    pub detection_index: usize,
    pub apparent_range_error_m: f64,
    pub geometric_range_error_m: f64,
    pub velocity_error_m_s: f64,
}
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DetectionMetrics {
    pub true_positives: usize,
    pub false_positives: usize,
    pub false_negatives: usize,
    /// None when there are no detections.
    pub precision: Option<f64>,
    /// Deterministic recall, NOT statistically established Pd. None for no truth.
    pub recall: Option<f64>,
    pub matches: Vec<TargetMatch>,
    pub mean_absolute_apparent_range_error_m: Option<f64>,
    pub mean_absolute_geometric_range_error_m: Option<f64>,
    pub mean_absolute_velocity_error_m_s: Option<f64>,
}

/// Maximum-cardinality one-to-one gated matching. Each truth's candidates are
/// visited by normalized squared distance, then detection index; truth order is
/// input order. Augmenting paths avoid greedy false misses. Not a global min-cost fit.
pub fn associate(
    truth: &[TargetTruth],
    detections: &[Detection],
    gates: AssociationGates,
) -> Result<DetectionMetrics, ModelError> {
    if !gates.range_m.is_finite()
        || gates.range_m <= 0.0
        || !gates.velocity_m_s.is_finite()
        || gates.velocity_m_s <= 0.0
        || truth.iter().any(|t| {
            !t.apparent_range_m.is_finite()
                || !t.geometric_range_m.is_finite()
                || !t.velocity_m_s.is_finite()
        })
        || detections
            .iter()
            .any(|d| !d.range_m.is_finite() || !d.radial_velocity_m_s.is_finite())
    {
        return Err(ModelError(
            "association requires finite inputs and positive gates",
        ));
    }
    let candidates: Vec<Vec<usize>> = truth
        .iter()
        .map(|t| {
            let mut options: Vec<_> = detections
                .iter()
                .enumerate()
                .filter_map(|(i, d)| {
                    let dr = (d.range_m - t.apparent_range_m) / gates.range_m;
                    let dv = (d.radial_velocity_m_s - t.velocity_m_s) / gates.velocity_m_s;
                    (dr.abs() <= 1.0 && dv.abs() <= 1.0).then_some((i, dr * dr + dv * dv))
                })
                .collect();
            options.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
            options.into_iter().map(|(i, _)| i).collect()
        })
        .collect();
    fn augment(
        t: usize,
        candidates: &[Vec<usize>],
        seen: &mut [bool],
        owners: &mut [Option<usize>],
    ) -> bool {
        for &d in &candidates[t] {
            if seen[d] {
                continue;
            }
            seen[d] = true;
            if owners[d].is_none() || augment(owners[d].unwrap(), candidates, seen, owners) {
                owners[d] = Some(t);
                return true;
            }
        }
        false
    }
    let mut owners = vec![None; detections.len()];
    for t in 0..truth.len() {
        augment(
            t,
            &candidates,
            &mut vec![false; detections.len()],
            &mut owners,
        );
    }
    let mut matches: Vec<_> = owners
        .iter()
        .enumerate()
        .filter_map(|(d, t)| {
            t.map(|t| TargetMatch {
                truth_index: t,
                detection_index: d,
                apparent_range_error_m: detections[d].range_m - truth[t].apparent_range_m,
                geometric_range_error_m: detections[d].range_m - truth[t].geometric_range_m,
                velocity_error_m_s: detections[d].radial_velocity_m_s - truth[t].velocity_m_s,
            })
        })
        .collect();
    matches.sort_by_key(|m| m.truth_index);
    let tp = matches.len();
    let mean = |f: fn(&TargetMatch) -> f64| {
        (tp > 0).then(|| matches.iter().map(|m| f(m).abs()).sum::<f64>() / tp as f64)
    };
    Ok(DetectionMetrics {
        true_positives: tp,
        false_positives: detections.len() - tp,
        false_negatives: truth.len() - tp,
        precision: (!detections.is_empty()).then(|| tp as f64 / detections.len() as f64),
        recall: (!truth.is_empty()).then(|| tp as f64 / truth.len() as f64),
        mean_absolute_apparent_range_error_m: mean(|m| m.apparent_range_error_m),
        mean_absolute_geometric_range_error_m: mean(|m| m.geometric_range_error_m),
        mean_absolute_velocity_error_m_s: mean(|m| m.velocity_error_m_s),
        matches,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct DetectionValidation {
    pub detector: DetectionRun,
    pub metrics: DetectionMetrics,
}
pub fn validate_detection(
    config: &RadarConfig,
    scenario: &SceneScenario,
    direction: RampDirection,
) -> Result<DetectionValidation, ModelError> {
    let run = simulate_scene(
        config,
        &scenario.scene,
        scenario.acquisition,
        direction,
        Window::PeriodicHann,
        Window::PeriodicHann,
    )?;
    let detector = detect(&run.map, s4_detector_config())?;
    let metrics = associate(
        &scene_truth(config, &run.map, &scenario.scene)?,
        &detector.detections,
        AssociationGates::one_bin(config)?,
    )?;
    Ok(DetectionValidation { detector, metrics })
}

/// Explicit synthetic stimuli, no link-budget or hardware noise assumptions.
pub fn s4_scenarios() -> Result<Vec<SceneScenario>, ModelError> {
    let mut scenarios = s3_scenarios()?;
    let target = |r, v, a| Ok::<_, ModelError>(SceneTarget::new(r, v, RelativeAmplitude::new(a)?));
    scenarios.insert(
        0,
        SceneScenario {
            name: "clean-single",
            scene: Scene {
                targets: vec![target(100.0, 0.0, 0.55)?],
            },
            acquisition: SceneAcquisition::default(),
        },
    );
    scenarios.push(SceneScenario {
        name: "nearby",
        scene: Scene {
            targets: vec![target(250.2, 6.0, 0.5)?, target(254.2, 6.0, 0.4)?],
        },
        acquisition: SceneAcquisition::default(),
    });
    scenarios.push(SceneScenario {
        name: "low-snr",
        scene: Scene {
            targets: vec![target(100.0, 10.0, 0.55)?, target(347.2, -13.4, 0.0001)?],
        },
        acquisition: SceneAcquisition {
            noise: Some(Awgn::new(0.2, 0x5eed2026)?),
            ..SceneAcquisition::default()
        },
    });
    scenarios.push(SceneScenario {
        name: "noise-only",
        scene: Scene::default(),
        acquisition: SceneAcquisition {
            noise: Some(Awgn::new(0.2, 0x5eed2026)?),
            ..SceneAcquisition::default()
        },
    });
    Ok(scenarios)
}

#[derive(Debug, Clone, PartialEq)]
pub struct NoiseBatch {
    pub seeds: Vec<u64>,
    pub evaluated_cells: usize,
    pub raw_false_alarm_cells: usize,
    pub consolidated_false_detections: usize,
    pub empirical_cell_false_alarm_fraction: f64,
}
/// Actual real-ADC -> FFT -> CFAR pipeline. Cell fraction, not per-frame Pfa.
pub fn noise_only_batch(
    config: &RadarConfig,
    seeds: &[u64],
    window: Window,
) -> Result<NoiseBatch, ModelError> {
    if seeds.is_empty() {
        return Err(ModelError("noise batch requires explicit seeds"));
    }
    let mut batch = NoiseBatch {
        seeds: seeds.to_vec(),
        evaluated_cells: 0,
        raw_false_alarm_cells: 0,
        consolidated_false_detections: 0,
        empirical_cell_false_alarm_fraction: 0.0,
    };
    for &seed in seeds {
        let run = simulate_scene(
            config,
            &Scene::default(),
            SceneAcquisition {
                noise: Some(Awgn::new(0.2, seed)?),
                ..SceneAcquisition::default()
            },
            RampDirection::Up,
            window,
            window,
        )?;
        let detector = detect(&run.map, s4_detector_config())?;
        batch.evaluated_cells += detector.cfar.evaluated_cells;
        batch.raw_false_alarm_cells += detector.cfar.hits.len();
        batch.consolidated_false_detections += detector.detections.len();
    }
    batch.empirical_cell_false_alarm_fraction =
        batch.raw_false_alarm_cells as f64 / batch.evaluated_cells as f64;
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn det(r: f64) -> Detection {
        Detection {
            range_bin: 0,
            doppler_row: 0,
            signed_doppler_bin: 0,
            range_m: r,
            radial_velocity_m_s: 0.0,
            power: 1.0,
            threshold: 0.1,
            cfar_threshold: 0.1,
            training_noise_power: 0.01,
            power_to_training_mean: Some(100.0),
        }
    }
    #[test]
    fn association_is_one_to_one_and_repairs_greedy_conflict() {
        let t = |r| TargetTruth {
            apparent_range_m: r,
            geometric_range_m: r - 0.2,
            velocity_m_s: 0.0,
        };
        let m = associate(
            &[t(10.0), t(9.5)],
            &[det(9.8), det(10.8), det(20.0)],
            AssociationGates {
                range_m: 1.0,
                velocity_m_s: 1.0,
            },
        )
        .unwrap();
        assert_eq!(
            (m.true_positives, m.false_positives, m.false_negatives),
            (2, 1, 0)
        );
        assert_eq!(m.precision, Some(2.0 / 3.0));
        assert_eq!(m.recall, Some(1.0));
        assert_eq!(m.matches[0].detection_index, 1);
        assert_eq!(m.matches[1].detection_index, 0);
        assert!((m.mean_absolute_apparent_range_error_m.unwrap() - 0.55).abs() < 1e-12);
        let duplicate = associate(
            &[t(10.0), t(10.0)],
            &[det(10.0)],
            AssociationGates {
                range_m: 1.0,
                velocity_m_s: 1.0,
            },
        )
        .unwrap();
        assert_eq!(
            (duplicate.true_positives, duplicate.false_negatives),
            (1, 1)
        );
    }
    #[test]
    fn empty_metrics_and_invalid_gates_are_explicit() {
        let gates = AssociationGates {
            range_m: 1.0,
            velocity_m_s: 1.0,
        };
        let m = associate(&[], &[], gates).unwrap();
        assert_eq!(m.precision, None);
        assert_eq!(m.recall, None);
        assert_eq!(m.mean_absolute_velocity_error_m_s, None);
        assert!(associate(
            &[],
            &[],
            AssociationGates {
                range_m: f64::NAN,
                ..gates
            }
        )
        .is_err());
        let m = associate(&[], &[det(10.0)], gates).unwrap();
        assert_eq!(m.false_positives, 1);
        assert_eq!(m.precision, Some(0.0));
    }
}
