use radar_dsp::{
    cfar::{ca_cfar, ratio_survival, threshold_multiplier},
    doppler::{doppler_fft, range_fft_cpi},
    integration::{integrate, Integration},
    range::range_fft,
    window::Window,
};
use radar_model::{
    adc::capture_moving_cpi, config::RadarConfig, finite, motion::MovingBeatSignal,
    target::MovingTarget, waveform::RampDirection,
};

fn target(range_m: f64, v: f64) -> MovingTarget {
    MovingTarget {
        range_m,
        radial_velocity_m_s: v,
        amplitude: 0.7,
        reflection_phase_rad: 0.2,
    }
}

#[test]
fn approved_contract_and_crop_bounds() {
    let c = RadarConfig::approved_s7();
    c.validate().unwrap();
    assert_eq!(c.waveform.bandwidth_hz, 175e6);
    assert_eq!(
        c.waveform.carrier_hz - c.waveform.bandwidth_hz / 2.0,
        24.0375e9
    );
    assert_eq!(
        c.waveform.carrier_hz + c.waveform.bandwidth_hz / 2.0,
        24.2125e9
    );
    assert_eq!(c.acquisition.samples_per_ramp, 2500);
    assert_eq!(c.valid_indices(), 340..2490);
    assert_eq!(c.valid_samples(), 2150);
    assert!((c.range_bin_spacing_m() - 0.9959882325581395).abs() < 1e-12);
    assert!(340.0 / c.acquisition.sample_rate_hz > target(1000.0, 0.0).round_trip_delay_at(0.0));
    for interval in [[0, 0], [2490, 2501], [400, 300], [0, 1]] {
        let mut bad = c;
        bad.acquisition.valid_range = Some(interval);
        assert!(bad.validate().is_err());
    }
    assert!(range_fft(&vec![0.0; 2500], &c).is_err());
}

#[test]
fn piecewise_phase_matches_independent_midpoint_quadrature_across_boundaries() {
    let c = RadarConfig::approved_s7();
    // Independent frequency oracle: explicit linear interpolation of knots.
    let knots = [
        (0.0, 24.0375e9),
        (50e-6, 24.2125e9),
        (55e-6, 24.2125e9),
        (105e-6, 24.0375e9),
        (110e-6, 24.0375e9),
    ];
    let oracle = |t: f64| {
        let u = t.rem_euclid(110e-6);
        let pair = knots
            .windows(2)
            .find(|p| u >= p[0].0 && u < p[1].0)
            .unwrap();
        pair[0].1 + (pair[1].1 - pair[0].1) * (u - pair[0].0) / (pair[1].0 - pair[0].0)
    };
    for t in [
        -1e-6, 0.0, 1e-6, 4e-6, 6e-6, 50e-6, 52e-6, 55e-6, 56e-6, 60e-6, 106e-6, 111e-6, 7e-3,
    ] {
        let delay = 6.671281904e-6;
        let n = 20000;
        let dt = delay / n as f64;
        let integral = (0..n)
            .map(|j| oracle(t - delay + (j as f64 + 0.5) * dt) * dt)
            .sum::<f64>();
        assert!(
            (finite::phase_difference_cycles(&c, t, delay) - integral).abs() < 2e-6,
            "t={t}"
        );
    }
    // Multiple complete periods must integrate the center frequency exactly.
    assert!(
        (finite::phase_difference_cycles(&c, 0.0003, 0.00022) - 24.125e9 * 0.00022).abs() < 1e-6
    );
}

#[test]
fn finite_matches_same_ramp_only_after_delay_and_correct_derivative() {
    let c = RadarConfig::approved_s7();
    for direction in [RampDirection::Up, RampDirection::Down] {
        for v in [-25.0, 0.0, 25.0] {
            let t = target(900.0, v);
            let s = MovingBeatSignal::new(&c, t, direction).unwrap();
            let mut legacy = c;
            legacy.finite_triangular = false;
            let old = MovingBeatSignal::new(&legacy, t, direction).unwrap();
            for m in [0, 17, 63] {
                for u in [6.8e-6, 20e-6, 49.78e-6] {
                    assert!(
                        (s.phase_cycles_at(m, u).unwrap() - old.phase_cycles_at(m, u).unwrap())
                            .abs()
                            < 1e-7
                    );
                }
            }
            assert!(
                (s.phase_cycles_at(0, 0.0).unwrap() - old.phase_cycles_at(0, 0.0).unwrap()).abs()
                    > 1.0
            );
            for u in [1e-6, 4e-6, 20e-6] {
                let h = 1e-9;
                let derivative = (s.phase_cycles_at(0, u + h).unwrap()
                    - s.phase_cycles_at(0, u - h).unwrap())
                    / (2.0 * h);
                assert!((derivative - s.beat_frequency_hz_at(0, u).unwrap()).abs() < 0.1);
            }
        }
    }
}

