//! Adapter into the existing schema 1 types; never reruns a simulation for export.
use radar_validation::{
    batch::{aggregate, BatchReport, RunOutcome, RunReport, RunSummary, Scenario},
    engine::SimulationResult,
};
use std::{fs::OpenOptions, io::Write, path::Path};

pub fn from_result(scenario: &Scenario, result: &SimulationResult) -> Result<BatchReport, String> {
    let validation = scenario
        .criteria
        .evaluate(result.metrics.as_ref())
        .map_err(|e| e.to_string())?;
    let (d, r) = result.range_doppler.dimensions();
    let runs = vec![RunReport {
        run_index: 0,
        scenario_id: scenario.id.clone(),
        noise_seed: result.effective_request.acquisition.noise.map(|n| n.seed()),
        outcome: RunOutcome::Completed {
            effective_request: Box::new(result.effective_request.clone()),
            criteria: scenario.criteria.clone(),
            summary: Box::new(RunSummary {
                adc: result.adc_metadata.clone(),
                range_doppler_dimensions: [d, r],
                cfar_evaluated_cells: result.detection.cfar.evaluated_cells,
                cfar_training_cells: result.detection.cfar.training_cells,
                cfar_threshold_multiplier: result.detection.cfar.threshold_multiplier,
                raw_cfar_hits: result.detection.cfar.hits.len(),
                detection_count: result.detection.detections.len(),
                detections: result.detection.detections.clone(),
                metrics: result.metrics.clone(),
            }),
            validation,
        },
    }];
    Ok(BatchReport {
        schema_version: 1,
        engine_version: env!("CARGO_PKG_VERSION").into(),
        batch_id: "desktop-single".into(),
        aggregate: aggregate(&runs),
        runs,
    })
}

/// Bounded MVP: explicit path, existing parent, exclusive creation, no overwrite.
pub fn export_new(path: &Path, json: &str) -> Result<(), String> {
    if path
        .extension()
        .is_none_or(|ext| !ext.eq_ignore_ascii_case("json"))
    {
        return Err("Choose a filename ending in .json.".into());
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| {
            format!(
                "Cannot create {}: {e}. Choose a new filename in an existing writable folder.",
                path.display()
            )
        })?;
    file.write_all(json.as_bytes())
        .and_then(|_| file.flush())
        .map_err(|e| {
            format!(
                "Export incomplete at {}: {e}. Remove the partial file before retrying.",
                path.display()
            )
        })
}
