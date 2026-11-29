use radar_dsp::window::Window;
use radar_model::{config::RadarConfig, waveform::RampDirection};
use radar_validation::detection::{noise_only_batch, s4_scenarios, validate_detection};

#[test]
fn full_pipeline_scenarios_match_truth_and_report_false_alarms_and_misses() {
    let config = RadarConfig::frozen_mvp();
    for scenario in s4_scenarios().unwrap() {
        let out = validate_detection(&config, &scenario, RampDirection::Up).unwrap();
        let m = &out.metrics;
        let expected = match scenario.name {
            "clean-single" => (1, 0, 0),
            "noisy" | "quantized-noisy" => (2, 1, 0),
            "low-snr" => (1, 1, 1),
            "noise-only" => (0, 1, 0),
            _ => (2, 0, 0),
        };
        assert_eq!(
            (m.true_positives, m.false_positives, m.false_negatives),
            expected,
            "{}: {m:?}",
            scenario.name
        );
        assert_eq!(out.detector.cfar.training_cells, 144);
        assert_eq!(out.detector.cfar.evaluated_cells, 79_168);
        for pair in &m.matches {
            assert!(pair.apparent_range_error_m.abs() <= config.range_bin_spacing_m());
            assert!(pair.velocity_error_m_s.abs() <= config.velocity_bin_spacing_m_s());
            let truth = scenario.scene.targets[pair.truth_index];
            let detection = &out.detector.detections[pair.detection_index];
            if truth.radial_velocity_m_s != 0.0 {
                assert_eq!(
                    truth.radial_velocity_m_s.signum(),
                    detection.radial_velocity_m_s.signum()
                );
            }
            assert!(detection.power > detection.threshold);
        }
        if scenario.name == "low-snr" {
            assert_eq!(m.matches[0].truth_index, 0);
            assert_eq!(m.recall, Some(0.5));
            assert_eq!(m.precision, Some(0.5));
        }
        if scenario.name == "noise-only" {
            assert_eq!(m.recall, None);
        }
    }
}

#[test]
fn down_slope_detections_keep_physical_velocity_sign_and_apparent_range() {
    let config = RadarConfig::frozen_mvp();
    let scenario = s4_scenarios()
        .unwrap()
        .into_iter()
        .find(|s| s.name == "separated")
        .unwrap();
    let out = validate_detection(&config, &scenario, RampDirection::Down).unwrap();
    assert_eq!(
        (
            out.metrics.true_positives,
            out.metrics.false_positives,
            out.metrics.false_negatives
        ),
        (2, 0, 0)
    );
    for pair in &out.metrics.matches {
        let target = scenario.scene.targets[pair.truth_index];
        let detection = &out.detector.detections[pair.detection_index];
        assert_eq!(
            target.radial_velocity_m_s.signum(),
            detection.radial_velocity_m_s.signum()
        );
        assert!(pair.apparent_range_error_m.abs() < config.range_bin_spacing_m());
        assert!(pair.velocity_error_m_s.abs() < config.velocity_bin_spacing_m_s());
    }
}

#[test]
fn seeded_detection_inputs_hits_and_metrics_are_repeatable() {
    let config = RadarConfig::frozen_mvp();
    let scenario = s4_scenarios()
        .unwrap()
        .into_iter()
        .find(|s| s.name == "quantized-noisy")
        .unwrap();
    let first = validate_detection(&config, &scenario, RampDirection::Up).unwrap();
    let second = validate_detection(&config, &scenario, RampDirection::Up).unwrap();
    assert_eq!(first, second);
}

#[test]
fn bounded_noise_batch_exercises_actual_adc_fft_pipeline() {
    let config = RadarConfig::frozen_mvp();
    let seeds: Vec<_> = (0x53440000..0x53440004).collect();
    for window in [Window::Rectangular, Window::PeriodicHann] {
        let batch = noise_only_batch(&config, &seeds, window).unwrap();
        assert_eq!(batch.evaluated_cells, 4 * 79_168);
        assert!(batch.raw_false_alarm_cells > 0);
        assert!(batch.consolidated_false_detections <= batch.raw_false_alarm_cells);
        // Broad empirical regression bound, NOT a confidence bound or Pfa proof.
        assert!(
            batch.empirical_cell_false_alarm_fraction < 1e-4,
            "{batch:?}"
        );
    }
    assert!(noise_only_batch(&config, &[], Window::Rectangular).is_err());
}
