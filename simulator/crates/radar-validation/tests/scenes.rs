use radar_dsp::{
    doppler::{doppler_fft, range_fft_cpi},
    window::Window,
};
use radar_model::{
    adc::{capture_moving_cpi, capture_scene_cpi, SceneAcquisition},
    config::RadarConfig,
    noise::Awgn,
    quantization::AdcMode,
    scene::{RelativeAmplitude, Scene, SceneTarget},
    waveform::RampDirection,
};
use radar_validation::scene::{
    check_expected_peaks, s3_clipping_scenario, s3_scenarios, simulate_scene,
};

#[test]
fn scene_sum_matches_s2_and_individual_contributions_before_adc() {
    let c = RadarConfig::frozen_mvp();
    let scenario = s3_scenarios().unwrap().remove(0);
    for direction in [RampDirection::Up, RampDirection::Down] {
        let combined =
            capture_scene_cpi(&c, &scenario.scene, direction, SceneAcquisition::default()).unwrap();
        let mut contributions = Vec::new();
        for t in &scenario.scene.targets {
            let mut single = t.unit_amplitude_target();
            single.amplitude = t.amplitude.value();
            let s2 = capture_moving_cpi(&c, single, direction).unwrap();
            let s3 = capture_scene_cpi(
                &c,
                &Scene { targets: vec![*t] },
                direction,
                SceneAcquisition::default(),
            )
            .unwrap();
            assert_eq!(s2, s3.adc);
            contributions.push(s2);
        }
        for m in 0..64 {
            for n in 0..2500 {
                assert_eq!(
                    combined.adc.chirps[m][n],
                    contributions[0].chirps[m][n] + contributions[1].chirps[m][n]
                );
            }
        }
    }
}

#[test]
fn all_scene_scenarios_have_distinct_expected_peaks_on_both_slopes() {
    let c = RadarConfig::frozen_mvp();
    for scenario in s3_scenarios().unwrap() {
        for direction in [RampDirection::Up, RampDirection::Down] {
            let run = simulate_scene(
                &c,
                &scenario.scene,
                scenario.acquisition,
                direction,
                Window::PeriodicHann,
                Window::PeriodicHann,
            )
            .unwrap();
            assert_eq!(run.map.dimensions(), (64, 1251));
            assert_eq!(run.range_ffts.spectra().len(), 64);
            let checks = check_expected_peaks(&c, &run.map, &scenario.scene.targets)
                .unwrap_or_else(|e| panic!("{} {direction:?}: {e}", scenario.name));
            assert_eq!(checks.len(), 2);
            assert_ne!(
                (checks[0].range_bin, checks[0].signed_doppler_bin),
                (checks[1].range_bin, checks[1].signed_doppler_bin)
            );
            assert_eq!(run.capture.clipped_samples, 0);
            for (target, p) in scenario.scene.targets.iter().zip(&checks) {
                assert_eq!(
                    p.estimated_velocity_m_s.signum(),
                    target.radial_velocity_m_s.signum()
                );
                assert!(p.range_error_m <= c.range_bin_spacing_m());
                assert!(p.velocity_error_m_s <= c.velocity_bin_spacing_m_s());
                assert!(p.amplitude_fraction >= 0.25);
            }
            if scenario.name == "unequal-amplitude" {
                assert!(checks[0].peak_amplitude > checks[1].peak_amplitude);
            }
        }
    }
}

#[test]
fn expected_peak_checks_reject_missing_targets_and_ambiguous_gates() {
    let c = RadarConfig::frozen_mvp();
    let mut scenario = s3_scenarios().unwrap().remove(4);
    let expected = scenario.scene.targets.clone();
    scenario.scene.targets.remove(1);
    let run = simulate_scene(
        &c,
        &scenario.scene,
        scenario.acquisition,
        RampDirection::Up,
        Window::PeriodicHann,
        Window::PeriodicHann,
    )
    .unwrap();
    assert!(check_expected_peaks(&c, &run.map, &expected).is_err());
    assert!(check_expected_peaks(&c, &run.map, &[expected[0], expected[0]]).is_err());
    let empty = simulate_scene(
        &c,
        &Scene::default(),
        scenario.acquisition,
        RampDirection::Up,
        Window::PeriodicHann,
        Window::PeriodicHann,
    )
    .unwrap();
    assert!(check_expected_peaks(&c, &empty.map, &expected).is_err());
}

