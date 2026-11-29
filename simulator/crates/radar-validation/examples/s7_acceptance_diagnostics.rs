//! Acceptance-only observer: unchanged presets, model, FFTs and detector.
//! Writes raw CFAR evidence for independent numerical comparison; never retunes.
use radar_validation::{engine::SimulationEngine, presets::approved_suite};
use serde_json::json;
use std::{fs::File, io::BufWriter};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = std::env::args()
        .nth(1)
        .ok_or("provide an output JSON path outside the original evidence directory")?;
    let mut results = Vec::new();
    for case in approved_suite()? {
        let run = SimulationEngine.run(&case.request)?;
        if case.criteria.evaluate(run.metrics.as_ref())?.passed {
            continue;
        }
        let hits: Vec<_> = run
            .detection
            .cfar
            .hits
            .iter()
            .map(|h| {
                json!({"row": h.doppler_row, "bin": h.range_bin,
                "power": h.power, "threshold": h.threshold})
            })
            .collect();
        results.push(json!({
            "scenario_id":case.id, "minimum_power":case.request.detector.minimum_power,
            "raw_hits":hits, "detections":run.detection.detections,
            "metrics":run.metrics, "adc":run.adc_metadata
        }));
    }
    serde_json::to_writer_pretty(BufWriter::new(File::create(output)?), &results)?;
    Ok(())
}
