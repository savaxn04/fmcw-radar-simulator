//! Conservative two-component Hann deblending after ordinary CFAR/NMS.
//! No scene inputs. Power-only integration deliberately does not use this path.
use crate::{cfar::CfarHit, detection::DetectionRun, doppler::RangeDopplerMap, window::Window};
use rustfft::num_complex::Complex;
use std::f64::consts::PI;

type C = Complex<f64>;

// Normalized finite periodic-Hann response to a complex sinusoid at offset x.
fn dirichlet(x: f64, n: usize) -> C {
    let x = x - (x / n as f64).round() * n as f64;
    if x.abs() < 1e-10 {
        return C::new(1.0, 0.0);
    }
    C::from_polar(
        (PI * x).sin() / (n as f64 * (PI * x / n as f64).sin()),
        PI * x * (1.0 - 1.0 / n as f64),
    )
}
fn hann(x: f64, n: usize) -> C {
    dirichlet(x, n) - (dirichlet(x - 1.0, n) + dirichlet(x + 1.0, n)) * 0.5
}
fn dot(a: &[C], b: &[C]) -> C {
    a.iter().zip(b).map(|(a, b)| a.conj() * b).sum()
}
fn energy(a: &[C]) -> f64 {
    a.iter().map(|a| a.norm_sqr()).sum()
}

fn pair_fit(y: &[C], u: &[C], v: &[C]) -> (f64, f64, f64) {
    let uu = energy(u);
    let vv = energy(v);
    let uv = dot(u, v);
    let determinant = uu * vv - uv.norm_sqr();
    if determinant < 1e-8 * uu * vv {
        return (f64::INFINITY, 0.0, 0.0);
    }
    let uy = dot(u, y);
    let vy = dot(v, y);
    let ca = (uy * vv - uv * vy) / determinant;
    let cb = (vy * uu - uv.conj() * uy) / determinant;
    let error = y
        .iter()
        .zip(u)
        .zip(v)
        .map(|((&y, &u), &v)| (y - ca * u - cb * v).norm_sqr())
        .sum();
    (error, ca.norm_sqr(), cb.norm_sqr())
}

fn residual(y: &[C], u: &[C], v: &[C]) -> Vec<C> {
    let uu = energy(u);
    let vv = energy(v);
    let uv = dot(u, v);
    let determinant = uu * vv - uv.norm_sqr();
    let uy = dot(u, y);
    let vy = dot(v, y);
    let ca = (uy * vv - uv * vy) / determinant;
    let cb = (vy * uu - uv.conj() * uy) / determinant;
    y.iter()
        .zip(u)
        .zip(v)
        .map(|((&y, &u), &v)| y - ca * u - cb * v)
        .collect()
}