#[test]
fn discarded_samples_never_reach_fft_and_crop_keeps_physical_phase() {
    let c = RadarConfig::approved_s7();
    let mut adc = capture_moving_cpi(&c, target(1000.0, 0.0), RampDirection::Up).unwrap();
    let a = range_fft_cpi(&adc, &c, Window::PeriodicHann).unwrap();
    for row in &mut adc.chirps {
        row[..340].fill(f64::NAN);
        row[2490..].fill(f64::NAN);
    }
    let b = range_fft_cpi(&adc, &c, Window::PeriodicHann).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.spectra()[0].coefficients.len(), 1076);
    let raw = capture_moving_cpi(&c, target(1000.0, 0.0), RampDirection::Up).unwrap();
    let signal = MovingBeatSignal::new(&c, target(1000.0, 0.0), RampDirection::Up).unwrap();
    assert_eq!(
        raw.chirps[17][340],
        signal.sample_at(17, 340.0 / 50e6).unwrap()
    );
    assert!((raw.chirp_start_times_s[17] - 17.0 * 110e-6).abs() < 1e-15);
}

#[test]
fn approved_range_velocity_both_slopes_and_extremes() {
    let c = RadarConfig::approved_s7();
    for direction in [RampDirection::Up, RampDirection::Down] {
        for (r, v) in [
            (10.0, 0.0),
            (1000.0, 0.0),
            (347.2, 13.4),
            (347.2, -13.4),
            (500.0, 25.0),
            (500.0, -25.0),
        ] {
            let out = radar_validation::moving::validate_moving_range_doppler(
                &c,
                target(r, v),
                direction,
                Window::PeriodicHann,
                Window::PeriodicHann,
            )
            .unwrap();
            assert_eq!(out.dimensions, (64, 1076));
        }
    }
}

#[test]
fn coherent_phase_cancellation_noncoherent_power_and_invalid_grids() {
    let c = RadarConfig::approved_s7();
    let adc = capture_moving_cpi(&c, target(100.0, 0.0), RampDirection::Up).unwrap();
    let a = doppler_fft(
        &range_fft_cpi(&adc, &c, Window::PeriodicHann).unwrap(),
        Window::PeriodicHann,
    )
    .unwrap();
    let mut b = a.clone();
    for z in b.coefficients.iter_mut().flatten() {
        *z = -*z;
    }
    let pair = [a.clone(), b];
    let coherent = integrate(&pair, Integration::Coherent).unwrap();
    assert!(coherent.iter().flatten().all(|p| *p == 0.0));
    assert_eq!(
        integrate(&pair, Integration::Noncoherent).unwrap(),
        integrate(&[a.clone()], Integration::Baseline).unwrap()
    );
    assert_eq!(
        integrate(&[a.clone(), a.clone()], Integration::Coherent).unwrap(),
        integrate(&[a.clone()], Integration::Baseline).unwrap()
    );
    let mut bad = a.clone();
    bad.range_axis_m[0] = 1.0;
    assert!(integrate(&[a, bad], Integration::Noncoherent).is_err());
    assert!(integrate(&[], Integration::Coherent).is_err());
}

#[test]
fn multilook_cfar_threshold_and_edges() {
    let one = threshold_multiplier(144, 1, 1e-5).unwrap();
    let four = threshold_multiplier(144, 4, 1e-5).unwrap();
    assert!(four < one);
    assert!((ratio_survival(four, 144, 4) - 1e-5).abs() < 1e-15);
    assert!((ratio_survival(one, 144, 1) - (1.0 + one / 144.0).powf(-144.0)).abs() < 1e-15);
    assert!(threshold_multiplier(144, 0, 1e-5).is_err());
    let cfg = radar_validation::detection::s4_cfar_config();
    let mut p = vec![vec![1.0; 40]; 32];
    p[0][1] = 1e8;
    p[0][20] = 1e4;
    p[0][21] = 1e3;
    let out = ca_cfar(&p, 1..39, cfg).unwrap();
    assert!(!out.hits.iter().any(|h| h.range_bin == 1));
    assert!(out
        .hits
        .iter()
        .any(|h| h.range_bin == 20 && h.doppler_row == 0));
    assert!(out
        .hits
        .iter()
        .any(|h| h.range_bin == 21 && h.doppler_row == 0));
}

