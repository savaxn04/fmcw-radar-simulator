//! Text buffers preserve invalid edits until Run, without silently clamping physics.
use radar_model::{
    noise::Awgn,
    quantization::{AdcMode, IdealQuantizer},
    scene::{RelativeAmplitude, SceneTarget},
};
use radar_validation::{batch::Scenario, detection::AssociationGates, presets};
use std::str::FromStr;

// Desktop resource budgets, not radar/hardware specifications.
pub const MAX_TARGETS: usize = 64;
pub const MAX_SAMPLES: usize = 2_000_000;

#[derive(Clone)]
pub struct TargetInput {
    pub range: String,
    pub velocity: String,
    pub amplitude: String,
    pub source: SceneTarget,
}
impl From<SceneTarget> for TargetInput {
    fn from(t: SceneTarget) -> Self {
        Self {
            range: t.range_m.to_string(),
            velocity: t.radial_velocity_m_s.to_string(),
            amplitude: t.amplitude.value().to_string(),
            source: t,
        }
    }
}

pub struct InputState {
    pub source: Scenario,
    pub carrier: String,
    pub bandwidth: String,
    pub ramp: String,
    pub sample_rate: String,
    pub pri: String,
    pub chirps: String,
    pub valid_start: String,
    pub valid_end: String,
    pub targets: Vec<TargetInput>,
    pub noise_enabled: bool,
    pub sigma: String,
    pub seed: String,
    pub quantized: bool,
    pub bits: String,
    pub full_scale: String,
    pub pfa: String,
    pub minimum_power: String,
    pub training_range: String,
    pub training_doppler: String,
    pub guard_range: String,
    pub guard_doppler: String,
    pub suppression_range: String,
    pub suppression_doppler: String,
}

fn number<T: FromStr>(value: &str, label: &str) -> Result<T, String> {
    value.trim().replace(',', ".").parse().map_err(|_| {
        format!("{label}: enter a number; decimal point or comma, without thousands separators.")
    })
}

impl InputState {
    pub fn load(id: &str) -> Result<Self, String> {
        let source = presets::built_in_scenario(id).map_err(|e| e.to_string())?;
        // Inactive controls inherit existing synthetic test settings, not hardware guesses.
        let noisy = presets::built_in_scenario("quantized-noisy").map_err(|e| e.to_string())?;
        let fallback_noise = noisy
            .request
            .acquisition
            .noise
            .ok_or("preset has no noise")?;
        let AdcMode::Quantized(fallback_adc) = noisy.request.acquisition.adc_mode else {
            return Err("quantized preset has no quantizer".into());
        };
        let r = &source.request;
        let w = r.radar.waveform;
        let c = r.detector.cfar;
        let n = r.acquisition.noise.unwrap_or(fallback_noise);
        let q = match r.acquisition.adc_mode {
            AdcMode::IdealFloat => fallback_adc,
            AdcMode::Quantized(q) => q,
        };
        Ok(Self {
            carrier: w.carrier_hz.to_string(),
            bandwidth: w.bandwidth_hz.to_string(),
            ramp: w.ramp_duration_s.to_string(),
            sample_rate: r.radar.acquisition.sample_rate_hz.to_string(),
            pri: w.same_slope_pri_s.to_string(),
            chirps: w.same_slope_chirps.to_string(),
            valid_start: r.radar.valid_indices().start.to_string(),
            valid_end: r.radar.valid_indices().end.to_string(),
            targets: r.scene.targets.iter().copied().map(Into::into).collect(),
            noise_enabled: r.acquisition.noise.is_some(),
            sigma: n.standard_deviation().to_string(),
            seed: n.seed().to_string(),
            quantized: matches!(r.acquisition.adc_mode, AdcMode::Quantized(_)),
            bits: q.bits().to_string(),
            full_scale: q.full_scale().to_string(),
            pfa: c.pfa.to_string(),
            minimum_power: r.detector.minimum_power.to_string(),
            training_range: c.training_range.to_string(),
            training_doppler: c.training_doppler.to_string(),
            guard_range: c.guard_range.to_string(),
            guard_doppler: c.guard_doppler.to_string(),
            suppression_range: r.detector.suppression.range_radius.to_string(),
            suppression_doppler: r.detector.suppression.doppler_radius.to_string(),
            source,
        })
    }

    pub fn add_target(&mut self) -> Result<(), String> {
        if self.targets.len() >= MAX_TARGETS {
            return Err(format!("Desktop limit: {MAX_TARGETS} targets per scene."));
        }
        let preset = presets::built_in_scenario("stationary-10m").map_err(|e| e.to_string())?;
        self.targets.push(preset.request.scene.targets[0].into());
        Ok(())
    }

