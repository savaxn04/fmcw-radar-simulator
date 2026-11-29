//! Display-only units. SI text is canonical and is never recomputed on unit changes.
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    Hz,
    Khz,
    Mhz,
    Ghz,
    Seconds,
    Ms,
    Us,
    Samples,
    Ksamples,
    Msamples,
    Metres,
    Km,
    Mps,
    Kph,
}
impl Unit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Hz => "Hz",
            Self::Khz => "kHz",
            Self::Mhz => "MHz",
            Self::Ghz => "GHz",
            Self::Seconds => "s",
            Self::Ms => "ms",
            Self::Us => "us",
            Self::Samples => "S/s",
            Self::Ksamples => "kS/s",
            Self::Msamples => "MS/s",
            Self::Metres => "m",
            Self::Km => "km",
            Self::Mps => "m/s",
            Self::Kph => "km/h",
        }
    }
    pub fn from_si(self, value: f64) -> f64 {
        match self {
            Self::Khz | Self::Ksamples | Self::Km => value / 1000.0,
            Self::Mhz | Self::Msamples => value / 1e6,
            Self::Ghz => value / 1e9,
            Self::Ms => value * 1000.0,
            Self::Us => value * 1e6,
            Self::Kph => value * 3.6,
            _ => value,
        }
    }
    pub fn to_si(self, value: f64) -> f64 {
        match self {
            Self::Khz | Self::Ksamples | Self::Km => value * 1000.0,
            Self::Mhz | Self::Msamples => value * 1e6,
            Self::Ghz => value * 1e9,
            Self::Ms => value / 1000.0,
            Self::Us => value / 1e6,
            Self::Kph => value / 3.6,
            _ => value,
        }
    }
}
pub const FREQUENCY: &[Unit] = &[Unit::Hz, Unit::Khz, Unit::Mhz, Unit::Ghz];
pub const TIME: &[Unit] = &[Unit::Us, Unit::Ms, Unit::Seconds];
pub const SAMPLING: &[Unit] = &[Unit::Samples, Unit::Ksamples, Unit::Msamples];
pub const RANGE: &[Unit] = &[Unit::Metres, Unit::Km];
pub const VELOCITY: &[Unit] = &[Unit::Mps, Unit::Kph];

pub fn parse(text: &str) -> Result<f64, String> {
    let value: f64 = text
        .trim()
        .replace(',', ".")
        .parse()
        .map_err(|_| "Enter a number using a decimal point or comma.".to_string())?;
    if !value.is_finite() {
        return Err("Enter a finite number.".into());
    }
    Ok(value)
}

#[derive(Debug)]
pub struct Quantity {
    pub unit: Unit,
    pub text: String,
    canonical: String,
}
impl Quantity {
    pub fn new(si: &str, unit: Unit) -> Self {
        Self {
            unit,
            text: Self::display(si, unit),
            canonical: si.into(),
        }
    }
    fn display(si: &str, unit: Unit) -> String {
        parse(si).map_or_else(|_| si.to_string(), |v| unit.from_si(v).to_string())
    }
    pub fn switch(&mut self, next: Unit, si: &str) -> Result<(), String> {
        parse(si)?;
        self.unit = next;
        self.text = Self::display(si, next);
        self.canonical = si.into();
        Ok(())
    }
    pub fn edit(&mut self, text: String, si: &mut String) -> Result<(), String> {
        self.text = text;
        let result = parse(&self.text).and_then(|v| {
            let value = self.unit.to_si(v);
            if value.is_finite() {
                Ok(value)
            } else {
                Err("Value overflows when converted to SI.".into())
            }
        });
        // An invalid edit must never leave an old valid value runnable.
        *si = match &result {
            Ok(value) => value.to_string(),
            Err(_) => "invalid unit value".into(),
        };
        self.canonical = si.clone();
        result.map(|_| ())
    }
}

#[derive(Default)]
pub struct UnitFields {
    values: BTreeMap<String, Quantity>,
    pub preferences: BTreeMap<String, Unit>,
}
impl UnitFields {
    pub fn field(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        si: &mut String,
        preferred: Unit,
        allowed: &[Unit],
    ) {
        let unit = self
            .preferences
            .get(key)
            .copied()
            .filter(|u| allowed.contains(u))
            .unwrap_or(preferred);
        let q = self
            .values
            .entry(key.into())
            .or_insert_with(|| Quantity::new(si, unit));
        if q.canonical != *si {
            *q = Quantity::new(si, q.unit);
        }
        ui.push_id(key, |ui| {
            ui.horizontal(|ui| {
                crate::help::field_label(ui, label);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut q.text)
                        .desired_width(105.0)
                        .horizontal_align(egui::Align::RIGHT),
                );
                if response.changed() {
                    let _ = q.edit(q.text.clone(), si);
                }
                let mut next = q.unit;
                egui::ComboBox::from_id_salt("unit")
                    .width(78.0)
                    .selected_text(q.unit.label())
                    .show_ui(ui, |ui| {
                        for &unit in allowed {
                            ui.selectable_value(&mut next, unit, unit.label());
                        }
                    });
                if next != q.unit {
                    let _ = q.switch(next, si);
                }
            });
        });
        if parse(si).is_err() {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                "Invalid number. Correct this field before running.",
            );
        }
        self.preferences.insert(key.into(), q.unit);
    }
}
