use radar_dsp::window::Window;
use radar_model::target::MovingTarget;
use radar_model::{config::RadarConfig, target::StationaryTarget, waveform::RampDirection};
use radar_validation::moving::{validate_moving_range_doppler, S2_SCENARIOS};
use radar_validation::scene::{
    check_expected_peaks, s3_clipping_scenario, s3_scenarios, simulate_scene,
};
use radar_validation::validate_stationary_range;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = RadarConfig::frozen_mvp();
    println!("Ideal stationary-target validation: 2500 real samples/ramp, 64 up chirps");
    for range_m in [1000.0, 100.0, 10.0] {
        let result = validate_stationary_range(
            &config,
            StationaryTarget {
                range_m,
                amplitude: 0.8,
                phase_rad: 0.3,
            },
            RampDirection::Up,
        )?;
        println!("R={:.1} m: beat={:.6} Hz, expected bin={:.6}, peak={}, range={:.9} m, error={:.9} m <= {:.9} m; {}/64 chirps PASS",
            result.target_range_m, result.expected_beat_hz, result.expected_fractional_bin,
            result.peak_bin, result.estimated_range_m, result.absolute_error_m,
            result.half_bin_tolerance_m, result.chirps_validated);
    }
    println!(
        "S2: fc={:.3} GHz, delta_v={:.9} m/s, unambiguous=+/-{:.9} m/s",
        config.waveform.carrier_hz / 1e9,
        config.velocity_bin_spacing_m_s(),
        config.unambiguous_velocity_m_s()
    );
    for direction in [RampDirection::Up, RampDirection::Down] {
        for (range_m, radial_velocity_m_s) in S2_SCENARIOS {
            let r = validate_moving_range_doppler(
                &config,
                MovingTarget {
                    range_m,
                    radial_velocity_m_s,
                    amplitude: 0.8,
                    reflection_phase_rad: 0.3,
                },
                direction,
                Window::Rectangular,
                Window::Rectangular,
            )?;
            println!("{direction:?}: R0={range_m:.1} m v={radial_velocity_m_s:+.1} m/s -> range_bin={} q={:+} R={:.6} m v_est={:+.6} m/s; Rref={:.6} m predicted_bias={:+.6} m measured_bias={:+.6} m range_residual={:.6} m velocity_error={:.6} m/s model_v_bias={:+.6} m/s compensated_R={:.6} m; {}x{} PASS",
                r.range_bin, r.signed_doppler_bin, r.estimated_range_m, r.estimated_velocity_m_s,
                r.reference_range_m, r.predicted_range_bias_m, r.measured_range_bias_m,
                r.range_error_from_prediction_m, r.velocity_error_m_s, r.narrowband_velocity_bias_m_s,
                r.compensated_range_m, r.dimensions.0, r.dimensions.1);
        }
    }
    for scenario in s3_scenarios()? {
        for direction in [RampDirection::Up, RampDirection::Down] {
            let run = simulate_scene(
                &config,
                &scenario.scene,
                scenario.acquisition,
                direction,
                Window::PeriodicHann,
                Window::PeriodicHann,
            )?;
            for p in check_expected_peaks(&config, &run.map, &scenario.scene.targets)? {
                println!("S3 {} {direction:?} target={}: range_bin={} q={:+} R={:.6} m v={:+.6} m/s range_error={:.6} m velocity_error={:.6} m/s amplitude={:.6} fraction={:.4} clipped={} PASS",
                    scenario.name, p.target_index, p.range_bin, p.signed_doppler_bin, p.estimated_range_m,
                    p.estimated_velocity_m_s, p.range_error_m, p.velocity_error_m_s, p.peak_amplitude,
                    p.amplitude_fraction, run.capture.clipped_samples);
            }
        }
    }
    let clipping = s3_clipping_scenario()?;
    let run = simulate_scene(
        &config,
        &clipping.scene,
        clipping.acquisition,
        RampDirection::Up,
        Window::PeriodicHann,
        Window::PeriodicHann,
    )?;
    if run.capture.clipped_samples == 0 {
        return Err(radar_model::ModelError("clipping fixture failed to saturate").into());
    }
    println!(
        "S3 clipping: {}/160000 saturated samples, peak_input={:.6}, matrix={:?} PASS",
        run.capture.clipped_samples,
        run.capture.peak_input_magnitude,
        run.map.dimensions()
    );
    Ok(())
}
