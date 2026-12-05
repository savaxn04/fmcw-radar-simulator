use radar_gui::{
    input::InputState,
    job::{execute, JobState, JobStatus},
    plots::{color, power_db},
    report,
};
use radar_model::quantization::AdcMode;
use radar_validation::{
    batch::{run_batch, RunOutcome},
    presets,
};
use std::time::{Duration, Instant};

#[test]
fn every_backend_scenario_roundtrips_without_changed_physics_or_policy() {
    for mut expected in presets::mvp_suite().unwrap() {
        let actual = InputState::load(&expected.id).unwrap().scenario().unwrap();
        expected.request.outputs.retain_range_ffts = true;
        expected.request.outputs.retain_adc_samples = true;
        assert_eq!(actual, expected, "{}", expected.id);
    }
    assert!(InputState::load("missing").is_err());
}

#[test]
fn adc_view_preserves_raw_samples_codes_crop_and_physical_times() {
    let run = execute(
        InputState::load("s7-quantized-noisy")
            .unwrap()
            .scenario()
            .unwrap(),
    )
    .unwrap();
    let capture = run.result.adc_capture.as_ref().unwrap();
    let valid = run.result.effective_request.radar.valid_indices();
    assert_eq!(valid, 340..2490);
    assert_eq!(run.plots.adc.len(), 64);
    for (m, n) in [(0, 0), (0, 339), (0, 340), (0, 2489), (0, 2499), (63, 340)] {
        assert_eq!(run.plots.adc[m].len(), 2500);
        let p = run.plots.adc[m][n];
        assert_eq!(p.y, capture.adc.chirps[m][n]);
        assert_eq!(p.x, n as f64 / 50e6 * 1e6);
        assert!((capture.adc.chirp_start_times_s[m] - m as f64 * 110e-6).abs() < 1e-12);
        let AdcMode::Quantized(q) = capture.acquisition.adc_mode else {
            panic!()
        };
        assert_eq!(p.y, capture.codes.as_ref().unwrap()[m][n] as f64 * q.step());
    }
    let mut compact = run.scenario.request.clone();
    compact.outputs.retain_adc_samples = false;
    compact.outputs.retain_range_ffts = false;
    let original = radar_validation::engine::SimulationEngine
        .run(&compact)
        .unwrap();
    assert_eq!(original.range_doppler, run.result.range_doppler);
    assert_eq!(original.metrics, run.result.metrics);
    assert_eq!(original.detection, run.result.detection);
}

#[test]
fn explicit_s7_crop_edits_are_validated_without_silent_contract_changes() {
    let mut input = InputState::load("s7-clean-single").unwrap();
    input.ramp = "0.00006".into();
    input.pri = "0.00013".into();
    // Deliberately retain the explicit crop when extending the raw ramp.
    let s = input.scenario().unwrap();
    assert_eq!(s.request.radar.acquisition.samples_per_ramp, 3000);
    assert_eq!(s.request.radar.valid_indices(), 340..2490);
    for (start, end) in [
        ("0", "2490"),
        ("340", "3001"),
        ("340", "340"),
        ("NaN", "2490"),
    ] {
        input.valid_start = start.into();
        input.valid_end = end.into();
        assert!(input.scenario().is_err());
    }
    input.valid_start = "340".into();
    input.valid_end = "2490".into();
    input.chirps = usize::MAX.to_string();
    assert!(input.scenario().is_err());
    input.chirps = "64".into();
    input.targets[0].amplitude = "inf".into();
    assert!(input.scenario().is_err());
}

