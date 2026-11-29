use radar_dsp::window::Window;
use radar_model::{config::RadarConfig, waveform::RampDirection};
use radar_validation::detection::{noise_only_batch, s4_scenarios, validate_detection};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = RadarConfig::frozen_mvp();
    for scenario in s4_scenarios()? {
        let run = validate_detection(&config, &scenario, RampDirection::Up)?;
        let m = &run.metrics;
        println!("{}: TP={} FP={} FN={} precision={:?} recall={:?} raw_hits={} range_MAE={:?} velocity_MAE={:?}", scenario.name, m.true_positives, m.false_positives, m.false_negatives, m.precision, m.recall, run.detector.cfar.hits.len(), m.mean_absolute_apparent_range_error_m, m.mean_absolute_velocity_error_m_s);
        for mt in &m.matches {
            let d = &run.detector.detections[mt.detection_index];
            println!("  truth={} bin=({}, {}) R={:.6}m v={:.6}m/s dR_apparent={:.6}m dR_geometric={:.6}m dv={:.6}m/s", mt.truth_index, d.range_bin, d.signed_doppler_bin, d.range_m, d.radial_velocity_m_s, mt.apparent_range_error_m, mt.geometric_range_error_m, mt.velocity_error_m_s);
        }
    }
    let seeds: Vec<_> = (0x53440000..0x53440008).collect();
    for window in [Window::Rectangular, Window::PeriodicHann] {
        println!(
            "noise batch {window:?}: {:?}",
            noise_only_batch(&config, &seeds, window)?
        );
    }
    Ok(())
}
