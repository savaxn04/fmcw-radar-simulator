//! Bounded paired comparison: identical sampled maps, old NMS versus new extraction.
#[path = "../tests/support/extraction_controls.rs"]
mod controls;
use radar_dsp::detection::{detect, detect_power};
use radar_validation::{
    detection::{associate, scene_truth},
    presets::approved_suite,
    scene::simulate_scene,
};
use serde_json::json;
use std::{fs, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .ok_or("provide NEW audit JSON path")?;
    let originals = approved_suite()?;
    let cases = originals
        .iter()
        .map(|c| (c.id.clone(), c.request.clone()))
        .chain(controls::controls());
    let mut rows = Vec::new();
    for (id, q) in cases {
        let start = Instant::now();
        let simulated = simulate_scene(
            &q.radar,
            &q.scene,
            q.acquisition,
            q.direction,
            q.range_window,
            q.doppler_window,
        );
        let simulated = match simulated {
            Ok(value) => value,
            Err(error) if id.starts_with("wrap-") => {
                // The physical scene envelope is ±25 m/s, inside the FFT wrap.
                // Keep these negative controls; DSP wrap is covered independently.
                rows.push(
                    json!({"id":id,"request":q,"expected_input_rejection":error.to_string()}),
                );
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let synthesis_seconds = start.elapsed().as_secs_f64();
        let map = &simulated.map;
        let power: Vec<Vec<f64>> = map
            .coefficients
            .iter()
            .map(|row| row.iter().map(|x| x.norm_sqr()).collect())
            .collect();
        let start = Instant::now();
        let before = detect_power(map, &power, q.detector, 1)?;
        let before_seconds = start.elapsed().as_secs_f64();
        let start = Instant::now();
        let after = detect(map, q.detector)?;
        let after_seconds = start.elapsed().as_secs_f64();
        let truth = scene_truth(&q.radar, map, &q.scene)?;
        let bm = associate(&truth, &before.detections, q.association_gates)?;
        let am = associate(&truth, &after.detections, q.association_gates)?;
        let cuts = if id.contains("adjacent") {
            Some(
                json!({"power":map.coefficients.iter().map(|row|row[245..257].iter().map(|c|c.norm_sqr()).collect::<Vec<_>>()).collect::<Vec<_>>(),"range_axis_m":&map.range_axis_m[245..257],"velocity_axis_m_s":map.velocity_axis_m_s}),
            )
        } else {
            None
        };
        println!(
            "{id}: {}/{}/{} -> {}/{}/{}",
            bm.true_positives,
            bm.false_positives,
            bm.false_negatives,
            am.true_positives,
            am.false_positives,
            am.false_negatives
        );
        rows.push(json!({"id":id,"request":q,"truth":truth,"before":bm,"after":am,"before_detections":before.detections,"after_detections":after.detections,"synthesis_seconds":synthesis_seconds,"before_detection_seconds":before_seconds,"after_detection_seconds":after_seconds,"cuts":cuts}));
    }
    fs::write(
        path,
        serde_json::to_string_pretty(&json!({"algorithm":"hann-two-component-v1","rows":rows}))?,
    )?;
    Ok(())
}