pub(crate) fn refine(
    map: &RangeDopplerMap,
    run: &mut DetectionRun,
    floor: f64,
    radius: (usize, usize),
) {
    let (rows, cols) = map.dimensions();
    if map.range_window != Window::PeriodicHann
        || map.doppler_window != Window::PeriodicHann
        || rows < 16
        || cols < 32
    {
        return;
    }
    let original = run.detections.clone();
    for peak in original {
        if !run.detections.contains(&peak) {
            continue;
        }
        if peak.range_bin < 5 || peak.range_bin + 5 >= cols {
            continue;
        }
        let distance = |d: usize| {
            let x = d.abs_diff(peak.doppler_row);
            x.min(rows - x)
        };
        let candidates: Vec<&CfarHit> = run
            .cfar
            .hits
            .iter()
            .filter(|h| {
                h.power > floor
                    && distance(h.doppler_row) <= radius.1.min(2)
                    && h.range_bin.abs_diff(peak.range_bin) <= radius.0.min(2)
            })
            .collect();
        if candidates.len() < 2 {
            continue;
        }
        // A fixed 9x9 patch includes both Hann main lobes and their outer zeros.
        let cells: Vec<_> = (-4isize..=4)
            .flat_map(|d| {
                (-4isize..=4).map(move |r| {
                    (
                        ((peak.doppler_row as isize + d).rem_euclid(rows as isize)) as usize,
                        (peak.range_bin as isize + r) as usize,
                    )
                })
            })
            .collect();
        let y: Vec<C> = cells.iter().map(|&(d, r)| map.coefficients[d][r]).collect();
        let e = energy(&y);
        if e <= floor {
            continue;
        }
        let template = |d: f64, r: f64| -> Vec<C> {
            cells
                .iter()
                .map(|&(di, ri)| {
                    let h = hann(r - ri as f64, map.range_fft_len);
                    let h = if map.direction == radar_model::waveform::RampDirection::Down {
                        h.conj()
                    } else {
                        h
                    };
                    h * hann(d - di as f64, rows)
                })
                .collect()
        };
        let templates: Vec<_> = candidates
            .iter()
            .map(|h| template(h.doppler_row as f64, h.range_bin as f64))
            .collect();
        let mut best = None;
        let mut best_error = e;
        for a in 0..candidates.len() {
            for b in a + 1..candidates.len() {
                let u = &templates[a];
                let v = &templates[b];
                let (error, pa, pb) = pair_fit(&y, u, v);
                if pa <= candidates[a].threshold.max(floor)
                    || pb <= candidates[b].threshold.max(floor)
                {
                    continue;
                }
                if error < best_error {
                    best_error = error;
                    best = Some((a, b));
                }
            }
        }
        // Engineering model-quality gates, NOT calibrated Pfa: at least 99.9%
        // local energy explained and 100x less residual than a continuous single.
        // Bounded preselection; poorly explained/noisy clusters retain NMS.
        if best_error > 0.05 * e {
            continue;
        }
        let Some((a, b)) = best else {
            continue;
        };
        let ha = candidates[a];
        let hb = candidates[b];
        let centers = [
            ha.doppler_row as f64,
            ha.range_bin as f64,
            hb.doppler_row as f64,
            hb.range_bin as f64,
        ];
        let evaluate_pair =
            |p: [f64; 4]| pair_fit(&y, &template(p[0], p[1]), &template(p[2], p[3]));
        let mut position = centers;
        let mut fitted = evaluate_pair(position);
        let mut step = 0.25;
        for _ in 0..12 {
            for _ in 0..4 {
                for axis in 0..4 {
                    for sign in [-1.0, 1.0] {
                        let mut next = position;
                        next[axis] += sign * step;
                        if (next[axis] - centers[axis]).abs() > 0.49 {
                            continue;
                        }
                        let fit = evaluate_pair(next);
                        if fit.0 < fitted.0 {
                            position = next;
                            fitted = fit;
                        }
                    }
                }
            }
            step *= 0.5;
        }
        best_error = fitted.0;
        if best_error > 0.001 * e
            || fitted.1 <= ha.threshold.max(floor)
            || fitted.2 <= hb.threshold.max(floor)
        {
            continue;
        }
        let single_error = |d: f64, r: f64| {
            let t = template(d, r);
            (e - dot(&t, &y).norm_sqr() / energy(&t)).max(0.0)
        };
        let db = ha.doppler_row as f64
            + ((hb.doppler_row as isize - ha.doppler_row as isize + rows as isize / 2)
                .rem_euclid(rows as isize)
                - rows as isize / 2) as f64;
        let mut one = e;
        for (mut d, mut r) in [
            (ha.doppler_row as f64, ha.range_bin as f64),
            (db, hb.range_bin as f64),
            (
                (ha.doppler_row as f64 + db) * 0.5,
                (ha.range_bin + hb.range_bin) as f64 * 0.5,
            ),
        ] {
            let mut err = single_error(d, r);
            let mut step = 0.5;
            for _ in 0..12 {
                for _ in 0..4 {
                    let mut next = (d, r, err);
                    for dd in [-step, 0.0, step] {
                        for rr in [-step, 0.0, step] {
                            let value = single_error(d + dd, r + rr);
                            if value < next.2 {
                                next = (d + dd, r + rr, value);
                            }
                        }
                    }
                    (d, r, err) = next;
                }
                step *= 0.5;
            }
            one = one.min(err);
        }
        if best_error + 1e-12 * e >= 0.01 * one {
            continue;
        }
        let in_support = |p: &crate::detection::Detection| {
            [ha, hb].iter().any(|h| {
                let dd = p.doppler_row.abs_diff(h.doppler_row);
                dd.min(rows - dd) <= radius.1.min(2)
                    && p.range_bin.abs_diff(h.range_bin) <= radius.0.min(2)
            })
        };
        let rest = residual(
            &y,
            &template(position[0], position[1]),
            &template(position[2], position[3]),
        );
        // A weak third target can be tiny in total energy yet still significant.
        // Never erase another NMS detection whose residual exceeds its threshold.
        if run
            .detections
            .iter()
            .filter(|p| *p != &peak && in_support(p))
            .any(|p| {
                cells
                    .iter()
                    .position(|&(d, r)| d == p.doppler_row && r == p.range_bin)
                    .is_none_or(|i| rest[i].norm_sqr() > p.threshold)
            })
        {
            continue;
        }
        // Replace one consolidated detection with two existing CFAR cells.
        // Never recurse; never add a component outside the original hit set.
        // Interference can put NMS maxima on the outer Hann lobes. Consolidate
        // all detections in the verified pair's local support, not just the seed.
        run.detections.retain(|p| !in_support(p));
        for h in [ha, hb] {
            let mut p = peak.clone();
            p.range_bin = h.range_bin;
            p.doppler_row = h.doppler_row;
            p.signed_doppler_bin = map.signed_doppler_bins[h.doppler_row];
            p.range_m = map.range_axis_m[h.range_bin];
            p.radial_velocity_m_s = map.velocity_axis_m_s[h.doppler_row];
            p.power = h.power;
            p.threshold = h.threshold.max(floor);
            p.cfar_threshold = h.threshold;
            p.training_noise_power = h.noise_power;
            p.power_to_training_mean = (h.noise_power > 0.0).then(|| h.power / h.noise_power);
            run.detections.push(p);
        }
    }
    run.detections.sort_by(|a, b| {
        b.power
            .total_cmp(&a.power)
            .then_with(|| a.doppler_row.cmp(&b.doppler_row))
            .then_with(|| a.range_bin.cmp(&b.range_bin))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cfar::CaCfarConfig,
        detection::{detect, detect_power, DetectorConfig, PeakSuppression},
    };
    use radar_model::waveform::RampDirection;

    // Independent direct DFT oracle, including odd lengths and circular offsets.
    fn direct(x: f64, n: usize) -> C {
        let weights = Window::PeriodicHann.weights(n).unwrap();
        weights
            .iter()
            .enumerate()
            .map(|(i, w)| C::from_polar(*w, 2.0 * PI * x * i as f64 / n as f64))
            .sum::<C>()
            / weights.iter().sum::<f64>()
    }
    #[test]
    fn finite_hann_template_matches_direct_dft() {
        for n in [31, 64, 255, 2150] {
            for x in [-65.3, -2.0, -0.5, 0.0, 0.37, 1.0, 31.4] {
                assert!((hann(x, n) - direct(x, n)).norm() < 2e-12, "n={n},x={x}");
            }
        }
    }
    fn test_map(tones: &[(f64, f64, f64)]) -> RangeDopplerMap {
        let mut map = RangeDopplerMap {
            range_fft_len: 255,
            coefficients: vec![vec![C::new(0.0, 0.0); 128]; 32],
            range_axis_m: (0..128).map(|r| r as f64).collect(),
            doppler_axis_hz: (0..32).map(|r| r as f64 - 16.0).collect(),
            velocity_axis_m_s: (0..32).map(|r| r as f64 - 16.0).collect(),
            signed_doppler_bins: (-16..16).collect(),
            range_window: Window::PeriodicHann,
            doppler_window: Window::PeriodicHann,
            direction: RampDirection::Up,
        };
        for &(d, r, phase) in tones {
            let rd: Vec<_> = (0..128).map(|ri| direct(r - ri as f64, 255)).collect();
            let dd: Vec<_> = (0..32).map(|di| direct(d - di as f64, 32)).collect();
            for di in 0..32 {
                for ri in 0..128 {
                    map.coefficients[di][ri] += dd[di] * rd[ri] * C::from_polar(0.6, phase);
                }
            }
        }
        map
    }
    fn config() -> DetectorConfig {
        DetectorConfig {
            cfar: CaCfarConfig {
                training_range: 4,
                training_doppler: 4,
                guard_range: 2,
                guard_doppler: 2,
                pfa: 1e-5,
            },
            suppression: PeakSuppression {
                range_radius: 2,
                doppler_radius: 2,
            },
            minimum_power: 1e-12,
        }
    }
    #[test]
    fn off_grid_singles_do_not_split_and_power_only_keeps_nms() {
        for offset in [0.0, 0.23, 0.5, 0.77] {
            let map = test_map(&[(16.0 + offset, 41.0 + offset, 0.8)]);
            assert_eq!(
                detect(&map, config()).unwrap().detections.len(),
                1,
                "offset={offset}"
            );
        }
        let map = test_map(&[(16.0, 41.0, 0.3), (16.0, 42.0, 1.8)]);
        let power: Vec<Vec<f64>> = map
            .coefficients
            .iter()
            .map(|r| r.iter().map(|c| c.norm_sqr()).collect())
            .collect();
        assert_eq!(
            detect_power(&map, &power, config(), 1)
                .unwrap()
                .detections
                .len(),
            1
        );
        assert_eq!(detect(&map, config()).unwrap().detections.len(), 2);
        let mut rectangular = map.clone();
        rectangular.range_window = Window::Rectangular;
        assert_eq!(
            detect(&rectangular, config()).unwrap(),
            detect_power(&rectangular, &power, config(), 1).unwrap()
        );
    }
    #[test]
    fn adjacent_pair_and_wrap_are_not_duplicate_single_tones() {
        for phase in [0.0, PI / 2.0, PI, 4.7] {
            for tones in [
                vec![(16.0, 41.0, 0.0), (16.0, 42.0, phase)],
                vec![(31.0, 41.0, 0.0), (0.0, 41.0, phase)],
            ] {
                let map = test_map(&tones);
                let out = detect(&map, config()).unwrap();
                assert_eq!(
                    out.detections.len(),
                    2,
                    "phase={phase}, tones={tones:?}, detections={:?}",
                    out.detections
                );
                for p in out.detections {
                    assert!(
                        tones
                            .iter()
                            .any(|&(d, r, _)| p.doppler_row == d as usize
                                && p.range_bin == r as usize)
                    );
                }
            }
        }
    }
}
