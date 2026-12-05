#[path = "support/extraction_controls.rs"]
mod controls;
use radar_dsp::detection::detect_power;
use radar_validation::{
    detection::{associate, scene_truth},
    engine::SimulationEngine,
    presets::approved_suite,
};

#[test]
fn fixed_adjacent_scenarios_are_recovered_without_changing_requests() {
    for c in approved_suite()
        .unwrap()
        .into_iter()
        .filter(|c| c.id.contains("adjacent"))
    {
        let run = SimulationEngine.run(&c.request).unwrap();
        let m = run.metrics.unwrap();
        assert_eq!(
            (m.true_positives, m.false_positives, m.false_negatives),
            (2, 0, 0),
            "{}",
            c.id
        );
        assert!(c.criteria.evaluate(Some(&m)).unwrap().passed);
    }
}

#[test]
fn independent_phases_singles_weak_targets_and_noise_do_not_add_false_positives() {
    for (id, q) in controls::controls() {
        let result = SimulationEngine.run(&q);
        if id.starts_with("wrap-") {
            assert_eq!(
                result.unwrap_err().to_string(),
                "velocity outside configured physical envelope"
            );
            continue;
        }
        let run = result.unwrap();
        let after = run.metrics.as_ref().unwrap();
        let power: Vec<Vec<f64>> = run
            .range_doppler
            .coefficients
            .iter()
            .map(|r| r.iter().map(|c| c.norm_sqr()).collect())
            .collect();
        let old = detect_power(&run.range_doppler, &power, q.detector, 1).unwrap();
        let truth = scene_truth(&q.radar, &run.range_doppler, &q.scene).unwrap();
        let before = associate(&truth, &old.detections, q.association_gates).unwrap();
        assert!(
            after.false_positives <= before.false_positives,
            "{id}: {before:?} -> {after:?}"
        );
        assert!(
            after.true_positives >= before.true_positives,
            "{id}: {before:?} -> {after:?}"
        );
        if id == "third-near-pair" {
            assert!(
                before.matches.iter().any(|p| p.truth_index == 2),
                "third must be previously detected: {before:?}"
            );
            assert!(
                after.matches.iter().any(|p| p.truth_index == 2),
                "third detection was lost: {after:?}"
            );
        } else if !id.starts_with("noise-") {
            assert_eq!(after.false_negatives, 0, "{id}: {after:?}");
            assert_eq!(after.false_positives, 0, "{id}: {after:?}");
        } else {
            // Paired control locks the unchanged noise-dominated behavior, not Pd.
            assert_eq!(&before, after, "{id}");
        }
    }
}