#[test]
fn seed_repeats_noisy_quantized_samples_codes_and_complex_detection_inputs() {
    let c = RadarConfig::frozen_mvp();
    let scenario = s3_scenarios().unwrap().remove(5);
    let run = || {
        simulate_scene(
            &c,
            &scenario.scene,
            scenario.acquisition,
            RampDirection::Up,
            Window::PeriodicHann,
            Window::PeriodicHann,
        )
        .unwrap()
    };
    let a = run();
    let b = run();
    assert_eq!(a.capture, b.capture);
    assert_eq!(a.range_ffts, b.range_ffts);
    assert_eq!(a.map, b.map);
    let mut changed = scenario.acquisition;
    changed.noise = Some(Awgn::new(0.1, 0x5eed2027).unwrap());
    assert_ne!(
        a.capture.adc,
        capture_scene_cpi(&c, &scenario.scene, RampDirection::Up, changed)
            .unwrap()
            .adc
    );
    let mut float = scenario.acquisition;
    float.adc_mode = AdcMode::IdealFloat;
    let reference = capture_scene_cpi(&c, &scenario.scene, RampDirection::Up, float).unwrap();
    let AdcMode::Quantized(q) = scenario.acquisition.adc_mode else {
        panic!("quantizer fixture")
    };
    for m in 0..64 {
        for n in 0..2500 {
            assert_eq!(
                a.capture.adc.chirps[m][n],
                a.capture.codes.as_ref().unwrap()[m][n] as f64 * q.step()
            );
            assert!(
                (a.capture.adc.chirps[m][n] - reference.adc.chirps[m][n]).abs()
                    <= q.step() / 2.0 + 1e-15
            );
        }
    }
}

#[test]
fn clipping_is_applied_after_coherent_sum_and_reported_deterministically() {
    let c = RadarConfig::frozen_mvp();
    let fixture = s3_clipping_scenario().unwrap();
    let scene = fixture.scene;
    let t = scene.targets[0];
    let acq = fixture.acquisition;
    let AdcMode::Quantized(q) = acq.adc_mode else {
        panic!("quantizer fixture")
    };
    let single =
        capture_scene_cpi(&c, &Scene { targets: vec![t] }, RampDirection::Up, acq).unwrap();
    assert_eq!(single.clipped_samples, 0);
    let clipped = capture_scene_cpi(&c, &scene, RampDirection::Up, acq).unwrap();
    let repeated = capture_scene_cpi(&c, &scene, RampDirection::Up, acq).unwrap();
    assert_eq!(clipped, repeated);
    let reference =
        capture_scene_cpi(&c, &scene, RampDirection::Up, SceneAcquisition::default()).unwrap();
    assert!(reference.peak_input_magnitude > 1.5);
    assert!(reference.adc.chirps.iter().flatten().any(|x| x.abs() > 1.0));
    assert!(clipped.clipped_samples > 0 && clipped.clipped_samples < 160_000);
    let expected = reference
        .adc
        .chirps
        .iter()
        .flatten()
        .filter(|&&x| x < q.lower_rail() || x > q.upper_rail())
        .count();
    assert_eq!(clipped.clipped_samples, expected);
    for (input, code) in reference
        .adc
        .chirps
        .iter()
        .flatten()
        .zip(clipped.codes.as_ref().unwrap().iter().flatten())
    {
        assert_eq!(q.quantize(*input).unwrap().code, *code);
    }
    assert!(clipped
        .codes
        .as_ref()
        .unwrap()
        .iter()
        .flatten()
        .any(|&x| x == q.min_code()));
    assert!(clipped
        .codes
        .as_ref()
        .unwrap()
        .iter()
        .flatten()
        .any(|&x| x == q.max_code()));
    let fft = range_fft_cpi(&clipped.adc, &c, Window::PeriodicHann).unwrap();
    assert_eq!(
        doppler_fft(&fft, Window::PeriodicHann)
            .unwrap()
            .dimensions(),
        (64, 1251)
    );
}

#[test]
fn empty_zero_noise_and_invalid_scene_handling() {
    let c = RadarConfig::frozen_mvp();
    let empty = capture_scene_cpi(
        &c,
        &Scene::default(),
        RampDirection::Up,
        SceneAcquisition::default(),
    )
    .unwrap();
    assert!(empty.adc.chirps.iter().flatten().all(|&x| x == 0.0));
    let scene = s3_scenarios().unwrap().remove(0).scene;
    let base =
        capture_scene_cpi(&c, &scene, RampDirection::Up, SceneAcquisition::default()).unwrap();
    let zero_noise = SceneAcquisition {
        noise: Some(Awgn::new(0.0, 5).unwrap()),
        adc_mode: AdcMode::IdealFloat,
    };
    assert_eq!(
        base.adc,
        capture_scene_cpi(&c, &scene, RampDirection::Up, zero_noise)
            .unwrap()
            .adc
    );
    let mut bad = scene.clone();
    bad.targets[0].radial_velocity_m_s = 26.0;
    assert!(capture_scene_cpi(&c, &bad, RampDirection::Up, SceneAcquisition::default()).is_err());
    bad = scene;
    bad.targets[0].reflection_phase_rad = f64::NAN;
    assert!(capture_scene_cpi(&c, &bad, RampDirection::Up, SceneAcquisition::default()).is_err());
    let huge = SceneTarget::new(100.0, 0.0, RelativeAmplitude::new(f64::MAX).unwrap());
    assert!(capture_scene_cpi(
        &c,
        &Scene {
            targets: vec![huge, huge]
        },
        RampDirection::Up,
        SceneAcquisition::default()
    )
    .is_err());
}
