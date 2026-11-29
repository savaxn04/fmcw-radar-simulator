//! Reusable deterministic scenario validation independent of presentation.
pub mod batch;
pub mod criteria;
pub mod detection;
pub mod engine;
pub mod moving;
pub mod presets;
pub mod scene;
use radar_dsp::range::range_fft;
use radar_model::{
    adc::capture_same_slope_cpi, config::RadarConfig, target::StationaryTarget,
    waveform::RampDirection, ModelError,
};

#[derive(Debug, Clone, PartialEq)]
pub struct RangeValidation {
    pub target_range_m: f64,
    pub expected_beat_hz: f64,
    pub expected_fractional_bin: f64,
    pub peak_bin: usize,
    pub estimated_range_m: f64,
    pub absolute_error_m: f64,
    pub half_bin_tolerance_m: f64,
    pub chirps_validated: usize,
}

/// Validate every same-slope chirp against the nearest-bin tolerance.
pub fn validate_stationary_range(
    config: &RadarConfig,
    target: StationaryTarget,
    direction: RampDirection,
) -> Result<RangeValidation, ModelError> {
    target.validate(config)?;
    let frequency_hz = direction.sign() * config.slope_hz_per_s() * target.round_trip_delay_s();
    let adc = capture_same_slope_cpi(config, target, direction)?;
    let tolerance = config.range_bin_spacing_m() / 2.0;
    let mut first_peak = None;
    for chirp in &adc.chirps {
        let spectrum = range_fft(&chirp[config.valid_indices()], config)?;
        let peak = spectrum
            .peak_bin()
            .ok_or(ModelError("no nonzero spectral peak"))?;
        let error = (peak as f64 * spectrum.range_bin_m - target.range_m).abs();
        if error > tolerance + 1e-9 {
            return Err(ModelError("range peak exceeds half-bin tolerance"));
        }
        if first_peak.is_some_and(|p| p != peak) {
            return Err(ModelError("stationary chirps produced different peak bins"));
        }
        first_peak = Some(peak);
    }
    let peak_bin = first_peak.ok_or(ModelError("empty CPI"))?;
    let estimated_range_m = peak_bin as f64 * config.range_bin_spacing_m();
    Ok(RangeValidation {
        target_range_m: target.range_m,
        expected_beat_hz: frequency_hz,
        expected_fractional_bin: frequency_hz.abs() * config.valid_samples() as f64
            / config.acquisition.sample_rate_hz,
        peak_bin,
        estimated_range_m,
        absolute_error_m: (estimated_range_m - target.range_m).abs(),
        half_bin_tolerance_m: tolerance,
        chirps_validated: adc.chirps.len(),
    })
}
pub mod experiments;
