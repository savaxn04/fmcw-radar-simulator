use radar_model::waveform::RampDirection;
use radar_validation::{
    batch::{aggregate, run_batch, RunOutcome},
    criteria::{ValidationCriteria, ValidationFailure},
    detection::{associate, scene_truth, validate_detection, AssociationGates, TargetTruth},
    engine::{GroundTruth, OutputSelection, SimulationEngine},
    presets::{built_in_scenario, mvp_suite, MVP_SUITE_ID},
};

#[test]
fn single_api_preserves_s4_and_seeded_samples_complex_data_and_metrics() {
    let mut case = built_in_scenario("quantized-noisy").unwrap();
    case.request.outputs = OutputSelection {
        retain_adc_samples: true,
        retain_range_ffts: true,
    };
    let first = SimulationEngine.run(&case.request).unwrap();
    assert_eq!(first, SimulationEngine.run(&case.request).unwrap());
    assert_eq!(first.adc_metadata.total_samples, 160_000);
    assert!(first.adc_metadata.quantized_codes_generated);
    assert_eq!(first.adc_capture.as_ref().unwrap().adc.chirps.len(), 64);
    assert_eq!(first.range_ffts.as_ref().unwrap().spectra().len(), 64);
    assert_eq!(first.range_doppler.dimensions(), (64, 1251));
    let legacy = radar_validation::scene::SceneScenario {
        name: "quantized-noisy",
        scene: case.request.scene.clone(),
        acquisition: case.request.acquisition,
    };
    let s4 = validate_detection(&case.request.radar, &legacy, RampDirection::Up).unwrap();
    assert_eq!(first.detection, s4.detector);
    assert_eq!(first.metrics, Some(s4.metrics));
    case.request.outputs = OutputSelection::default();
    let lean = SimulationEngine.run(&case.request).unwrap();
    assert!(lean.adc_capture.is_none() && lean.range_ffts.is_none());
    assert_eq!(lean.range_doppler, first.range_doppler);
    assert_eq!(lean.metrics, first.metrics);
}

#[test]
fn truth_is_optional_and_explicit_truth_uses_the_same_convention() {
    let mut request = built_in_scenario("clean-single").unwrap().request;
    request.ground_truth = None;
    let unscored = SimulationEngine.run(&request).unwrap();
    assert_eq!(unscored.metrics, None);
    let truth = scene_truth(&request.radar, &unscored.range_doppler, &request.scene).unwrap();
    request.ground_truth = Some(GroundTruth::Explicit(truth));
    let scored = SimulationEngine.run(&request).unwrap();
    assert_eq!(scored.detection, unscored.detection);
    assert_eq!(scored.metrics.unwrap().true_positives, 1);
    request.ground_truth = Some(GroundTruth::Explicit(vec![TargetTruth {
        apparent_range_m: f64::NAN,
        geometric_range_m: 100.0,
        velocity_m_s: 0.0,
    }]));
    assert!(SimulationEngine.run(&request).is_err());
}

#[test]
fn mvp_suite_passes_and_json_keeps_configuration_units_nulls_and_seeds() {
    let cases = mvp_suite().unwrap();
    assert_eq!(cases.len(), 16);
    let report = run_batch(MVP_SUITE_ID, &cases).unwrap();
    assert_eq!(report.aggregate.run_count, 16);
    assert_eq!(report.aggregate.passed_runs, 16, "{:?}", report.runs);
    assert_eq!(
        (
            report.aggregate.true_positives,
            report.aggregate.false_positives,
            report.aggregate.false_negatives
        ),
        (22, 4, 1)
    );
    assert_eq!(report.aggregate.precision, Some(22.0 / 26.0));
    assert_eq!(report.aggregate.recall, Some(22.0 / 23.0));
    assert!(report.aggregate.max_absolute_range_error_m.unwrap() < 1.0);
    assert!(report.aggregate.max_absolute_velocity_error_m_s.unwrap() < 1.0);
    let json = report.to_json().unwrap();
    assert_eq!(json, report.to_json().unwrap());
    let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed["schema_version"], 1);
    assert_eq!(
        parsed["runs"][0]["summary"]["range_doppler_dimensions"],
        serde_json::json!([64, 1251])
    );
    assert_eq!(
        parsed["runs"][0]["effective_request"]["radar"]["acquisition"]["sample_rate_hz"],
        50e6
    );
    let noise = parsed["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["scenario_id"] == "noise-only")
        .unwrap();
    assert!(noise["summary"]["metrics"]["recall"].is_null());
    assert_eq!(noise["noise_seed"], 0x5eed2026_u64);
    assert_eq!(
        noise["effective_request"]["acquisition"]["noise"]["seed"],
        noise["noise_seed"]
    );
    assert!(!json.contains("coefficients")); // Summary export deliberately omits large arrays.
}