#[test]
fn independent_noise_looks_obey_coherent_variance_and_noncoherent_mean() {
    use radar_model::noise::Awgn;
    let c = RadarConfig::approved_s7();
    let adc = capture_moving_cpi(&c, target(100.0, 0.0), RampDirection::Up).unwrap();
    let template = doppler_fft(
        &range_fft_cpi(&adc, &c, Window::Rectangular).unwrap(),
        Window::Rectangular,
    )
    .unwrap();
    let maps: Vec<_> = (0..4)
        .map(|i| {
            let mut m = template.clone();
            let mut rng = Awgn::new(1.0, 0x42420000 + i)
                .unwrap()
                .generator(RampDirection::Up);
            for z in m.coefficients.iter_mut().flatten() {
                z.re = rng.sample().unwrap();
                z.im = rng.sample().unwrap();
            }
            m
        })
        .collect();
    let mean = |mode| {
        let p = integrate(&maps, mode).unwrap();
        p.iter().flatten().sum::<f64>() / (p.len() * p[0].len()) as f64
    };
    let baseline = mean(Integration::Baseline);
    let coherent = mean(Integration::Coherent);
    let noncoherent = mean(Integration::Noncoherent);
    assert!((coherent / baseline - 0.25).abs() < 0.01);
    assert!((noncoherent / baseline - 1.0).abs() < 0.02);
}

#[test]
fn multilook_threshold_matches_iid_gamma_noise_sanity() {
    use radar_dsp::cfar::{ca_cfar_looks, CaCfarConfig};
    use radar_model::noise::Awgn;
    let mut rng = Awgn::new(1.0, 0x47414d4d41)
        .unwrap()
        .generator(RampDirection::Up);
    let p: Vec<Vec<_>> = (0..100)
        .map(|_| {
            (0..200)
                .map(|_| {
                    (0..4)
                        .map(|_| {
                            let re = rng.sample().unwrap();
                            let im = rng.sample().unwrap();
                            (re * re + im * im) / 8.0
                        })
                        .sum::<f64>()
                })
                .collect()
        })
        .collect();
    let out = ca_cfar_looks(
        &p,
        0..200,
        CaCfarConfig {
            training_range: 2,
            training_doppler: 2,
            guard_range: 1,
            guard_doppler: 1,
            pfa: 0.01,
        },
        4,
    )
    .unwrap();
    let fraction = out.hits.len() as f64 / out.evaluated_cells as f64;
    assert!((0.006..0.015).contains(&fraction), "{fraction}");
}

#[test]
fn approved_metadata_and_empty_policy_are_explicit() {
    let case = radar_validation::presets::built_in_scenario("s7-empty").unwrap();
    let r = radar_validation::engine::SimulationEngine
        .run(&case.request)
        .unwrap();
    assert_eq!(r.adc_metadata.raw_samples_per_ramp, 2500);
    assert_eq!(r.adc_metadata.valid_samples_per_ramp, 2150);
    assert_eq!(r.adc_metadata.total_samples, 160000);
    assert_eq!(r.adc_metadata.physical_ramps_per_frame, 128);
    assert_eq!(r.range_doppler.dimensions(), (64, 1076));
    assert!(case.criteria.evaluate(r.metrics.as_ref()).unwrap().passed);
    let mut invalid = RadarConfig::approved_s7();
    invalid.acquisition.valid_range = Some([0, 2150]);
    assert!(invalid.validate().is_err());
}

#[test]
fn integration_trials_are_deterministic_and_use_the_same_noise_ensemble() {
    let request = radar_validation::experiments::experiment_request().unwrap();
    let first =
        radar_validation::experiments::integration_trial(&request, -35.0, 0, false).unwrap();
    let second =
        radar_validation::experiments::integration_trial(&request, -35.0, 0, false).unwrap();
    assert_eq!(
        serde_json::to_value(&first).unwrap(),
        serde_json::to_value(&second).unwrap()
    );
    assert_eq!(first[0].seeds, first[1].seeds[..1]);
    assert_eq!(first[1].seeds, first[2].seeds);
    assert_eq!(first[0].accumulated_valid_samples, 64 * 2150);
    assert_eq!(first[1].accumulated_valid_samples, 4 * 64 * 2150);
}
