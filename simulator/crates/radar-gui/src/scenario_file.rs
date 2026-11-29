//! Versioned desktop editing document, deliberately separate from result schema 1.
//! The preset snapshot guards fixed model/criteria settings against silent drift.
use crate::{
    input::{InputState, TargetInput},
    report,
    units::Unit,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedTarget {
    range: String,
    velocity: String,
    amplitude: String,
    phase_rad: f64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format: String,
    version: u32,
    numeric_units: String,
    source_preset: String,
    preset_snapshot: serde_json::Value,
    fields: BTreeMap<String, String>,
    noise_enabled: bool,
    quantized: bool,
    targets: Vec<SavedTarget>,
    display_units: BTreeMap<String, Unit>,
}

macro_rules! fields {
    ($action:ident, $input:ident, $map:ident) => {
        $action!(
            $input,
            $map,
            carrier,
            bandwidth,
            ramp,
            sample_rate,
            pri,
            chirps,
            valid_start,
            valid_end,
            sigma,
            seed,
            bits,
            full_scale,
            pfa,
            minimum_power,
            training_range,
            training_doppler,
            guard_range,
            guard_doppler,
            suppression_range,
            suppression_doppler
        );
    };
}
macro_rules! save_fields { ($i:ident,$m:ident,$($f:ident),*) => { $( $m.insert(stringify!($f).into(),$i.$f.clone()); )* }; }
macro_rules! load_fields { ($i:ident,$m:ident,$($f:ident),*) => { $( $i.$f=$m.remove(stringify!($f)).ok_or(concat!("Missing field: ",stringify!($f)))?; )* }; }

pub fn encode(input: &InputState, units: &BTreeMap<String, Unit>) -> Result<String, String> {
    input.scenario()?;
    let mut values = BTreeMap::new();
    fields!(save_fields, input, values);
    let document = Document {
        format: "fmcw-desktop-scenario".into(),
        version: 1,
        numeric_units: "SI; numeric text accepts decimal comma or point".into(),
        source_preset: input.source.id.clone(),
        preset_snapshot: serde_json::to_value(&input.source).map_err(|e| e.to_string())?,
        fields: values,
        noise_enabled: input.noise_enabled,
        quantized: input.quantized,
        targets: input
            .targets
            .iter()
            .map(|t| SavedTarget {
                range: t.range.clone(),
                velocity: t.velocity.clone(),
                amplitude: t.amplitude.clone(),
                phase_rad: t.source.reflection_phase_rad,
            })
            .collect(),
        display_units: units.clone(),
    };
    serde_json::to_string_pretty(&document).map_err(|e| e.to_string())
}

pub fn decode(text: &str) -> Result<(InputState, BTreeMap<String, Unit>), String> {
    if text.len() > 1_048_576 {
        return Err("Scenario file exceeds 1 MiB.".into());
    }
    let mut document: Document =
        serde_json::from_str(text).map_err(|e| format!("Not a scenario file: {e}"))?;
    if document.format != "fmcw-desktop-scenario" || document.version != 1 {
        return Err("Unsupported scenario format or version.".into());
    }
    if document.numeric_units != "SI; numeric text accepts decimal comma or point" {
        return Err("Unsupported file units.".into());
    }
    let mut input = InputState::load(&document.source_preset)?;
    if serde_json::to_value(&input.source).map_err(|e| e.to_string())? != document.preset_snapshot {
        return Err(
            "The base parameters or criteria have changed. Explicit scenario migration is required.".into(),
        );
    }
    let values = &mut document.fields;
    fields!(load_fields, input, values);
    if !values.is_empty() {
        return Err("Unknown scenario fields.".into());
    }
    input.noise_enabled = document.noise_enabled;
    input.quantized = document.quantized;
    let template = InputState::load("s7-clean-single")?.targets[0].source;
    input.targets = document
        .targets
        .into_iter()
        .map(|t| {
            let mut source = template;
            source.reflection_phase_rad = t.phase_rad;
            TargetInput {
                range: t.range,
                velocity: t.velocity,
                amplitude: t.amplitude,
                source,
            }
        })
        .collect();
    input.scenario()?;
    Ok((input, document.display_units))
}

pub fn save(path: &Path, input: &InputState, units: &BTreeMap<String, Unit>) -> Result<(), String> {
    report::export_new(path, &encode(input, units)?)
}
pub fn open(path: &Path) -> Result<(InputState, BTreeMap<String, Unit>), String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| format!("Cannot open scenario: {e}"))?;
    let mut text = String::new();
    file.take(1_048_577)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    decode(&text)
}
