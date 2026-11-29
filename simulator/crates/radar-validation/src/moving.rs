//! Single-target quantitative S2 checks. No detector or CFAR is implied.
use radar_dsp::{
    doppler::{compensate_range_coupling, doppler_fft, range_fft_cpi},
    window::Window,
};
use radar_model::{
    adc::capture_moving_cpi, config::RadarConfig, target::MovingTarget, waveform::RampDirection,
    ModelError, SPEED_OF_LIGHT_M_S,
};

/// Synthetic test inputs, not additional hardware requirements.
pub const S2_SCENARIOS: [(f64, f64); 6] = [
    (1000.0, 0.0),
    (100.0, 10.0),
    (100.0, -10.0),
    (400.3, 25.0),
    (400.3, -25.0),
    (347.2, 13.4),
];

#[derive(Debug, Clone, PartialEq)]
pub struct MovingValidation {
    pub initial_range_m: f64,
    pub target_velocity_m_s: f64,
    pub reference_time_s: f64,
    pub reference_range_m: f64,
    pub expected_apparent_range_m: f64,
    pub predicted_range_bias_m: f64,
    pub measured_range_bias_m: f64,
    pub estimated_range_m: f64,
    pub range_error_from_prediction_m: f64,
    pub range_tolerance_m: f64,
    pub expected_doppler_hz: f64,
    pub expected_signed_doppler_bin: isize,
    pub signed_doppler_bin: isize,
    pub range_bin: usize,
    pub estimated_velocity_m_s: f64,
    pub velocity_error_m_s: f64,
    pub velocity_tolerance_m_s: f64,
    pub narrowband_velocity_bias_m_s: f64,
    /// Optional first-order correction reported separately from the raw map.
    pub compensated_range_m: f64,
    pub dimensions: (usize, usize),
    pub chirps_validated: usize,
}

/// Nominal rectangular-window design checks; not a multi-target resolution test.
pub fn validate_velocity_contract(config: &RadarConfig) -> Result<(), ModelError> {
    config.validate()?;
    if config.waveform.same_slope_chirps < 2
        || config.unambiguous_velocity_m_s() <= config.requirements.max_abs_velocity_m_s
    {
        return Err(ModelError(
            "same-slope PRI does not cover required unambiguous velocity",
        ));
    }
    if config.velocity_bin_spacing_m_s() > config.requirements.nominal_velocity_resolution_m_s {
        return Err(ModelError(
            "nominal rectangular Doppler spacing exceeds velocity requirement",
        ));
    }
    Ok(())
}

pub(crate) fn centroid(window: Window, n: usize) -> Result<f64, ModelError> {
    let w = window.weights(n)?;
    Ok(w.iter().enumerate().map(|(i, x)| i as f64 * x).sum::<f64>() / w.iter().sum::<f64>())
}

// Independently evaluate the phase derivatives from propagation geometry; do not
// obtain expected bins by asking the waveform generator or looking at FFT output.
pub(crate) fn expected_frequencies(
    config: &RadarConfig,
    target: MovingTarget,
    direction: RampDirection,
    start_time_s: f64,
    fast_time_s: f64,
) -> (f64, f64, f64) {
    let v = target.radial_velocity_m_s;
    let range = target.range_m + v * (start_time_s + fast_time_s);
    let tau = 2.0 * range / (SPEED_OF_LIGHT_M_S + v);
    let tau_rate = 2.0 * v / (SPEED_OF_LIGHT_M_S + v);
    let s = direction.sign() * config.slope_hz_per_s();
    let f0 = config.waveform.carrier_hz - direction.sign() * config.waveform.bandwidth_hz / 2.0;
    let fd = (f0 + s * (fast_time_s - tau)) * tau_rate;
    (s * tau + fd, fd, range)
}

