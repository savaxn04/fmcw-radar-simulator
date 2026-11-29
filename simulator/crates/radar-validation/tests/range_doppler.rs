use radar_dsp::{
    doppler::{doppler_fft, range_fft_cpi},
    window::Window,
};
use radar_model::{
    adc::capture_moving_cpi, config::RadarConfig, motion::MovingBeatSignal, target::MovingTarget,
    waveform::RampDirection,
};
use radar_validation::moving::{
    validate_moving_range_doppler, validate_velocity_contract, S2_SCENARIOS,
};

fn target(range_m: f64, radial_velocity_m_s: f64) -> MovingTarget {
    MovingTarget {
        range_m,
        radial_velocity_m_s,
        amplitude: 0.8,
        reflection_phase_rad: 0.3,
    }
}

#[test]
fn frozen_velocity_sampling_and_nominal_rectangular_resolution() {
    let c = RadarConfig::frozen_mvp();
    validate_velocity_contract(&c).unwrap();
    assert_eq!(c.waveform.carrier_hz, 24.125e9);
    assert!((c.velocity_bin_spacing_m_s() - 0.882573180640603).abs() < 1e-12);
    assert!((c.unambiguous_velocity_m_s() - 28.2423417804993).abs() < 1e-12);
    assert!(c.velocity_bin_spacing_m_s() <= 1.0);
    assert!(c.unambiguous_velocity_m_s() > 25.0);
    // Conservative phase-frequency checks at both range and velocity envelopes.
    for r in [10.2, 999.8] {
        for v in [-25.0, 25.0] {
            for direction in [RampDirection::Up, RampDirection::Down] {
                MovingBeatSignal::new(&c, target(r, v), direction).unwrap();
            }
        }
    }
    let mut invalid = c;
    invalid.waveform.same_slope_chirps = 32;
    assert!(validate_velocity_contract(&invalid).is_err());
    invalid = c;
    invalid.waveform.turnaround_s = 100e-6;
    invalid.waveform.same_slope_pri_s = 300e-6;
    assert!(validate_velocity_contract(&invalid).is_err());
}

#[test]
fn stationary_signed_motion_and_envelope_match_expected_bins() {
    let c = RadarConfig::frozen_mvp();
    let expected_q = [0, 11, -11, 28, -28, 15];
    let expected_range_up = [1001, 100, 100, 401, 400, 348];
    let expected_range_down = [1001, 100, 100, 400, 401, 347];
    for (i, (range, v)) in S2_SCENARIOS.into_iter().enumerate() {
        for direction in [RampDirection::Up, RampDirection::Down] {
            let r = validate_moving_range_doppler(
                &c,
                target(range, v),
                direction,
                Window::Rectangular,
                Window::Rectangular,
            )
            .unwrap();
            assert_eq!(r.dimensions, (64, 1251));
            assert_eq!(r.chirps_validated, 64);
            assert_eq!(r.signed_doppler_bin, expected_q[i]);
            assert_eq!(
                r.range_bin,
                if direction == RampDirection::Up {
                    expected_range_up[i]
                } else {
                    expected_range_down[i]
                }
            );
            assert!(r.range_error_from_prediction_m <= c.range_bin_spacing_m() / 2.0);
            // These fixed scenarios satisfy even the plain half-velocity-bin bound.
            assert!(r.velocity_error_m_s <= c.velocity_bin_spacing_m_s() / 2.0);
            if v == 0.0 {
                assert_eq!(r.estimated_velocity_m_s, 0.0);
            } else {
                assert_eq!(r.estimated_velocity_m_s.signum(), v.signum());
            }
            let first_order_bias =
                direction.sign() * c.waveform.carrier_hz * v / c.slope_hz_per_s();
            assert!((r.predicted_range_bias_m - first_order_bias).abs() < 0.001);
            assert!(
                (r.measured_range_bias_m - r.predicted_range_bias_m).abs() <= r.range_tolerance_m
            );
        }
    }
}

#[test]
fn real_adc_and_complex_maps_are_repeatable_and_slopes_are_separate() {
    let c = RadarConfig::frozen_mvp();
    let t = target(347.2, 13.4);
    let a = capture_moving_cpi(&c, t, RampDirection::Up).unwrap();
    let b = capture_moving_cpi(&c, t, RampDirection::Up).unwrap();
    let down = capture_moving_cpi(&c, t, RampDirection::Down).unwrap();
    assert_eq!(a, b);
    assert_ne!(a.chirps[0], a.chirps[1]);
    assert_ne!(a.chirps[0], down.chirps[0]);
    assert_eq!(a.chirps.len(), 64);
    assert!(a
        .chirps
        .iter()
        .all(|chirp| chirp.len() == 2500 && chirp.iter().all(|x| x.is_finite() && x.abs() <= 0.8)));
    assert_eq!(a.chirp_start_times_s[0], 0.0);
    assert!((down.chirp_start_times_s[0] - 55e-6).abs() < 1e-15);
    let fft_a = range_fft_cpi(&a, &c, Window::Rectangular).unwrap();
    let fft_b = range_fft_cpi(&b, &c, Window::Rectangular).unwrap();
    assert_eq!(
        doppler_fft(&fft_a, Window::Rectangular).unwrap(),
        doppler_fft(&fft_b, Window::Rectangular).unwrap()
    );
    assert!(fft_a.spectra()[0]
        .coefficients
        .iter()
        .any(|x| x.im.abs() > 0.01));
    let mut interleaved = a.clone();
    interleaved.chirp_start_times_s[1] = 55e-6;
    assert!(range_fft_cpi(&interleaved, &c, Window::Rectangular).is_err());
    interleaved = a.clone();
    interleaved.chirps.extend(down.chirps);
    assert!(range_fft_cpi(&interleaved, &c, Window::Rectangular).is_err());
    let mut bad = a;
    bad.chirps[0][0] = f64::NAN;
    assert!(range_fft_cpi(&bad, &c, Window::Rectangular).is_err());
}

#[test]
fn hann_is_explicit_and_does_not_change_bin_spacing() {
    let c = RadarConfig::frozen_mvp();
    for v in [-25.0, 0.0, 25.0] {
        let r = validate_moving_range_doppler(
            &c,
            target(400.3, v),
            RampDirection::Up,
            Window::PeriodicHann,
            Window::PeriodicHann,
        )
        .unwrap();
        assert_eq!(r.dimensions, (64, 1251));
        assert!(r.velocity_error_m_s <= c.velocity_bin_spacing_m_s() / 2.0);
    }
    assert_eq!(Window::Rectangular.first_null_half_width_bins(), 1.0);
    assert_eq!(Window::PeriodicHann.first_null_half_width_bins(), 2.0);
    // Hann's broader main lobe must not be called <= 1 m/s resolution.
    assert!(Window::PeriodicHann.first_null_half_width_bins() * c.velocity_bin_spacing_m_s() > 1.0);
}