    pub fn scenario(&self) -> Result<Scenario, String> {
        let mut s = self.source.clone();
        let r = &mut s.request;
        let old = r.radar;
        let w = &mut r.radar.waveform;
        w.carrier_hz = number(&self.carrier, "Carrier [Hz]")?;
        w.bandwidth_hz = number(&self.bandwidth, "Bandwidth [Hz]")?;
        w.ramp_duration_s = number(&self.ramp, "Ramp [s]")?;
        w.same_slope_pri_s = number(&self.pri, "Same-slope PRI [s]")?;
        w.same_slope_chirps = number(&self.chirps, "Chirp count (integer)")?;
        let a = &mut r.radar.acquisition;
        a.sample_rate_hz = number(&self.sample_rate, "Sample rate [Hz]")?;
        // Adapt coupled configuration fields per RadarConfig's existing contract.
        // Validation below remains authoritative; no FFT/axis/propagation logic here.
        if a.sample_rate_hz != old.acquisition.sample_rate_hz
            || w.ramp_duration_s != old.waveform.ramp_duration_s
        {
            let samples = a.sample_rate_hz * w.ramp_duration_s;
            if !samples.is_finite()
                || !(2.0..=8190.0).contains(&samples)
                || (samples - samples.round()).abs() > 1e-6
            {
                return Err("Fs × ramp duration must be an integer sample count in 2..=8190 (desktop allocation/texture budget).".into());
            }
            a.samples_per_ramp = samples.round() as usize;
        }
        if w.ramp_duration_s != old.waveform.ramp_duration_s
            || w.same_slope_pri_s != old.waveform.same_slope_pri_s
        {
            w.turnaround_s = w.same_slope_pri_s / 2.0 - w.ramp_duration_s;
        }
        // S7 crop is explicit. Historical full-ramp fixtures retain None.
        if old.acquisition.valid_range.is_some() {
            a.valid_range = Some([
                number(&self.valid_start, "VALID start index")?,
                number(&self.valid_end, "VALID end index (exclusive)")?,
            ]);
        }
        r.radar
            .validate()
            .map_err(|e| format!("Radar configuration: {e}"))?;
        if a_sample_budget(&r.radar).is_none() || self.targets.len() > MAX_TARGETS {
            return Err(format!("Desktop resource budget exceeded: <=8190 samples/chirp, <=1024 chirps, <={MAX_SAMPLES} total samples, <={MAX_TARGETS} targets."));
        }
        r.scene.targets = self
            .targets
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let prefix = format!("Target {}", i + 1);
                let mut target = t.source;
                target.range_m = number(&t.range, &format!("{prefix} range [m]"))?;
                target.radial_velocity_m_s =
                    number(&t.velocity, &format!("{prefix} velocity [m/s]"))?;
                target.amplitude =
                    RelativeAmplitude::new(number(&t.amplitude, &format!("{prefix} amplitude"))?)
                        .map_err(|e| format!("{prefix}: {e}"))?;
                target
                    .unit_amplitude_target()
                    .validate(&r.radar)
                    .map_err(|e| format!("{prefix}: {e}"))?;
                Ok(target)
            })
            .collect::<Result<_, String>>()?;
        r.acquisition.noise = if self.noise_enabled {
            Some(
                Awgn::new(
                    number(&self.sigma, "AWGN sigma")?,
                    number(&self.seed, "RNG seed (u64)")?,
                )
                .map_err(|e| e.to_string())?,
            )
        } else {
            None
        };
        r.acquisition.adc_mode = if self.quantized {
            AdcMode::Quantized(
                IdealQuantizer::new(
                    number(&self.bits, "ADC bits (integer)")?,
                    number(&self.full_scale, "ADC full scale")?,
                )
                .map_err(|e| e.to_string())?,
            )
        } else {
            AdcMode::IdealFloat
        };
        let c = &mut r.detector.cfar;
        c.pfa = number(&self.pfa, "Nominal Pfa")?;
        c.training_range = number(&self.training_range, "Range training cells")?;
        c.training_doppler = number(&self.training_doppler, "Doppler training cells")?;
        c.guard_range = number(&self.guard_range, "Range guard cells")?;
        c.guard_doppler = number(&self.guard_doppler, "Doppler guard cells")?;
        r.detector.minimum_power = number(&self.minimum_power, "Minimum power")?;
        r.detector.suppression.range_radius =
            number(&self.suppression_range, "Range suppression radius")?;
        r.detector.suppression.doppler_radius =
            number(&self.suppression_doppler, "Doppler suppression radius")?;
        // Keep backend-derived gates in sync when radar geometry changes.
        r.association_gates = AssociationGates::one_bin(&r.radar).map_err(|e| e.to_string())?;
        r.outputs.retain_range_ffts = true;
        r.outputs.retain_adc_samples = true;
        s.criteria.validate().map_err(|e| e.to_string())?;
        Ok(s)
    }
}

fn a_sample_budget(r: &radar_model::config::RadarConfig) -> Option<usize> {
    let count = r
        .acquisition
        .samples_per_ramp
        .checked_mul(r.waveform.same_slope_chirps)?;
    (count <= MAX_SAMPLES
        && r.acquisition.samples_per_ramp <= 8190
        && r.waveform.same_slope_chirps <= 1024)
        .then_some(count)
}