pub fn validate_moving_range_doppler(
    config: &RadarConfig,
    target: MovingTarget,
    direction: RampDirection,
    range_window: Window,
    doppler_window: Window,
) -> Result<MovingValidation, ModelError> {
    validate_velocity_contract(config)?;
    let adc = capture_moving_cpi(config, target, direction)?;
    let range_cpi = range_fft_cpi(&adc, config, range_window)?;
    let u = (config.valid_indices().start as f64 + centroid(range_window, config.valid_samples())?)
        / config.acquisition.sample_rate_hz;
    let start = direction.start_offset_s(config)
        + centroid(doppler_window, config.waveform.same_slope_chirps)?
            * config.waveform.same_slope_pri_s;
    let range_tolerance = config.range_bin_spacing_m() / 2.0;
    let range_per_hz = SPEED_OF_LIGHT_M_S / (2.0 * config.slope_hz_per_s());
    for (m, spectrum) in range_cpi.spectra().iter().enumerate() {
        let (fb, _, _) =
            expected_frequencies(config, target, direction, adc.chirp_start_times_s[m], u);
        let expected_range = fb.abs() * range_per_hz;
        let peak = spectrum
            .peak_bin()
            .ok_or(ModelError("empty moving range spectrum"))?;
        if (peak as f64 * spectrum.range_bin_m - expected_range).abs() > range_tolerance + 1e-8 {
            return Err(ModelError(
                "per-chirp moving range peak exceeds half-bin tolerance",
            ));
        }
    }
    let map = doppler_fft(&range_cpi, doppler_window)?;
    let (row, range_bin) = map
        .peak_cell()
        .ok_or(ModelError("empty Range-Doppler map"))?;
    let (fb, fd, reference_range) = expected_frequencies(config, target, direction, start, u);
    let expected_range = fb.abs() * range_per_hz;
    let estimated_range = map.range_axis_m[range_bin];
    let range_error = (estimated_range - expected_range).abs();
    if range_error > range_tolerance + 1e-8 {
        return Err(ModelError(
            "Range-Doppler range peak exceeds half-bin tolerance",
        ));
    }
    let expected_bin =
        (fd * config.waveform.same_slope_chirps as f64 * config.waveform.same_slope_pri_s).round()
            as isize;
    if map.signed_doppler_bins[row] != expected_bin {
        return Err(ModelError(
            "Doppler peak differs from expected nearest signed bin",
        ));
    }
    let velocity = map.velocity_axis_m_s[row];
    let model_bias = fd * config.wavelength_m() / 2.0 - target.radial_velocity_m_s;
    // Carrier mapping is narrowband; expose its small full-phase-model residual.
    let velocity_tolerance = config.velocity_bin_spacing_m_s() / 2.0 + model_bias.abs();
    let velocity_error = (velocity - target.radial_velocity_m_s).abs();
    if velocity_error > velocity_tolerance + 1e-9 {
        return Err(ModelError(
            "velocity error exceeds bin plus explicit model-bias tolerance",
        ));
    }
    if expected_bin != 0 && velocity.signum() != target.radial_velocity_m_s.signum() {
        return Err(ModelError("velocity sign mismatch"));
    }
    Ok(MovingValidation {
        initial_range_m: target.range_m,
        target_velocity_m_s: target.radial_velocity_m_s,
        reference_time_s: start + u,
        reference_range_m: reference_range,
        expected_apparent_range_m: expected_range,
        predicted_range_bias_m: expected_range - reference_range,
        measured_range_bias_m: estimated_range - reference_range,
        estimated_range_m: estimated_range,
        range_error_from_prediction_m: range_error,
        range_tolerance_m: range_tolerance,
        expected_doppler_hz: fd,
        expected_signed_doppler_bin: expected_bin,
        signed_doppler_bin: map.signed_doppler_bins[row],
        range_bin,
        estimated_velocity_m_s: velocity,
        velocity_error_m_s: velocity_error,
        velocity_tolerance_m_s: velocity_tolerance,
        narrowband_velocity_bias_m_s: model_bias,
        compensated_range_m: compensate_range_coupling(
            estimated_range,
            velocity,
            config,
            direction,
        )?,
        dimensions: map.dimensions(),
        chirps_validated: range_cpi.spectra().len(),
    })
}
