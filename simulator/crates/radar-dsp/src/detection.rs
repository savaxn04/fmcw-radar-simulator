//! Full-map detection without access to scene truth.
use crate::{
    cfar::{ca_cfar_looks, CaCfarConfig, CfarResult},
    doppler::RangeDopplerMap,
};
use radar_model::ModelError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct PeakSuppression {
    pub range_radius: usize,
    pub doppler_radius: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct DetectorConfig {
    pub cfar: CaCfarConfig,
    pub suppression: PeakSuppression,
    /// Absolute floor in normalized coefficient-squared units. Zero disables it.
    /// Applied after CFAR; raw CFAR counts remain available separately.
    pub minimum_power: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Detection {
    pub range_bin: usize,
    pub doppler_row: usize,
    pub signed_doppler_bin: isize,
    /// Uncompensated single-slope apparent range, at the FFT bin center.
    pub range_m: f64,
    pub radial_velocity_m_s: f64,
    pub power: f64,
    /// Effective threshold: max(CFAR threshold, configured absolute floor).
    pub threshold: f64,
    pub cfar_threshold: f64,
    pub training_noise_power: f64,
    /// CUT power / training mean, not calibrated target SNR. None if mean is zero.
    /// Not included in compact JSON reports; raw powers are exported instead.
    #[serde(skip_serializing)]
    pub power_to_training_mean: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DetectionRun {
    pub cfar: CfarResult,
    pub detections: Vec<Detection>,
}

/// CFAR/NMS followed by conservative complex Hann two-component verification.
/// Output coordinates remain FFT bin centers; no truth enters this operation.
pub fn detect(map: &RangeDopplerMap, config: DetectorConfig) -> Result<DetectionRun, ModelError> {
    let power: Vec<Vec<f64>> = map
        .coefficients
        .iter()
        .map(|row| row.iter().map(|x| x.norm_sqr()).collect())
        .collect();
    let mut run = detect_power(map, &power, config, 1)?;
    crate::deblend::refine(
        map,
        &mut run,
        config.minimum_power,
        (
            config.suppression.range_radius,
            config.suppression.doppler_radius,
        ),
    );
    Ok(run)
}

/// Power-domain entry for integration. `map` supplies axes, never synthetic phase.
pub fn detect_power(
    map: &RangeDopplerMap,
    power: &[Vec<f64>],
    config: DetectorConfig,
    looks: usize,
) -> Result<DetectionRun, ModelError> {
    let suppression = config.suppression;
    if !config.minimum_power.is_finite() || config.minimum_power < 0.0 {
        return Err(ModelError(
            "detector minimum power must be finite and nonnegative",
        ));
    }
    let (rows, cols) = map.dimensions();
    if rows == 0
        || map.range_fft_len / 2 + 1 != cols
        || cols < 3
        || map.coefficients.iter().any(|r| r.len() != cols)
        || map.velocity_axis_m_s.len() != rows
        || map.signed_doppler_bins.len() != rows
        || map.doppler_axis_hz.len() != rows
        || map
            .range_axis_m
            .iter()
            .chain(&map.velocity_axis_m_s)
            .chain(&map.doppler_axis_hz)
            .any(|x| !x.is_finite())
    {
        return Err(ModelError("invalid detection map dimensions or axes"));
    }
    if suppression.range_radius >= cols || suppression.doppler_radius > rows / 2 {
        return Err(ModelError("suppression radius exceeds map dimensions"));
    }
    if power.len() != rows || power.iter().any(|r| r.len() != cols) {
        return Err(ModelError("power map does not match physical axes"));
    }
    // DC and Nyquist have different real-FFT scaling/statistics. Neither is a
    // CUT nor a training cell. Conservatively omit the final positive bin even
    // for odd-length input FFTs, where it is not a Nyquist bin.
    let cfar = ca_cfar_looks(power, 1..cols - 1, config.cfar, looks)?;
    let mut indices: Vec<_> = (0..cfar.hits.len()).collect();
    indices.sort_by(|&a, &b| {
        cfar.hits[b]
            .power
            .total_cmp(&cfar.hits[a].power)
            .then_with(|| cfar.hits[a].doppler_row.cmp(&cfar.hits[b].doppler_row))
            .then_with(|| cfar.hits[a].range_bin.cmp(&cfar.hits[b].range_bin))
    });
    let mut detections: Vec<Detection> = Vec::new();
    for i in indices {
        let h = &cfar.hits[i];
        if h.power <= config.minimum_power {
            continue;
        }
        if detections.iter().any(|p| {
            let dd = p.doppler_row.abs_diff(h.doppler_row);
            dd.min(rows - dd) <= suppression.doppler_radius
                && p.range_bin.abs_diff(h.range_bin) <= suppression.range_radius
        }) {
            continue;
        }
        detections.push(Detection {
            range_bin: h.range_bin,
            doppler_row: h.doppler_row,
            signed_doppler_bin: map.signed_doppler_bins[h.doppler_row],
            range_m: map.range_axis_m[h.range_bin],
            radial_velocity_m_s: map.velocity_axis_m_s[h.doppler_row],
            power: h.power,
            threshold: h.threshold.max(config.minimum_power),
            cfar_threshold: h.threshold,
            training_noise_power: h.noise_power,
            power_to_training_mean: (h.noise_power > 0.0).then(|| h.power / h.noise_power),
        });
    }
    Ok(DetectionRun { cfar, detections })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::Window;
    use radar_model::waveform::RampDirection;
    use rustfft::num_complex::Complex;
    #[test]
    fn consolidation_wraps_and_breaks_ties_deterministically() {
        let mut map = RangeDopplerMap {
            range_fft_len: 28,
            coefficients: vec![vec![Complex::new(0.0, 0.0); 15]; 8],
            range_axis_m: (0..15).map(|x| x as f64).collect(),
            velocity_axis_m_s: (0..8).map(|x| x as f64 - 4.0).collect(),
            doppler_axis_hz: vec![0.0; 8],
            signed_doppler_bins: (-4..4).collect(),
            range_window: Window::Rectangular,
            doppler_window: Window::Rectangular,
            direction: RampDirection::Up,
        };
        for (d, r) in [(0, 5), (7, 5), (0, 6), (4, 10)] {
            map.coefficients[d][r].re = 10.0;
        }
        let config = CaCfarConfig {
            training_range: 1,
            training_doppler: 1,
            guard_range: 1,
            guard_doppler: 1,
            pfa: 0.01,
        };
        let detector_config = DetectorConfig {
            cfar: config,
            minimum_power: 0.0,
            suppression: PeakSuppression {
                range_radius: 1,
                doppler_radius: 1,
            },
        };
        let out = detect(&map, detector_config).unwrap();
        assert_eq!(out.cfar.hits.len(), 4);
        assert_eq!(
            out.detections
                .iter()
                .map(|p| (p.doppler_row, p.range_bin))
                .collect::<Vec<_>>(),
            vec![(0, 5), (4, 10)]
        );
        assert_eq!(out.detections[0].range_m, 5.0);
        assert_eq!(out.detections[0].radial_velocity_m_s, -4.0);
        assert_eq!(out.detections[0].power_to_training_mean, None);
        let floored = detect(
            &map,
            DetectorConfig {
                minimum_power: 100.0,
                ..detector_config
            },
        )
        .unwrap();
        assert_eq!(floored.cfar.hits.len(), 4);
        assert!(floored.detections.is_empty());
        assert!(detect(
            &map,
            DetectorConfig {
                minimum_power: f64::NAN,
                ..detector_config
            }
        )
        .is_err());
        map.coefficients[0][0].re = f64::NAN;
        assert!(detect(&map, detector_config).is_err());
    }
}
