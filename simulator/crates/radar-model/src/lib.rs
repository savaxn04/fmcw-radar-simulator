//! Ideal stationary and constant-velocity FMCW models. No hardware or GUI dependencies.
pub mod adc;
pub mod config;
pub mod motion;
pub mod noise;
pub mod quantization;
pub mod scene;
pub mod target;
pub mod waveform;

/// Exact SI vacuum speed of light; see NIST reference in simulator/README.md.
pub const SPEED_OF_LIGHT_M_S: f64 = 299_792_458.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelError(pub &'static str);

impl std::fmt::Display for ModelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for ModelError {}
pub mod finite;
