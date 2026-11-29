//! Phase-continuous periodic triangular TX with endpoint holds during reversal.
//! This defines an ideal simulation waveform, not a measured reversal transient.
use crate::config::RadarConfig;

/// Frequency at any absolute time, including prehistory before the first capture.
pub fn frequency_hz(c: &RadarConfig, t: f64) -> f64 {
    let w = c.waveform;
    let u = t.rem_euclid(w.same_slope_pri_s);
    let lo = w.carrier_hz - w.bandwidth_hz / 2.0;
    let hi = lo + w.bandwidth_hz;
    if u < w.ramp_duration_s {
        lo + c.slope_hz_per_s() * u
    } else if u < w.ramp_duration_s + w.turnaround_s {
        hi
    } else if u < 2.0 * w.ramp_duration_s + w.turnaround_s {
        hi - c.slope_hz_per_s() * (u - w.ramp_duration_s - w.turnaround_s)
    } else {
        lo
    }
}

/// Integrate frequency directly over [t-delay,t], splitting at EVERY boundary.
/// This avoids subtracting two large absolute RF phases (~1e8 cycles).
pub fn phase_difference_cycles(c: &RadarConfig, t: f64, delay: f64) -> f64 {
    let w = c.waveform;
    let p = w.same_slope_pri_s;
    let mut left = t - delay;
    let mut phase = 0.0;
    while left < t {
        let cycle = (left / p).floor();
        let boundaries = [
            w.ramp_duration_s,
            w.ramp_duration_s + w.turnaround_s,
            2.0 * w.ramp_duration_s + w.turnaround_s,
            p,
        ];
        let right = boundaries
            .into_iter()
            .map(|b| cycle * p + b)
            .find(|b| *b > left)
            .unwrap_or((cycle + 2.0) * p)
            .min(t);
        // Midpoint integration is exact on each affine frequency segment.
        phase += (right - left) * frequency_hz(c, (left + right) / 2.0);
        left = right;
    }
    phase
}
