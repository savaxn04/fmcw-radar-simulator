use radar_gui::{
    input::InputState,
    job::execute,
    scenario_file,
    units::{self, Quantity, Unit},
};
use std::collections::BTreeMap;

#[test]
fn switching_units_preserves_exact_si_and_run_request() {
    let mut input = InputState::load("s7-clean-single").unwrap();
    let before = input.scenario().unwrap();
    for (si, unit, allowed, text) in [
        (&mut input.carrier, Unit::Ghz, units::FREQUENCY, "24.125"),
        (&mut input.bandwidth, Unit::Mhz, units::FREQUENCY, "175"),
        (&mut input.ramp, Unit::Us, units::TIME, "50"),
        (&mut input.pri, Unit::Us, units::TIME, "110"),
        (
            &mut input.sample_rate,
            Unit::Msamples,
            units::SAMPLING,
            "50",
        ),
        (
            &mut input.targets[0].range,
            Unit::Metres,
            units::RANGE,
            "100",
        ),
    ] {
        let original = si.clone();
        let mut q = Quantity::new(si, unit);
        assert_eq!(q.text, text);
        for _ in 0..20 {
            for &next in allowed {
                q.switch(next, si).unwrap();
                assert_eq!(*si, original);
            }
        }
    }
    let mut q = Quantity::new(&input.targets[0].velocity, Unit::Mps);
    for &unit in units::VELOCITY {
        q.switch(unit, &input.targets[0].velocity).unwrap();
    }
    assert_eq!(input.scenario().unwrap(), before);
}

#[test]
fn comma_dot_edits_convert_to_si_and_invalid_values_block_run() {
    let mut input = InputState::load("s7-clean-single").unwrap();
    let mut q = Quantity::new(&input.targets[0].velocity, Unit::Kph);
    for (text, expected) in [("36,0", 10.0), ("-36.0", -10.0)] {
        q.edit(text.into(), &mut input.targets[0].velocity).unwrap();
        assert_eq!(
            input.scenario().unwrap().request.scene.targets[0].radial_velocity_m_s,
            expected
        );
    }
    for bad in ["", "NaN", "inf", "1,2.3", "1 000", "1e999"] {
        assert!(q.edit(bad.into(), &mut input.targets[0].velocity).is_err());
        assert!(input.scenario().is_err());
        assert!(q.switch(Unit::Mps, &input.targets[0].velocity).is_err());
    }
    q.edit("18".into(), &mut input.targets[0].velocity).unwrap();
    input.sigma = "0,1".into();
    input.noise_enabled = true;
    assert_eq!(
        input
            .scenario()
            .unwrap()
            .request
            .acquisition
            .noise
            .unwrap()
            .standard_deviation(),
        0.1
    );
}

#[test]
fn scenario_roundtrip_restores_configuration_and_identical_results() {
    let mut input = InputState::load("s7-quantized-noisy").unwrap();
    input.targets[0].range = "125,25".into();
    input.targets[0].velocity = "-5.5".into();
    input.targets[0].source.reflection_phase_rad = 0.375;
    input.seed = u64::MAX.to_string();
    input.bits = "12".into();
    input.full_scale = "3".into();
    input.sigma = "0,2".into();
    input.valid_start = "350".into();
    input.valid_end = "2480".into();
    input.pfa = "0,0001".into();
    input.training_range = "6".into();
    input.guard_range = "2".into();
    let units = BTreeMap::from([
        ("carrier".into(), Unit::Mhz),
        ("target-0-velocity".into(), Unit::Kph),
    ]);
    let encoded = scenario_file::encode(&input, &units).unwrap();
    let (restored, restored_units) = scenario_file::decode(&encoded).unwrap();
    assert_eq!(restored_units, units);
    assert_eq!(input.scenario().unwrap(), restored.scenario().unwrap());
    let before = execute(input.scenario().unwrap()).unwrap();
    let after = execute(restored.scenario().unwrap()).unwrap();
    assert_eq!(before.json, after.json);
    assert_eq!(before.result.range_doppler, after.result.range_doppler);
    assert!(scenario_file::decode(&before.json).is_err());
}

#[test]
fn scenario_rejects_unknown_version_drift_missing_fields_and_oversize() {
    let input = InputState::load("s7-clean-single").unwrap();
    let original: serde_json::Value =
        serde_json::from_str(&scenario_file::encode(&input, &BTreeMap::new()).unwrap()).unwrap();
    for mutation in 0..5 {
        let mut v = original.clone();
        match mutation {
            0 => v["version"] = 2.into(),
            1 => v["preset_snapshot"]["id"] = "changed".into(),
            2 => {
                v["fields"].as_object_mut().unwrap().remove("seed");
            }
            3 => v["unknown"] = true.into(),
            _ => v["numeric_units"] = "GHz".into(),
        }
        assert!(scenario_file::decode(&v.to_string()).is_err());
    }
    assert!(scenario_file::decode(&" ".repeat(1_048_577)).is_err());
}

#[test]
fn overlays_use_validator_apparent_truth_and_exact_associations() {
    for id in ["s7-low-snr", "s7-negative-velocity"] {
        let run = execute(InputState::load(id).unwrap().scenario().unwrap()).unwrap();
        let expected = radar_validation::detection::scene_truth(
            &run.result.effective_request.radar,
            &run.result.range_doppler,
            &run.result.effective_request.scene,
        )
        .unwrap();
        let m = run.result.metrics.as_ref().unwrap();
        let p = &run.plots;
        assert_eq!(p.matched_truth.len(), m.true_positives);
        assert_eq!(p.missed_truth.len(), m.false_negatives);
        assert_eq!(p.false_detections.len(), m.false_positives);
        assert_eq!(p.matched_detections.len(), m.true_positives);
        for (n, t) in expected.iter().enumerate() {
            assert_eq!(p.truth_markers[n].x, t.apparent_range_m);
            assert_eq!(p.truth_markers[n].y, t.velocity_m_s);
        }
        for (pair, a) in p.associations.iter().zip(&m.matches) {
            assert_eq!(pair[0], p.truth_markers[a.truth_index]);
            assert_eq!(pair[1], p.map_markers[a.detection_index]);
        }
        if id == "s7-low-snr" {
            assert!(m.true_positives > 0 && m.false_positives > 0 && m.false_negatives > 0);
        }
        if id == "s7-negative-velocity" {
            assert_ne!(
                p.truth_markers[0].x,
                run.result.effective_request.scene.targets[0].range_m
            );
        }
    }
}
