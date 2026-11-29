use radar_dsp::range::range_fft;
use radar_model::{
    adc::capture_same_slope_cpi, config::RadarConfig, target::StationaryTarget,
    waveform::RampDirection,
};
use radar_validation::validate_stationary_range;

fn target(range_m: f64) -> StationaryTarget {
    StationaryTarget {
        range_m,
        amplitude: 0.8,
        phase_rad: 0.3,
    }
}

#[test]
fn validates_1000m_and_shorter_ranges_on_every_chirp() {
    let config = RadarConfig::frozen_mvp();
    for (range, expected_hz, expected_bin) in [
        (1000.0, 20_013_845.71188912, 1001),
        (100.0, 2_001_384.571188912, 100),
        (10.0, 200_138.4571188912, 10),
    ] {
        for direction in [RampDirection::Up, RampDirection::Down] {
            let result = validate_stationary_range(&config, target(range), direction).unwrap();
            assert!((result.expected_beat_hz.abs() - expected_hz).abs() < 1e-7);
            assert_eq!(result.peak_bin, expected_bin);
            assert!(result.absolute_error_m <= result.half_bin_tolerance_m);
            assert_eq!(result.chirps_validated, 64);
        }
    }
}

#[test]
fn configured_capture_dimensions_timing_and_repeatability() {
    let config = RadarConfig::frozen_mvp();
    let a = capture_same_slope_cpi(&config, target(1000.0), RampDirection::Up).unwrap();
    let b = capture_same_slope_cpi(&config, target(1000.0), RampDirection::Up).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.chirps.len(), 64);
    assert_eq!(a.sample_rate_hz, 50e6);
    assert_eq!(a.same_slope_pri_s, 110e-6);
    for chirp in &a.chirps {
        assert_eq!(chirp.len(), 2500);
        assert!(chirp.iter().all(|x| x.is_finite() && x.abs() <= 0.8));
        assert!((chirp[0] - 0.8 * 0.3_f64.cos()).abs() < 1e-14);
        // Independent analytic reference verifies actual sample timing/frequency.
        for (n, &sample) in chirp.iter().enumerate() {
            let expected =
                0.8 * (std::f64::consts::TAU * 20_013_845.71188912 * n as f64 / 50e6 + 0.3).cos();
            assert!((sample - expected).abs() < 1e-10);
        }
    }
    assert_eq!(
        range_fft(&a.chirps[0], &config).unwrap(),
        range_fft(&b.chirps[0], &config).unwrap()
    );
}

#[test]
fn changing_range_changes_samples_and_peak() {
    let config = RadarConfig::frozen_mvp();
    let a = capture_same_slope_cpi(&config, target(100.0), RampDirection::Up).unwrap();
    let b = capture_same_slope_cpi(&config, target(1000.0), RampDirection::Up).unwrap();
    assert_ne!(a.chirps[0], b.chirps[0]);
    assert_ne!(
        range_fft(&a.chirps[0], &config).unwrap().peak_bin(),
        range_fft(&b.chirps[0], &config).unwrap().peak_bin()
    );
}
