//! Named deterministic MVP suite. Policy is explicit and independent of CFAR.
use crate::{
    batch::Scenario,
    criteria::ValidationCriteria,
    detection::{s4_detector_config, s4_scenarios, AssociationGates},
    engine::{GroundTruth, OutputSelection, SimulationRequest},
};
use radar_dsp::window::Window;
use radar_model::{
    adc::SceneAcquisition,
    config::RadarConfig,
    scene::{RelativeAmplitude, Scene, SceneTarget},
    waveform::RampDirection,
    ModelError,
};

pub const MVP_SUITE_ID: &str = "mvp-v1";

pub fn mvp_suite() -> Result<Vec<Scenario>, ModelError> {
    let radar = RadarConfig::frozen_mvp();
    let request = |scene, acquisition| -> Result<SimulationRequest, ModelError> {
        Ok(SimulationRequest {
            radar,
            scene,
            acquisition,
            direction: RampDirection::Up,
            range_window: Window::PeriodicHann,
            doppler_window: Window::PeriodicHann,
            detector: s4_detector_config(),
            ground_truth: Some(GroundTruth::Scene),
            association_gates: AssociationGates::one_bin(&radar)?,
            outputs: OutputSelection::default(),
        })
    };
    let clean = ValidationCriteria {
        max_absolute_range_error_m: Some(radar.range_bin_spacing_m()),
        max_absolute_velocity_error_m_s: Some(radar.velocity_bin_spacing_m_s()),
        allowed_false_positives: Some(0),
        allowed_missed_targets: Some(0),
        minimum_precision: Some(1.0),
        minimum_recall: Some(1.0),
    };
    let mut cases = Vec::new();
    for case in s4_scenarios()? {
        let mut criteria = clean.clone();
        match case.name {
            "noisy" | "quantized-noisy" => {
                criteria.allowed_false_positives = Some(1);
                criteria.minimum_precision = Some(2.0 / 3.0);
            }
            "low-snr" => {
                criteria.allowed_false_positives = Some(1);
                criteria.allowed_missed_targets = Some(1);
                criteria.minimum_precision = Some(0.5);
                criteria.minimum_recall = Some(0.5);
            }
            "noise-only" => {
                criteria = ValidationCriteria {
                    allowed_false_positives: Some(1),
                    allowed_missed_targets: Some(0),
                    ..ValidationCriteria::default()
                };
            }
            _ => (),
        }
        cases.push(Scenario {
            id: case.name.into(),
            request: request(case.scene, case.acquisition)?,
            criteria,
        });
    }
    // Reuse S1/S2 representative ranges and signed/envelope velocities through
    // the current physical scene model. Original S1/S2 tests remain untouched.
    for (id, range, velocity) in [
        ("stationary-10m", 10.0, 0.0),
        ("stationary-1000m", 1000.0, 0.0),
        ("positive-velocity", 347.2, 13.4),
        ("negative-velocity", 347.2, -13.4),
        ("positive-envelope", 500.0, 25.0),
        ("negative-envelope", 500.0, -25.0),
    ] {
        cases.push(Scenario {
            id: id.into(),
            request: request(
                Scene {
                    targets: vec![SceneTarget::new(
                        range,
                        velocity,
                        RelativeAmplitude::new(0.55)?,
                    )],
                },
                SceneAcquisition::default(),
            )?,
            criteria: clean.clone(),
        });
    }
    Ok(cases)
}

pub fn built_in_scenario(id: &str) -> Result<Scenario, ModelError> {
    if id.starts_with("s7-") {
        return approved_suite()?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or(ModelError("unknown S7 scenario"));
    }
    mvp_suite()?
        .into_iter()
        .find(|s| s.id == id)
        .ok_or(ModelError("unknown built-in scenario"))
}

/// Current acquisition contract. Historical mvp-v1 remains separately replayable.
pub fn approved_suite() -> Result<Vec<Scenario>, ModelError> {
    let radar = RadarConfig::approved_s7();
    let mut cases = mvp_suite()?;
    for c in &mut cases {
        c.id = format!("s7-{}", c.id);
        c.request.radar = radar;
        c.request.association_gates = AssociationGates::one_bin(&radar)?;
        if c.criteria.max_absolute_range_error_m.is_some() {
            c.criteria.max_absolute_range_error_m = Some(radar.range_bin_spacing_m());
        }
    }
    let dr = radar.range_bin_spacing_m();
    let dv = radar.velocity_bin_spacing_m_s();
    for (id, targets, sigma) in [
        (
            "adjacent-range",
            vec![(250.0 * dr, 0.0, 0.55), (251.0 * dr, 0.0, 0.55)],
            0.0,
        ),
        (
            "adjacent-doppler",
            vec![(250.0 * dr, 5.0 * dv, 0.55), (250.0 * dr, 6.0 * dv, 0.55)],
            0.0,
        ),
        (
            "near-threshold",
            vec![(347.2, 13.4, 0.55)],
            0.55 / (2.0_f64 * 10.0_f64.powf(-3.5)).sqrt(),
        ),
        ("empty", vec![], 0.0),
    ] {
        let mut c = cases[0].clone();
        c.id = format!("s7-{id}");
        c.request.scene.targets = targets
            .into_iter()
            .map(|(r, v, a)| Ok(SceneTarget::new(r, v, RelativeAmplitude::new(a)?)))
            .collect::<Result<_, ModelError>>()?;
        c.request.acquisition.noise = Some(radar_model::noise::Awgn::new(sigma, 0x53370000)?);
        // These challenge cases retain the strict clean criterion; misses stay failures.
        if id == "empty" {
            c.criteria = ValidationCriteria {
                allowed_false_positives: Some(0),
                allowed_missed_targets: Some(0),
                ..ValidationCriteria::default()
            };
        }
        cases.push(c);
    }
    Ok(cases)
}
