//! Optional signed, uniform, ideal quantization in arbitrary IF amplitude units.
use crate::ModelError;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct IdealQuantizer {
    bits: u8,
    full_scale: f64,
    step: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuantizedSample {
    pub code: i32,
    pub value: f64,
    /// Input outside representable reconstruction rails, before rounding.
    pub clipped: bool,
}

impl IdealQuantizer {
    /// Signed codes [-2^(b-1), 2^(b-1)-1], LSB = F/2^(b-1).
    /// Reconstruction rails [-F, F-LSB]. F is the negative full-scale magnitude.
    /// The 1..=24 bit bound is a software limit, not an ADC selection.
    pub fn new(bits: u8, full_scale: f64) -> Result<Self, ModelError> {
        if !(1..=24).contains(&bits) || !full_scale.is_finite() || full_scale <= 0.0 {
            return Err(ModelError(
                "quantizer requires 1..=24 bits and finite positive full scale",
            ));
        }
        let step = full_scale / (1_u32 << (bits - 1)) as f64;
        if step == 0.0 || !step.is_finite() {
            return Err(ModelError("quantizer LSB underflow/overflow"));
        }
        Ok(Self {
            bits,
            full_scale,
            step,
        })
    }
    pub fn bits(self) -> u8 {
        self.bits
    }
    pub fn full_scale(self) -> f64 {
        self.full_scale
    }
    pub fn step(self) -> f64 {
        self.step
    }
    pub fn min_code(self) -> i32 {
        -(1_i32 << (self.bits - 1))
    }
    pub fn max_code(self) -> i32 {
        (1_i32 << (self.bits - 1)) - 1
    }
    pub fn lower_rail(self) -> f64 {
        -self.full_scale
    }
    pub fn upper_rail(self) -> f64 {
        self.max_code() as f64 * self.step
    }

    /// Clamp to reconstruction rails, round nearest (half ties away from zero).
    /// Quantization error is bounded by LSB/2 for inputs inside those rails.
    pub fn quantize(self, input: f64) -> Result<QuantizedSample, ModelError> {
        if !input.is_finite() {
            return Err(ModelError("ADC input must be finite"));
        }
        let clipped = input < self.lower_rail() || input > self.upper_rail();
        let bounded = input.clamp(self.lower_rail(), self.upper_rail());
        let code = ((bounded / self.step).round() as i32).clamp(self.min_code(), self.max_code());
        Ok(QuantizedSample {
            code,
            value: code as f64 * self.step,
            clipped,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub enum AdcMode {
    /// No implicit full scale, clipping, or normalization.
    #[default]
    IdealFloat,
    Quantized(IdealQuantizer),
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_codes_ties_and_clipping_rails() {
        let q = IdealQuantizer::new(3, 1.0).unwrap();
        assert_eq!(q.step(), 0.25);
        for (input, code, clipped) in [
            (-2.0, -4, true),
            (-1.0, -4, false),
            (-0.125, -1, false),
            (0.0, 0, false),
            (0.125, 1, false),
            (0.75, 3, false),
            (0.8, 3, true),
            (1.0, 3, true),
        ] {
            let actual = q.quantize(input).unwrap();
            assert_eq!(actual.code, code);
            assert_eq!(actual.value, code as f64 * 0.25);
            assert_eq!(actual.clipped, clipped);
        }
    }

    #[test]
    fn in_range_error_bound_across_bit_depths() {
        for bits in [1, 8, 10, 16, 24] {
            let q = IdealQuantizer::new(bits, 2.0).unwrap();
            for i in 0..1001 {
                let x = q.lower_rail() + (q.upper_rail() - q.lower_rail()) * i as f64 / 1000.0;
                let y = q.quantize(x).unwrap();
                assert!(!y.clipped);
                assert!((x - y.value).abs() <= q.step() / 2.0 + 1e-15);
            }
        }
    }

    #[test]
    fn rejects_invalid_quantizer_and_nonfinite_input() {
        for (bits, fs) in [
            (0, 1.0),
            (25, 1.0),
            (8, 0.0),
            (8, -1.0),
            (8, f64::NAN),
            (8, f64::INFINITY),
            (24, f64::from_bits(1)),
        ] {
            assert!(IdealQuantizer::new(bits, fs).is_err());
        }
        let q = IdealQuantizer::new(8, 1.0).unwrap();
        for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(q.quantize(x).is_err());
        }
    }
}