#[test]
fn batch_continues_after_execution_errors_and_exposes_validation_failures() {
    let good = built_in_scenario("clean-single").unwrap();
    let mut invalid = good.clone();
    invalid.id = "invalid".into();
    invalid.request.radar.waveform.bandwidth_hz = f64::NAN;
    let mut strict = good.clone();
    strict.id = "strict".into();
    strict.criteria.max_absolute_range_error_m = Some(0.0);
    let mut invalid_criteria = good.clone();
    invalid_criteria.criteria.minimum_recall = Some(f64::NAN);
    let report = run_batch("errors", &[invalid, strict, invalid_criteria, good]).unwrap();
    assert_eq!(
        (
            report.aggregate.passed_runs,
            report.aggregate.failed_runs,
            report.aggregate.execution_failed_runs
        ),
        (1, 3, 2)
    );
    assert_eq!(report.aggregate.metric_runs, 2);
    assert!(matches!(
        report.runs[0].outcome,
        RunOutcome::ExecutionFailed { .. }
    ));
    match &report.runs[1].outcome {
        RunOutcome::Completed { validation, .. } => assert!(
            matches!(&validation.failures[0], ValidationFailure::AboveMaximum { metric, .. } if metric == "absolute_apparent_range_error_m")
        ),
        _ => panic!("strict criterion must fail validation, not execution"),
    }
    let parsed: serde_json::Value = serde_json::from_str(&report.to_json().unwrap()).unwrap();
    assert_eq!(parsed["runs"][0]["status"], "execution_failed");
    assert!(parsed["runs"][0].get("effective_request").is_none());
    assert!(run_batch("empty", &[]).is_err());
}

#[test]
fn criteria_undefined_metrics_and_limits_are_explicit() {
    let empty = associate(
        &[],
        &[],
        AssociationGates {
            range_m: 1.0,
            velocity_m_s: 1.0,
        },
    )
    .unwrap();
    let policy = ValidationCriteria {
        minimum_precision: Some(0.0),
        minimum_recall: Some(0.0),
        max_absolute_range_error_m: Some(1.0),
        max_absolute_velocity_error_m_s: Some(1.0),
        ..ValidationCriteria::default()
    };
    let outcome = policy.evaluate(Some(&empty)).unwrap();
    assert!(!outcome.passed);
    assert_eq!(outcome.failures.len(), 4);
    assert!(outcome
        .failures
        .iter()
        .all(|f| matches!(f, ValidationFailure::UndefinedMetric { .. })));
    assert_eq!(
        policy.evaluate(None).unwrap().failures,
        vec![ValidationFailure::MissingGroundTruth]
    );
    assert!(ValidationCriteria {
        minimum_recall: Some(1.1),
        ..policy.clone()
    }
    .validate()
    .is_err());
    assert!(ValidationCriteria {
        max_absolute_range_error_m: Some(-1.0),
        ..policy
    }
    .validate()
    .is_err());
}

