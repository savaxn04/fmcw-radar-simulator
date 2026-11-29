//! Two-dimensional cell-averaging CFAR on linear power, independent of FFT layout.
use radar_model::ModelError;
use std::ops::Range;

/// Counts are half-widths per side. Training widths extend beyond the guard box.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct CaCfarConfig {
    pub training_range: usize,
    pub training_doppler: usize,
    pub guard_range: usize,
    pub guard_doppler: usize,
    /// Nominal single-look IID exponential-noise Pfa, not a windowed-map guarantee.
    pub pfa: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CfarHit {
    pub doppler_row: usize,
    pub range_bin: usize,
    pub power: f64,
    pub noise_power: f64,
    pub threshold: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CfarResult {
    pub hits: Vec<CfarHit>,
    pub evaluated_cells: usize,
    pub training_cells: usize,
    pub threshold_multiplier: f64,
}

/// Range never wraps: only CUTs whose entire window is within `usable_range` run.
/// Doppler wraps periodically; oversized windows are rejected, never duplicated.
/// CUT and the complete guard rectangle are excluded. Strict `power > threshold`.
pub fn ca_cfar(
    power: &[Vec<f64>],
    usable_range: Range<usize>,
    config: CaCfarConfig,
) -> Result<CfarResult, ModelError> {
    ca_cfar_looks(power, usable_range, config, 1)
}

/// Independent equal-weight power looks. Gamma(K)/Gamma(K*N) ratio model.
pub fn ca_cfar_looks(
    power: &[Vec<f64>],
    usable_range: Range<usize>,
    config: CaCfarConfig,
    looks: usize,
) -> Result<CfarResult, ModelError> {
    let rows = power.len();
    let cols = power.first().map_or(0, Vec::len);
    if rows == 0 || cols == 0 || power.iter().any(|r| r.len() != cols) {
        return Err(ModelError("CFAR requires a nonempty rectangular power map"));
    }
    if power.iter().flatten().any(|x| !x.is_finite() || *x < 0.0) {
        return Err(ModelError("CFAR requires finite nonnegative linear power"));
    }
    if usable_range.start >= usable_range.end || usable_range.end > cols {
        return Err(ModelError("invalid CFAR usable range"));
    }
    if !config.pfa.is_finite() || config.pfa <= 0.0 || config.pfa >= 1.0 {
        return Err(ModelError("CFAR Pfa must be strictly between zero and one"));
    }
    let width = |guard: usize, training: usize| {
        guard
            .checked_add(training)
            .and_then(|x| x.checked_mul(2))
            .and_then(|x| x.checked_add(1))
            .ok_or(ModelError("CFAR window size overflow"))
    };
    let wr = width(config.guard_range, config.training_range)?;
    let wd = width(config.guard_doppler, config.training_doppler)?;
    if wr > usable_range.len() || wd > rows {
        return Err(ModelError("CFAR window exceeds usable map dimensions"));
    }
    let outer = wr
        .checked_mul(wd)
        .ok_or(ModelError("CFAR cell count overflow"))?;
    let inner = width(config.guard_range, 0)? * width(config.guard_doppler, 0)?;
    let count = outer - inner;
    if count == 0 {
        return Err(ModelError("CFAR requires at least one training cell"));
    }
    let alpha = threshold_multiplier(count, looks, config.pfa)?;
    if !alpha.is_finite() {
        return Err(ModelError("CFAR threshold multiplier overflow"));
    }
    let hr = wr / 2;
    let hd = wd / 2;
    let mut result = CfarResult {
        hits: Vec::new(),
        evaluated_cells: 0,
        training_cells: count,
        threshold_multiplier: alpha,
    };
    for d in 0..rows {
        for r in usable_range.start + hr..usable_range.end - hr {
            let mut sum = 0.0;
            for od in 0..wd {
                let row = (d + rows + od - hd) % rows;
                for or in 0..wr {
                    if od.abs_diff(hd) <= config.guard_doppler
                        && or.abs_diff(hr) <= config.guard_range
                    {
                        continue;
                    }
                    sum += power[row][r + or - hr];
                }
            }
            let noise = sum / count as f64;
            let threshold = alpha * noise;
            if !threshold.is_finite() {
                return Err(ModelError("CFAR training power or threshold overflow"));
            }
            result.evaluated_cells += 1;
            if power[d][r] > threshold {
                result.hits.push(CfarHit {
                    doppler_row: d,
                    range_bin: r,
                    power: power[d][r],
                    noise_power: noise,
                    threshold,
                });
            }
        }
    }
    Ok(result)
}

/// Survival probability of CUT/training-mean for IID exponential power looks.
pub fn ratio_survival(alpha: f64, training: usize, looks: usize) -> f64 {
    let b = (training * looks) as f64;
    let z = training as f64 / (training as f64 + alpha);
    let mut term = (b * z.ln()).exp();
    let mut sum = term;
    for j in 1..looks {
        term *= (b + j as f64 - 1.0) / j as f64 * (1.0 - z);
        sum += term;
    }
    sum
}

pub fn threshold_multiplier(training: usize, looks: usize, pfa: f64) -> Result<f64, ModelError> {
    if training == 0
        || !(1..=64).contains(&looks)
        || !pfa.is_finite()
        || pfa <= 0.0
        || pfa >= 1.0
        || training.checked_mul(looks).is_none()
    {
        return Err(ModelError("invalid CFAR training/look/Pfa parameters"));
    }
    let single = training as f64 * (-pfa.ln() / training as f64).exp_m1();
    if !single.is_finite() {
        return Err(ModelError("CFAR threshold overflow"));
    }
    if looks == 1 {
        return Ok(single);
    }
    let (mut lo, mut hi) = (0.0, single);
    for _ in 0..80 {
        let mid = (lo + hi) / 2.0;
        if ratio_survival(mid, training, looks) > pfa {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok((lo + hi) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> CaCfarConfig {
        CaCfarConfig {
            training_range: 1,
            training_doppler: 1,
            guard_range: 1,
            guard_doppler: 1,
            pfa: 0.01,
        }
    }

    #[test]
    fn guard_exclusion_training_count_and_periodic_doppler() {
        let mut p = vec![vec![1.0; 9]; 7];
        p[0][4] = 100.0;
        p[6][4] = 10.0; // Wrapped guard, excluded from row-zero training.
        p[5][4] = 17.0; // Wrapped training, contributes 16 above background.
        let out = ca_cfar(&p, 1..8, config()).unwrap();
        assert_eq!(out.training_cells, 16); // 5*5 - 3*3
        assert_eq!(out.evaluated_cells, 7 * 3);
        let hit = out
            .hits
            .iter()
            .find(|h| h.doppler_row == 0 && h.range_bin == 4)
            .unwrap();
        assert_eq!(hit.noise_power, 2.0);
        assert!((hit.threshold - 2.0 * 16.0 * (0.01_f64.powf(-1.0 / 16.0) - 1.0)).abs() < 1e-12);
        assert!(out.hits.iter().all(|h| (3..6).contains(&h.range_bin)));
    }

    #[test]
    fn nearby_training_target_masks_cut_until_guard_excludes_it() {
        let mut p = vec![vec![1.0; 13]; 9];
        p[4][6] = 100.0;
        p[4][8] = 1e6;
        let is_cut = |h: &CfarHit| h.doppler_row == 4 && h.range_bin == 6;
        assert!(!ca_cfar(&p, 0..13, config())
            .unwrap()
            .hits
            .iter()
            .any(is_cut));
        let expanded = ca_cfar(
            &p,
            0..13,
            CaCfarConfig {
                guard_range: 2,
                ..config()
            },
        )
        .unwrap();
        let cut = expanded.hits.iter().find(|h| is_cut(h)).unwrap();
        assert_eq!(cut.noise_power, 1.0);
        assert_eq!(expanded.training_cells, 20); // 7*5 - 5*3
    }

    #[test]
    fn iid_exponential_power_has_expected_order_of_false_alarm_fraction() {
        use radar_model::{noise::Awgn, waveform::RampDirection};
        let mut rng = Awgn::new(1.0, 0x43464152)
            .unwrap()
            .generator(RampDirection::Up);
        let p: Vec<Vec<f64>> = (0..100)
            .map(|_| {
                (0..200)
                    .map(|_| {
                        let re = rng.sample().unwrap();
                        let im = rng.sample().unwrap();
                        (re * re + im * im) / 2.0
                    })
                    .collect()
            })
            .collect();
        let out = ca_cfar(&p, 0..200, config()).unwrap();
        let fraction = out.hits.len() as f64 / out.evaluated_cells as f64;
        // Bounded synthetic sanity test, not an uncertainty estimate.
        assert!((0.005..0.02).contains(&fraction), "{fraction}");
        let scaled: Vec<Vec<_>> = p
            .iter()
            .map(|r| r.iter().map(|x| x * 7.0).collect())
            .collect();
        let other = ca_cfar(&scaled, 0..200, config()).unwrap();
        assert_eq!(
            out.hits
                .iter()
                .map(|h| (h.doppler_row, h.range_bin))
                .collect::<Vec<_>>(),
            other
                .hits
                .iter()
                .map(|h| (h.doppler_row, h.range_bin))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn zero_map_and_invalid_inputs() {
        let p = vec![vec![0.0; 9]; 7];
        assert!(ca_cfar(&p, 0..9, config()).unwrap().hits.is_empty());
        for pfa in [0.0, 1.0, f64::NAN] {
            assert!(ca_cfar(&p, 0..9, CaCfarConfig { pfa, ..config() }).is_err());
        }
        assert!(ca_cfar(
            &p,
            0..9,
            CaCfarConfig {
                training_doppler: 3,
                ..config()
            }
        )
        .is_err());
        assert!(ca_cfar(
            &p,
            0..9,
            CaCfarConfig {
                training_range: usize::MAX,
                ..config()
            }
        )
        .is_err());
        assert!(ca_cfar(
            &p,
            0..9,
            CaCfarConfig {
                training_range: 0,
                training_doppler: 0,
                ..config()
            }
        )
        .is_err());
        assert!(ca_cfar(&[vec![1.0], vec![]], 0..1, config()).is_err());
        let mut invalid = p.clone();
        invalid[0][0] = -1.0;
        assert!(ca_cfar(&invalid, 0..9, config()).is_err());
        invalid[0][0] = f64::INFINITY;
        assert!(ca_cfar(&invalid, 0..9, config()).is_err());
    }
}
