//! Reproducible headless experiments; no plotting or filesystem dependencies.
use crate::{
    detection::{associate, scene_truth, DetectionMetrics},
    engine::{SimulationEngine, SimulationRequest},
    presets,
};
use radar_dsp::{
    detection::detect_power,
    integration::{integrate, Integration},
};
use radar_model::{noise::Awgn, ModelError};
use serde::Serialize;

pub const LOOKS: usize = 4;
pub const TRIALS: usize = 32;
pub const SNRS_DB: [f64; 8] = [-55.0, -50.0, -45.0, -40.0, -35.0, -30.0, -25.0, -20.0];

#[derive(Debug, Serialize)]
pub struct Trial {
    pub snr_db: f64,
    pub noise_only: bool,
    pub trial: usize,
    pub seeds: Vec<u64>,
    pub mode: Integration,
    pub accumulated_cpis: usize,
    pub accumulated_valid_samples: usize,
    pub cfar_looks: usize,
    pub cfar_alpha: f64,
    pub evaluated_cells: usize,
    pub raw_cfar_hits: usize,
    pub metrics: DetectionMetrics,
    pub truth_cell_power: Option<f64>,
    pub mean_map_power: f64,
}

/// Four replayed, perfectly phase-aligned CPIs with independent sample noise.
/// These are repeated measurements of the SAME time interval, NOT consecutive
/// moving-target frames. No hidden truth-based phase/range registration is used.
pub fn integration_trial(
    base: &SimulationRequest,
    snr_db: f64,
    trial: usize,
    noise_only: bool,
) -> Result<Vec<Trial>, ModelError> {
    if !snr_db.is_finite() {
        return Err(ModelError("finite SNR required"));
    }
    let mut r = base.clone();
    let amplitude = r
        .scene
        .targets
        .first()
        .ok_or(ModelError("experiment needs reference target"))?
        .amplitude
        .value();
    let sigma = amplitude / (2.0 * 10.0_f64.powf(snr_db / 10.0)).sqrt();
    if noise_only {
        r.scene.targets.clear();
    }
    let seeds: Vec<_> = (0..LOOKS)
        .map(|k| 0x53370000 + trial as u64 * LOOKS as u64 + k as u64)
        .collect();
    let mut maps = Vec::new();
    // Avoid running CFAR for each constituent CPI; detect only integrated maps.
    for &seed in &seeds {
        r.acquisition.noise = Some(Awgn::new(sigma, seed)?);
        let run = crate::scene::simulate_scene(
            &r.radar,
            &r.scene,
            r.acquisition,
            r.direction,
            r.range_window,
            r.doppler_window,
        )?;
        maps.push(run.map);
    }
    let truth = scene_truth(&r.radar, &maps[0], &r.scene)?;
    let mut out = Vec::new();
    for mode in [
        Integration::Baseline,
        Integration::Coherent,
        Integration::Noncoherent,
    ] {
        let count = if matches!(mode, Integration::Baseline) {
            1
        } else {
            LOOKS
        };
        let looks = if matches!(mode, Integration::Noncoherent) {
            LOOKS
        } else {
            1
        };
        let power = integrate(&maps, mode)?;
        let detected = detect_power(&maps[0], &power, r.detector, looks)?;
        let mean_map_power =
            power.iter().flatten().sum::<f64>() / (power.len() * power[0].len()) as f64;
        let truth_cell_power = truth.first().map(|t| {
            let rbin = (t.apparent_range_m / r.radar.range_bin_spacing_m()).round() as usize;
            let dbin = (t.velocity_m_s / r.radar.velocity_bin_spacing_m_s()).round() as isize
                + (r.radar.waveform.same_slope_chirps / 2) as isize;
            power[dbin as usize][rbin]
        });
        out.push(Trial {
            snr_db,
            noise_only,
            trial,
            seeds: seeds[..count].to_vec(),
            mode,
            accumulated_cpis: count,
            accumulated_valid_samples: count
                * r.radar.valid_samples()
                * r.radar.waveform.same_slope_chirps,
            cfar_looks: looks,
            cfar_alpha: detected.cfar.threshold_multiplier,
            evaluated_cells: detected.cfar.evaluated_cells,
            raw_cfar_hits: detected.cfar.hits.len(),
            metrics: associate(&truth, &detected.detections, r.association_gates)?,
            truth_cell_power,
            mean_map_power,
        });
    }
    Ok(out)
}

pub fn experiment_request() -> Result<SimulationRequest, ModelError> {
    let mut r = presets::built_in_scenario("s7-positive-velocity")?.request;
    r.detector.minimum_power = 0.0; // scale-invariant comparison; no visibility floor
    Ok(r)
}

/// Run a scenario through the same engine used by the GUI, for exporter reuse.
pub fn run_example() -> Result<crate::engine::SimulationResult, ModelError> {
    let mut r = experiment_request()?;
    r.outputs.retain_adc_samples = true;
    r.outputs.retain_range_ffts = true;
    r.acquisition.noise = Some(Awgn::new(0.2, 0x53370000)?);
    SimulationEngine.run(&r)
}