#[test]
fn every_criterion_reports_failure_and_accepts_its_exact_boundary() {
    let mut m = associate(
        &[],
        &[],
        AssociationGates {
            range_m: 1.0,
            velocity_m_s: 1.0,
        },
    )
    .unwrap();
    m.true_positives = 1;
    m.false_positives = 1;
    m.false_negatives = 1;
    m.precision = Some(0.5);
    m.recall = Some(0.5);
    m.matches.push(radar_validation::detection::TargetMatch {
        truth_index: 0,
        detection_index: 0,
        apparent_range_error_m: -0.4,
        geometric_range_error_m: -0.5,
        velocity_error_m_s: 0.8,
    });
    let mut policy = ValidationCriteria {
        max_absolute_range_error_m: Some(0.3),
        max_absolute_velocity_error_m_s: Some(0.7),
        allowed_false_positives: Some(0),
        allowed_missed_targets: Some(0),
        minimum_precision: Some(0.6),
        minimum_recall: Some(0.6),
    };
    assert_eq!(policy.evaluate(Some(&m)).unwrap().failures.len(), 6);
    policy.max_absolute_range_error_m = Some(0.4);
    policy.max_absolute_velocity_error_m_s = Some(0.8);
    policy.allowed_false_positives = Some(1);
    policy.allowed_missed_targets = Some(1);
    policy.minimum_precision = Some(0.5);
    policy.minimum_recall = Some(0.5);
    assert!(policy.evaluate(Some(&m)).unwrap().passed);
    m.matches[0].velocity_error_m_s = f64::NAN;
    assert!(policy.evaluate(Some(&m)).is_err());
}

#[test]
fn aggregation_weights_matches_not_runs_and_counts_failures() {
    // Obtain metadata/config from one real run, then use explicit arithmetic
    // fixtures for aggregation without repeatedly synthesizing waveforms.
    let mut report = run_batch("fixture", &[built_in_scenario("clean-single").unwrap()]).unwrap();
    let mut second = report.runs[0].clone();
    second.run_index = 1;
    if let RunOutcome::Completed {
        summary,
        validation,
        ..
    } = &mut report.runs[0].outcome
    {
        let m = summary.metrics.as_mut().unwrap();
        m.matches[0].apparent_range_error_m = 0.3;
        m.matches[0].velocity_error_m_s = -0.6;
        m.false_positives = 1;
        validation.passed = false;
    }
    if let RunOutcome::Completed { summary, .. } = &mut second.outcome {
        let m = summary.metrics.as_mut().unwrap();
        m.true_positives = 2;
        m.false_negatives = 1;
        m.matches[0].apparent_range_error_m = -0.9;
        m.matches[0].velocity_error_m_s = 0.3;
        m.matches.push(m.matches[0].clone());
    }
    report.runs.push(second);
    let m = aggregate(&report.runs);
    assert_eq!(
        (m.true_positives, m.false_positives, m.false_negatives),
        (3, 1, 1)
    );
    assert_eq!(m.precision, Some(0.75));
    assert_eq!(m.recall, Some(0.75));
    assert!((m.mean_absolute_range_error_m.unwrap() - 0.7).abs() < 1e-12);
    assert!((m.mean_absolute_velocity_error_m_s.unwrap() - 0.4).abs() < 1e-12);
    assert_eq!(m.max_absolute_range_error_m, Some(0.9));
    assert_eq!(m.matched_error_count, 3);
    assert_eq!((m.passed_runs, m.failed_runs), (1, 1));
    assert_eq!(aggregate(&[]).precision, None);
}

#[test]
fn explicit_seed_expansion_is_reproducible_and_rejects_noiseless_override() {
    let base = built_in_scenario("noise-only").unwrap();
    let seeds = [0x53440000, 0x53440001];
    let cases: Vec<_> = seeds
        .into_iter()
        .map(|s| base.with_noise_seed(s).unwrap())
        .collect();
    let first = run_batch("seeded", &cases).unwrap();
    assert_eq!(
        (first.aggregate.passed_runs, first.aggregate.failed_runs),
        (1, 1)
    );
    assert_eq!(first.aggregate.false_positives, 3);
    assert_eq!(first, run_batch("seeded", &cases).unwrap());
    assert_eq!(
        first
            .runs
            .iter()
            .map(|r| r.noise_seed.unwrap())
            .collect::<Vec<_>>(),
        seeds
    );
    assert!(built_in_scenario("clean-single")
        .unwrap()
        .with_noise_seed(0)
        .is_err());
}
