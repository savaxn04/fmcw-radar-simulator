//! Export reproducible S7 evidence. All physics/statistics are in the libraries.
use radar_model::{config::RadarConfig, finite};
use radar_validation::{
    batch::run_batch,
    detection::scene_truth,
    engine::SimulationEngine,
    experiments::{self, LOOKS, SNRS_DB, TRIALS},
    presets::approved_suite,
};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
};

fn json_file(
    dir: &Path,
    name: &str,
    value: &impl serde::Serialize,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut f = BufWriter::new(File::create(dir.join(name))?);
    serde_json::to_writer_pretty(&mut f, value)?;
    writeln!(f)?;
    Ok(())
}
fn number(x: Option<f64>) -> String {
    x.map(|n| format!("{n:.12}")).unwrap_or_default()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arg = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "experiments/s7/data".into());
    let dir = Path::new(&arg);
    fs::create_dir_all(dir)?;
    let config = RadarConfig::approved_s7();
    let request = experiments::experiment_request()?;
    json_file(
        dir,
        "manifest.json",
        &json!({"schema_version":2,"suite":"s7-dd019",
        "radar":config,"raw_samples":2500,"valid_samples":2150,"valid_indices_inclusive":[340,2489],
        "physical_ramps_per_frame":128,"real_channels":1,"model":"periodic triangular; endpoint-frequency holds during 5 us reversals; prehistory steady-state",
        "integration":"4 independent phase-aligned replays of the SAME 64-chirp CPI, not consecutive frames",
        "baseline":"one 64-chirp CPI, already coherently Doppler processed",
        "snr_definition":"per-target real sample power A^2/2 divided by AWGN variance, before FFT",
        "snrs_db":SNRS_DB,"trials_per_snr":TRIALS,"looks":LOOKS,
        "seed_rule":"0x53370000 + 4*trial + look; common random numbers across SNR/modes",
        "experiment_request":request,"range_bin_m":config.range_bin_spacing_m(),
        "velocity_bin_m_s":config.velocity_bin_spacing_m_s(),
        "errors":"uncompensated apparent range at VALID Hann centroid; geometric error also exported; misses are null, never zero",
        "pfa_scope":"nominal IID power model; Hann correlations mean measured false alarms must be reported"}),
    )?;
    let suite = approved_suite()?;
    let report = run_batch("s7-dd019", &suite)?;
    json_file(dir, "suite.json", &report)?;
    let mut table = BufWriter::new(File::create(dir.join("scenario-targets.csv"))?);
    writeln!(table,"scenario_id,target_count,target_index,input_range_m,input_velocity_m_s,snr_db,expected_range_m,detected_range_m,range_abs_error_m,range_relative_error,expected_velocity_m_s,detected_velocity_m_s,velocity_abs_error_m,geometric_range_m,geometric_abs_error_m,tp,fp,fn,result")?;
    let mut target_rows = Vec::<Value>::new();
    for case in &suite {
        let run = SimulationEngine.run(&case.request)?;
        let truth = scene_truth(&case.request.radar, &run.range_doppler, &case.request.scene)?;
        let m = run.metrics.as_ref().unwrap();
        for i in 0..truth.len().max(1) {
            let t = case.request.scene.targets.get(i);
            let expected = truth.get(i);
            let matched = m.matches.iter().find(|v| v.truth_index == i);
            let d = matched.map(|v| &run.detection.detections[v.detection_index]);
            let sigma = case
                .request
                .acquisition
                .noise
                .map(|n| n.standard_deviation())
                .unwrap_or(0.0);
            let snr = t.and_then(|t| {
                (sigma > 0.0)
                    .then(|| 10.0 * (t.amplitude.value().powi(2) / (2.0 * sigma * sigma)).log10())
            });
            let dr = matched.map(|v| v.apparent_range_error_m.abs());
            let dv = matched.map(|v| v.velocity_error_m_s.abs());
            let rel = dr.zip(expected).map(|(e, t)| e / t.apparent_range_m.abs());
            let result = if t.is_none() {
                if m.false_positives == 0 {
                    "CLEAR"
                } else {
                    "FALSE_ALARM"
                }
            } else if d.is_some() {
                "DETECTED"
            } else {
                "MISSED"
            };
            writeln!(
                table,
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                case.id,
                truth.len(),
                i,
                number(t.map(|t| t.range_m)),
                number(t.map(|t| t.radial_velocity_m_s)),
                number(snr),
                number(expected.map(|t| t.apparent_range_m)),
                number(d.map(|d| d.range_m)),
                number(dr),
                number(rel),
                number(expected.map(|t| t.velocity_m_s)),
                number(d.map(|d| d.radial_velocity_m_s)),
                number(dv),
                number(expected.map(|t| t.geometric_range_m)),
                number(matched.map(|v| v.geometric_range_error_m.abs())),
                m.true_positives,
                m.false_positives,
                m.false_negatives,
                result
            )?;
            target_rows.push(json!({"scenario_id":case.id,"target_index":i,"target_count":truth.len(),"input":t,
                "snr_db":snr,"noiseless":sigma==0.0,"expected":expected,"detection":d,"range_abs_error_m":dr,
                "range_relative_error":rel,"velocity_abs_error_m_s":dv,"metrics":m,"result":result}));
        }
    }
    json_file(dir, "scenario-targets.json", &target_rows)?;
    let example = experiments::run_example()?;
    let adc = &example.adc_capture.as_ref().unwrap().adc;
    let spectra = example.range_ffts.as_ref().unwrap();
    let map = &example.range_doppler;
    let (peak_d, peak_r) = map.peak_cell().unwrap();
    let mut beat = BufWriter::new(File::create(dir.join("beat.csv"))?);
    writeln!(beat, "raw_index,fast_time_us,valid,real_if")?;
    for (i, x) in adc.chirps[0].iter().enumerate() {
        writeln!(
            beat,
            "{i},{},{},{}",
            i as f64 / 50.0,
            config.valid_indices().contains(&i),
            x
        )?;
    }
    let mut wave = BufWriter::new(File::create(dir.join("waveform.csv"))?);
    writeln!(wave, "time_us,tx_frequency_ghz,delayed_frequency_ghz")?;
    let delay = example.effective_request.scene.targets[0]
        .unit_amplitude_target()
        .round_trip_delay_at(0.0);
    for i in 0..=1100 {
        let t = i as f64 * 0.1e-6;
        writeln!(
            wave,
            "{},{},{}",
            t * 1e6,
            finite::frequency_hz(&config, t) / 1e9,
            finite::frequency_hz(&config, t - delay) / 1e9
        )?;
    }
    let mut range = BufWriter::new(File::create(dir.join("range-fft.csv"))?);
    writeln!(range, "range_m,amplitude")?;
    for (r, a) in spectra.spectra()[0].amplitudes.iter().enumerate() {
        writeln!(range, "{},{}", map.range_axis_m[r], a)?;
    }
    let mut doppler = BufWriter::new(File::create(dir.join("doppler.csv"))?);
    writeln!(doppler, "velocity_m_s,amplitude")?;
    for (d, row) in map.coefficients.iter().enumerate() {
        writeln!(
            doppler,
            "{},{}",
            map.velocity_axis_m_s[d],
            row[peak_r].norm()
        )?;
    }
    let power: Vec<Vec<_>> = map
        .coefficients
        .iter()
        .map(|r| r.iter().map(|z| z.norm_sqr()).collect())
        .collect();
    let hits:Vec<_>=example.detection.cfar.hits.iter().map(|h|json!({"row":h.doppler_row,"bin":h.range_bin,"power":h.power,"threshold":h.threshold})).collect();
    json_file(
        dir,
        "example.json",
        &json!({"request":example.effective_request,"adc":example.adc_metadata,
        "range_axis_m":map.range_axis_m,"velocity_axis_m_s":map.velocity_axis_m_s,"power":power,
        "cfar_hits":hits,"detections":example.detection.detections,"peak":[peak_d,peak_r]}),
    )?;
    let mut matrix = Vec::new();
    for snr in SNRS_DB {
        for trial in 0..TRIALS {
            matrix.extend(experiments::integration_trial(&request, snr, trial, false)?);
        }
        eprintln!("S7 integration: SNR {snr} dB, {TRIALS} trials complete");
    }
    // Noise-only scale is arbitrary for scale-invariant CFAR; reuse -35 dB sigma.
    for trial in 0..TRIALS {
        matrix.extend(experiments::integration_trial(
            &request, -35.0, trial, true,
        )?);
    }
    let mut csv = BufWriter::new(File::create(dir.join("integration-trials.csv"))?);
    writeln!(csv,"snr_db,noise_only,trial,mode,cpis,valid_samples,cfar_looks,alpha,evaluated_cells,raw_hits,tp,fp,fn,range_mae_m,velocity_mae_m_s,truth_cell_power,mean_map_power")?;
    for t in &matrix {
        writeln!(
            csv,
            "{},{},{},{:?},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            t.snr_db,
            t.noise_only,
            t.trial,
            t.mode,
            t.accumulated_cpis,
            t.accumulated_valid_samples,
            t.cfar_looks,
            t.cfar_alpha,
            t.evaluated_cells,
            t.raw_cfar_hits,
            t.metrics.true_positives,
            t.metrics.false_positives,
            t.metrics.false_negatives,
            number(t.metrics.mean_absolute_apparent_range_error_m),
            number(t.metrics.mean_absolute_velocity_error_m_s),
            number(t.truth_cell_power),
            t.mean_map_power
        )?;
    }
    json_file(dir, "integration-trials.json", &matrix)?;
    eprintln!(
        "S7: {} scenarios, {} strict criteria passes, TP={} FP={} FN={}; {} integration rows",
        suite.len(),
        report.aggregate.passed_runs,
        report.aggregate.true_positives,
        report.aggregate.false_positives,
        report.aggregate.false_negatives,
        matrix.len()
    );
    Ok(())
}
