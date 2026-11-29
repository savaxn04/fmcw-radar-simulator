//! GUI-independent single-run entry point. Reuses the S1–S4 model and DSP.
use crate::{
    detection::{associate, scene_truth, AssociationGates, DetectionMetrics, TargetTruth},
    scene::simulate_scene,
};
use radar_dsp::{
    detection::{detect, DetectionRun, DetectorConfig},
    doppler::{RangeDopplerMap, RangeFftCpi},
    window::Window,
};
use radar_model::{
    adc::{SceneAcquisition, SceneCapture},
    config::RadarConfig,
    scene::Scene,
    waveform::RampDirection,
    ModelError,
};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct OutputSelection {
    pub retain_adc_samples: bool,
    pub retain_range_ffts: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "source", content = "targets", rename_all = "snake_case")]
pub enum GroundTruth {
    /// Derive expected apparent/geometric range from the simulated physical scene.
    Scene,
    /// Supplied values must use S4's window-centroid epoch and apparent-range convention.
    Explicit(Vec<TargetTruth>),
}

/// Versioned public orchestration boundary. No global state, filesystem or GUI.
/// Noise seed is stored once, in acquisition.noise; None means no random samples.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SimulationRequest {
    pub radar: RadarConfig,
    pub scene: Scene,
    pub acquisition: SceneAcquisition,
    pub direction: RampDirection,
    pub range_window: Window,
    pub doppler_window: Window,
    pub detector: DetectorConfig,
    pub ground_truth: Option<GroundTruth>,
    pub association_gates: AssociationGates,
    pub outputs: OutputSelection,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AdcMetadata {
    pub raw_samples_per_ramp: usize,
    pub valid_samples_per_ramp: usize,
    pub valid_start_index: usize,
    pub valid_end_exclusive: usize,
    pub first_valid_fast_time_s: f64,
    pub physical_ramps_per_frame: usize,
    pub real_channels: usize,
    pub same_slope_chirps: usize,
    pub samples_per_chirp: usize,
    pub total_samples: usize,
    pub sample_rate_hz: f64,
    pub same_slope_pri_s: f64,
    pub clipped_samples: usize,
    pub peak_input_magnitude: f64,
    /// Codes were generated; access requires outputs.retain_adc_samples.
    pub quantized_codes_generated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SimulationResult {
    pub effective_request: SimulationRequest,
    pub adc_metadata: AdcMetadata,
    pub adc_capture: Option<SceneCapture>,
    pub range_ffts: Option<RangeFftCpi>,
    pub range_doppler: RangeDopplerMap,
    pub detection: DetectionRun,
    pub metrics: Option<DetectionMetrics>,
}

/// Stateless, synchronous baseline. Callers may choose their own worker/thread.
#[derive(Debug, Default, Clone, Copy)]
pub struct SimulationEngine;

impl SimulationEngine {
    pub fn run(&self, request: &SimulationRequest) -> Result<SimulationResult, ModelError> {
        // Validate association inputs before expensive synthesis, even if truth is absent.
        let provided = match &request.ground_truth {
            Some(GroundTruth::Explicit(t)) => t.as_slice(),
            _ => &[],
        };
        associate(provided, &[], request.association_gates)?;
        let run = simulate_scene(
            &request.radar,
            &request.scene,
            request.acquisition,
            request.direction,
            request.range_window,
            request.doppler_window,
        )?;
        let detection = detect(&run.map, request.detector)?;
        let truth = match &request.ground_truth {
            None => None,
            Some(GroundTruth::Scene) => {
                Some(scene_truth(&request.radar, &run.map, &request.scene)?)
            }
            Some(GroundTruth::Explicit(t)) => Some(t.clone()),
        };
        let metrics = truth
            .as_ref()
            .map(|t| associate(t, &detection.detections, request.association_gates))
            .transpose()?;
        if let Some(m) = &metrics {
            crate::criteria::validate_metrics(m)?;
        }
        let adc_metadata = AdcMetadata {
            raw_samples_per_ramp: request.radar.acquisition.samples_per_ramp,
            valid_samples_per_ramp: request.radar.valid_samples(),
            valid_start_index: request.radar.valid_indices().start,
            valid_end_exclusive: request.radar.valid_indices().end,
            first_valid_fast_time_s: request.radar.valid_indices().start as f64
                / request.radar.acquisition.sample_rate_hz,
            physical_ramps_per_frame: 2 * request.radar.waveform.same_slope_chirps,
            real_channels: 1,
            same_slope_chirps: run.capture.adc.chirps.len(),
            samples_per_chirp: request.radar.acquisition.samples_per_ramp,
            total_samples: run.capture.adc.chirps.iter().map(Vec::len).sum(),
            sample_rate_hz: run.capture.adc.sample_rate_hz,
            same_slope_pri_s: run.capture.adc.same_slope_pri_s,
            clipped_samples: run.capture.clipped_samples,
            peak_input_magnitude: run.capture.peak_input_magnitude,
            quantized_codes_generated: run.capture.codes.is_some(),
        };
        Ok(SimulationResult {
            effective_request: request.clone(),
            adc_metadata,
            adc_capture: request.outputs.retain_adc_samples.then_some(run.capture),
            range_ffts: request.outputs.retain_range_ffts.then_some(run.range_ffts),
            range_doppler: run.map,
            detection,
            metrics,
        })
    }
}