#[test]
fn background_batch_keeps_original_requests_and_only_corrects_adjacent_extraction() {
    let mut batch = radar_gui::batch_job::BatchJob::default();
    batch.start(|| {}).unwrap();
    assert!(batch.start(|| {}).is_err());
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut previous = 0;
    while batch.running() {
        batch.poll();
        assert!(batch.progress.0 >= previous);
        previous = batch.progress.0;
        assert!(Instant::now() < deadline, "batch worker timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(batch.status, JobStatus::Completed);
    assert_eq!(batch.progress, (20, 20));
    let actual: serde_json::Value = serde_json::from_str(batch.json.as_ref().unwrap()).unwrap();
    let preserved: serde_json::Value =
        serde_json::from_str(include_str!("../../../experiments/s7/data/suite.json")).unwrap();
    assert_eq!(actual["engine_version"], env!("CARGO_PKG_VERSION"));
    for (new, old) in actual["runs"]
        .as_array()
        .unwrap()
        .iter()
        .zip(preserved["runs"].as_array().unwrap())
    {
        let id = new["scenario_id"].as_str().unwrap();
        if id.contains("adjacent") {
            for key in ["scenario_id", "noise_seed", "effective_request", "criteria"] {
                assert_eq!(new[key], old[key], "{id}: {key}");
            }
            assert_eq!(new["validation"]["passed"], true);
            for (key, value) in [
                ("true_positives", 2),
                ("false_positives", 0),
                ("false_negatives", 0),
            ] {
                assert_eq!(new["summary"]["metrics"][key], value, "{id}");
            }
        } else {
            assert_eq!(new, old, "{id}");
        }
    }
    let a = &batch.report.as_ref().unwrap().aggregate;
    assert_eq!(
        (
            a.passed_runs,
            a.true_positives,
            a.false_positives,
            a.false_negatives,
            a.execution_failed_runs
        ),
        (15, 26, 10, 2, 0)
    );
}

#[test]
fn extreme_cfar_input_is_reported_as_error_without_changing_the_core() {
    let mut input = InputState::load("s7-clean-single").unwrap();
    input.training_range = usize::MAX.to_string();
    assert!(execute(input.scenario().unwrap()).is_err());
}

#[test]
fn coupled_configuration_edits_reuse_backend_validation() {
    let mut input = InputState::load("clean-single").unwrap();
    input.ramp = "0.00006".into();
    input.pri = "0.00013".into();
    let scenario = input.scenario().unwrap();
    assert_eq!(scenario.request.radar.acquisition.samples_per_ramp, 3000);
    assert!((scenario.request.radar.waveform.turnaround_s - 5e-6).abs() < 1e-15);
    input.pri = "0.00001".into();
    assert!(input.scenario().is_err());
    input.pri = "0.00013".into();
    input.ramp = "0.000060001".into();
    assert!(input.scenario().is_err());
    input.ramp = "1".into();
    assert!(input.scenario().is_err());
}

#[test]
fn malformed_nonfinite_and_out_of_bounds_inputs_are_not_clamped() {
    for bad in ["", "oops", "NaN", "inf", "-1", "0"] {
        let mut input = InputState::load("clean-single").unwrap();
        input.carrier = bad.into();
        assert!(input.scenario().is_err(), "{bad}");
        assert_eq!(input.carrier, bad);
    }
    for (range, velocity, amplitude) in [
        ("-1", "0", "1"),
        ("100", "26", "1"),
        ("100", "0", "-1"),
        ("NaN", "0", "1"),
    ] {
        let mut input = InputState::load("clean-single").unwrap();
        input.targets[0].range = range.into();
        input.targets[0].velocity = velocity.into();
        input.targets[0].amplitude = amplitude.into();
        assert!(input.scenario().is_err());
    }
}

#[test]
fn scene_noise_adc_and_u64_seed_edits_preserve_typed_semantics() {
    let mut input = InputState::load("noisy").unwrap();
    let original_count = input.targets.len();
    input.add_target().unwrap();
    assert_eq!(
        input.scenario().unwrap().request.scene.targets.len(),
        original_count + 1
    );
    input.targets.remove(0);
    input.noise_enabled = true;
    input.seed = u64::MAX.to_string();
    input.quantized = true;
    input.bits = "12".into();
    input.full_scale = "2".into();
    let r = input.scenario().unwrap().request;
    assert_eq!(r.acquisition.noise.unwrap().seed(), u64::MAX);
    let AdcMode::Quantized(q) = r.acquisition.adc_mode else {
        panic!()
    };
    assert_eq!((q.bits(), q.full_scale()), (12, 2.0));
    input.bits = "25".into();
    assert!(input.scenario().is_err());
    input.quantized = false;
    input.noise_enabled = false;
    input.seed = "malformed but disabled".into();
    assert!(input.scenario().is_ok());
    input.targets.clear();
    assert!(input.scenario().unwrap().request.scene.targets.is_empty());
}

#[test]
fn current_result_export_matches_existing_batch_schema_and_preserves_undefined() {
    let scenario = InputState::load("noise-only").unwrap().scenario().unwrap();
    let run = execute(scenario.clone()).unwrap();
    let mut existing = run_batch("desktop-single", std::slice::from_ref(&scenario)).unwrap();
    if let RunOutcome::Completed {
        effective_request, ..
    } = &mut existing.runs[0].outcome
    {
        effective_request.outputs = scenario.request.outputs;
    }
    assert_eq!(run.report, existing);
    let json: serde_json::Value = serde_json::from_str(&run.json).unwrap();
    assert_eq!(json["schema_version"], 1);
    assert!(json["aggregate"]["recall"].is_null());
    assert!(json["aggregate"]["mean_absolute_range_error_m"].is_null());
    assert!(json["runs"][0]["summary"].get("range_ffts").is_none());
}

#[test]
fn plotting_keeps_backend_axes_amplitudes_signed_rows_and_power_unchanged() {
    let run = execute(
        InputState::load("negative-velocity")
            .unwrap()
            .scenario()
            .unwrap(),
    )
    .unwrap();
    let map = &run.result.range_doppler;
    let fft = &run.result.range_ffts.as_ref().unwrap().spectra()[0];
    for (i, p) in run.plots.ranges[0].iter().enumerate() {
        assert_eq!(p.x, map.range_axis_m[i]);
        assert_eq!(p.y, fft.amplitudes[i]);
    }
    let (rows, cols) = map.dimensions();
    assert_eq!(run.plots.image.size, [cols, rows]);
    for (row, col) in [(0, 100), (rows - 1, 347), (rows / 2, 500)] {
        assert_eq!(
            run.plots.image.pixels[(rows - 1 - row) * cols + col],
            color(power_db(map.coefficients[row][col].norm_sqr()))
        );
    }
    assert!(run.plots.map_markers.iter().any(|p| p.y < 0.0));
    assert_eq!(
        report::from_result(&run.scenario, &run.result).unwrap(),
        run.report
    );
    assert_eq!(power_db(0.0), -120.0);
}

#[test]
fn worker_prevents_overlapping_runs_and_recovers_after_backend_error() {
    let mut jobs = JobState::default();
    let mut invalid = InputState::load("clean-single")
        .unwrap()
        .scenario()
        .unwrap();
    invalid.request.detector.cfar.pfa = 1.0;
    jobs.start(invalid.clone(), || {}).unwrap();
    assert!(jobs.start(invalid, || {}).is_err());
    let deadline = Instant::now() + Duration::from_secs(30);
    while jobs.running() {
        assert!(jobs.poll().is_none());
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(jobs.status, JobStatus::Failed(_)));
    jobs.start(
        InputState::load("stationary-10m")
            .unwrap()
            .scenario()
            .unwrap(),
        || {},
    )
    .unwrap();
    let mut completed = None;
    while jobs.running() {
        completed = completed.or_else(|| jobs.poll());
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(completed.is_some());
    assert_eq!(jobs.status, JobStatus::Completed);
}

#[test]
fn export_refuses_overwrite_and_reports_bad_paths() {
    let dir = std::env::temp_dir().join(format!("radar-gui-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("result.json");
    report::export_new(&path, "{\"schema_version\":1}").unwrap();
    assert!(report::export_new(&path, "replacement").is_err());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "{\"schema_version\":1}"
    );
    assert!(report::export_new(&dir.join("absent").join("out.json"), "{}").is_err());
    assert!(report::export_new(&dir.join("out.txt"), "{}").is_err());
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
#[test]
fn approved_s7_presets_roundtrip_and_plot_valid_dimensions() {
    use radar_gui::input::InputState;
    for case in radar_validation::presets::approved_suite().unwrap() {
        let input = InputState::load(&case.id).unwrap();
        let edited = input.scenario().unwrap();
        assert_eq!(edited.request.radar, case.request.radar);
        assert_eq!(edited.request.radar.valid_samples(), 2150);
    }
    let input = InputState::load("s7-clean-single").unwrap();
    let mut request = input.scenario().unwrap().request;
    request.outputs.retain_range_ffts = true;
    let result = radar_validation::engine::SimulationEngine
        .run(&request)
        .unwrap();
    assert_eq!(result.range_doppler.dimensions(), (64, 1076));
    assert_eq!(
        result.range_ffts.unwrap().spectra()[0].amplitudes.len(),
        1076
    );
}
