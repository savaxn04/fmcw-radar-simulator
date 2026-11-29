//! Sequential, ordered batches. One large simulation is retained at a time.
use crate::{
    criteria::{ValidationCriteria, ValidationOutcome},
    detection::DetectionMetrics,
    engine::{AdcMetadata, OutputSelection, SimulationEngine, SimulationRequest},
};
use radar_dsp::detection::Detection;
use radar_model::{noise::Awgn, ModelError};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Scenario {
    pub id: String,
    pub request: SimulationRequest,
    pub criteria: ValidationCriteria,
}
impl Scenario {
    /// Explicit seed replacement; noise must be configured (sigma may be zero).
    pub fn with_noise_seed(&self, seed: u64) -> Result<Self, ModelError> {
        let noise = self
            .request
            .acquisition
            .noise
            .ok_or(ModelError("seed override requires a noise configuration"))?;
        let mut result = self.clone();
        result.request.acquisition.noise = Some(Awgn::new(noise.standard_deviation(), seed)?);
        Ok(result)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunSummary {
    pub adc: AdcMetadata,
    /// [Doppler rows, positive range bins].
    pub range_doppler_dimensions: [usize; 2],
    pub cfar_evaluated_cells: usize,
    pub cfar_training_cells: usize,
    pub cfar_threshold_multiplier: f64,
    pub raw_cfar_hits: usize,
    pub detection_count: usize,
    pub detections: Vec<Detection>,
    pub metrics: Option<DetectionMetrics>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RunOutcome {
    Completed {
        effective_request: Box<SimulationRequest>,
        criteria: ValidationCriteria,
        summary: Box<RunSummary>,
        validation: ValidationOutcome,
    },
    /// No effective configuration exists for a rejected run. Invalid floating
    /// inputs are not serialized as misleading JSON null configuration values.
    ExecutionFailed { error: String },
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunReport {
    pub run_index: usize,
    pub scenario_id: String,
    pub noise_seed: Option<u64>,
    #[serde(flatten)]
    pub outcome: RunOutcome,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct AggregateMetrics {
    pub run_count: usize,
    pub completed_runs: usize,
    pub execution_failed_runs: usize,
    pub metric_runs: usize,
    pub passed_runs: usize,
    /// Includes execution errors and failed validation criteria.
    pub failed_runs: usize,
    pub true_positives: usize,
    pub false_positives: usize,
    pub false_negatives: usize,
    pub precision: Option<f64>,
    pub recall: Option<f64>,
    pub matched_error_count: usize,
    pub mean_absolute_range_error_m: Option<f64>,
    pub max_absolute_range_error_m: Option<f64>,
    pub mean_absolute_geometric_range_error_m: Option<f64>,
    pub max_absolute_geometric_range_error_m: Option<f64>,
    pub mean_absolute_velocity_error_m_s: Option<f64>,
    pub max_absolute_velocity_error_m_s: Option<f64>,
}

/// Micro-averaged TP/FP/FN; errors weighted by matched targets, never run means.
/// Execution failures and runs without truth are excluded from detection metrics
/// and counted separately, rather than inventing TP/FN for an unexecuted frame.
pub fn aggregate(runs: &[RunReport]) -> AggregateMetrics {
    let mut result = AggregateMetrics {
        run_count: runs.len(),
        ..AggregateMetrics::default()
    };
    fn add_error(mean: &mut Option<f64>, max: &mut Option<f64>, value: f64, n: usize) {
        let old = mean.unwrap_or(0.0);
        *mean = Some(old + (value - old) / n as f64);
        *max = Some(max.unwrap_or(0.0).max(value));
    }
    for run in runs {
        match &run.outcome {
            RunOutcome::ExecutionFailed { .. } => result.execution_failed_runs += 1,
            RunOutcome::Completed {
                summary,
                validation,
                ..
            } => {
                result.completed_runs += 1;
                result.passed_runs += usize::from(validation.passed);
                if let Some(m) = &summary.metrics {
                    result.metric_runs += 1;
                    result.true_positives += m.true_positives;
                    result.false_positives += m.false_positives;
                    result.false_negatives += m.false_negatives;
                    for pair in &m.matches {
                        result.matched_error_count += 1;
                        add_error(
                            &mut result.mean_absolute_range_error_m,
                            &mut result.max_absolute_range_error_m,
                            pair.apparent_range_error_m.abs(),
                            result.matched_error_count,
                        );
                        add_error(
                            &mut result.mean_absolute_geometric_range_error_m,
                            &mut result.max_absolute_geometric_range_error_m,
                            pair.geometric_range_error_m.abs(),
                            result.matched_error_count,
                        );
                        add_error(
                            &mut result.mean_absolute_velocity_error_m_s,
                            &mut result.max_absolute_velocity_error_m_s,
                            pair.velocity_error_m_s.abs(),
                            result.matched_error_count,
                        );
                    }
                }
            }
        }
    }
    result.failed_runs = result.run_count - result.passed_runs;
    let predicted = result.true_positives + result.false_positives;
    let truth = result.true_positives + result.false_negatives;
    result.precision = (predicted > 0).then(|| result.true_positives as f64 / predicted as f64);
    result.recall = (truth > 0).then(|| result.true_positives as f64 / truth as f64);
    result
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BatchReport {
    pub schema_version: u32,
    pub engine_version: String,
    pub batch_id: String,
    pub runs: Vec<RunReport>,
    pub aggregate: AggregateMetrics,
}
impl BatchReport {
    /// Compact summaries/configuration/detections, not ADC arrays or FFT matrices.
    /// Stable field order; no wall-clock timestamps/timing in deterministic output.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

pub fn run_batch(batch_id: &str, scenarios: &[Scenario]) -> Result<BatchReport, ModelError> {
    if batch_id.trim().is_empty() || scenarios.is_empty() {
        return Err(ModelError(
            "batch requires a name and at least one scenario",
        ));
    }
    let mut runs = Vec::with_capacity(scenarios.len());
    for (run_index, scenario) in scenarios.iter().enumerate() {
        let execute = || -> Result<RunOutcome, ModelError> {
            if scenario.id.trim().is_empty() {
                return Err(ModelError("scenario identifier must not be empty"));
            }
            scenario.criteria.validate()?;
            let mut request = scenario.request.clone();
            // Batch reports retain summaries only. Selection changes retention,
            // never synthesis/DSP/metrics; record this effective configuration.
            request.outputs = OutputSelection::default();
            let run = SimulationEngine.run(&request)?;
            let validation = scenario.criteria.evaluate(run.metrics.as_ref())?;
            let (d, r) = run.range_doppler.dimensions();
            let summary = RunSummary {
                adc: run.adc_metadata,
                range_doppler_dimensions: [d, r],
                cfar_evaluated_cells: run.detection.cfar.evaluated_cells,
                cfar_training_cells: run.detection.cfar.training_cells,
                cfar_threshold_multiplier: run.detection.cfar.threshold_multiplier,
                raw_cfar_hits: run.detection.cfar.hits.len(),
                detection_count: run.detection.detections.len(),
                detections: run.detection.detections,
                metrics: run.metrics,
            };
            Ok(RunOutcome::Completed {
                effective_request: Box::new(run.effective_request),
                criteria: scenario.criteria.clone(),
                summary: Box::new(summary),
                validation,
            })
        };
        runs.push(RunReport {
            run_index,
            scenario_id: scenario.id.clone(),
            noise_seed: scenario.request.acquisition.noise.map(|n| n.seed()),
            outcome: execute().unwrap_or_else(|e| RunOutcome::ExecutionFailed {
                error: e.to_string(),
            }),
        });
    }
    Ok(BatchReport {
        schema_version: 1,
        engine_version: env!("CARGO_PKG_VERSION").into(),
        batch_id: batch_id.into(),
        aggregate: aggregate(&runs),
        runs,
    })
}
