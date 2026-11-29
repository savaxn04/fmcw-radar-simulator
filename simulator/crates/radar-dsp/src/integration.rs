//! Equal-weight integration of phase-aligned repeated CPI measurements.
//! Caller must establish a common range/Doppler grid and phase epoch.
use crate::doppler::RangeDopplerMap;
use radar_model::ModelError;

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub enum Integration {
    Baseline,
    Coherent,
    Noncoherent,
}

/// Baseline |X0|²; coherent |sum X/K|²; noncoherent sum |X|²/K.
/// Noncoherent output has no phase and is deliberately returned as linear power.
pub fn integrate(maps: &[RangeDopplerMap], mode: Integration) -> Result<Vec<Vec<f64>>, ModelError> {
    let first = maps
        .first()
        .ok_or(ModelError("integration needs at least one CPI"))?;
    let (rows, cols) = first.dimensions();
    if rows == 0 || cols == 0 || maps.len() > 64 {
        return Err(ModelError("invalid integration size"));
    }
    for m in maps {
        if m.range_axis_m != first.range_axis_m
            || m.velocity_axis_m_s != first.velocity_axis_m_s
            || m.doppler_axis_hz != first.doppler_axis_hz
            || m.direction != first.direction
            || m.range_window != first.range_window
            || m.doppler_window != first.doppler_window
            || m.coefficients.len() != rows
            || m.coefficients.iter().any(|r| r.len() != cols)
            || m.coefficients
                .iter()
                .flatten()
                .any(|z| !z.norm_sqr().is_finite())
        {
            return Err(ModelError("integration CPI grids/windows/data must match"));
        }
    }
    let k = maps.len() as f64;
    Ok((0..rows)
        .map(|d| {
            (0..cols)
                .map(|r| match mode {
                    Integration::Baseline => first.coefficients[d][r].norm_sqr(),
                    Integration::Coherent => (maps
                        .iter()
                        .map(|m| m.coefficients[d][r])
                        .sum::<rustfft::num_complex::Complex<f64>>()
                        / k)
                        .norm_sqr(),
                    Integration::Noncoherent => {
                        maps.iter()
                            .map(|m| m.coefficients[d][r].norm_sqr())
                            .sum::<f64>()
                            / k
                    }
                })
                .collect()
        })
        .collect())
}
