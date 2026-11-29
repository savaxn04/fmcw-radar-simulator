//! Configurable validation policy, separate from detection and truth association.
use crate::detection::DetectionMetrics;
use radar_model::ModelError;
use serde::Serialize;

pub(crate) fn validate_metrics(metrics: &DetectionMetrics) -> Result<(), ModelError> {
    if [
        metrics.precision,
        metrics.recall,
        metrics.mean_absolute_apparent_range_error_m,
        metrics.mean_absolute_geometric_range_error_m,
        metrics.mean_absolute_velocity_error_m_s,
    ]
    .into_iter()
    .flatten()
    .any(|v| !v.is_finite())
        || metrics.matches.iter().any(|p| {
            !p.apparent_range_error_m.is_finite()
                || !p.geometric_range_error_m.is_finite()
                || !p.velocity_error_m_s.is_finite()
        })
    {
        return Err(ModelError("nonfinite validation metrics"));
    }
    Ok(())
}

/// None disables a check. Range errors refer to apparent range, not compensation.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct ValidationCriteria {
    pub max_absolute_range_error_m: Option<f64>,
    pub max_absolute_velocity_error_m_s: Option<f64>,
    pub allowed_false_positives: Option<usize>,
    pub allowed_missed_targets: Option<usize>,
    pub minimum_precision: Option<f64>,
    pub minimum_recall: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum ValidationFailure {
    MissingGroundTruth,
    UndefinedMetric {
        metric: String,
    },
    AboveMaximum {
        metric: String,
        actual: f64,
        maximum: f64,
    },
    BelowMinimum {
        metric: String,
        actual: f64,
        minimum: f64,
    },
    CountExceeded {
        metric: String,
        actual: usize,
        maximum: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ValidationOutcome {
    pub passed: bool,
    pub failures: Vec<ValidationFailure>,
}

impl ValidationCriteria {
    pub fn validate(&self) -> Result<(), ModelError> {
        for value in [
            self.max_absolute_range_error_m,
            self.max_absolute_velocity_error_m_s,
        ]
        .into_iter()
        .flatten()
        {
            if !value.is_finite() || value < 0.0 {
                return Err(ModelError("error limits must be finite and nonnegative"));
            }
        }
        for value in [self.minimum_precision, self.minimum_recall]
            .into_iter()
            .flatten()
        {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                return Err(ModelError("minimum precision/recall must be in [0,1]"));
            }
        }
        Ok(())
    }
    pub fn evaluate(
        &self,
        metrics: Option<&DetectionMetrics>,
    ) -> Result<ValidationOutcome, ModelError> {
        self.validate()?;
        let mut failures = Vec::new();
        let Some(m) = metrics else {
            return Ok(ValidationOutcome {
                passed: false,
                failures: vec![ValidationFailure::MissingGroundTruth],
            });
        };
        validate_metrics(m)?;
        for (name, actual, maximum) in [
            (
                "false_positives",
                m.false_positives,
                self.allowed_false_positives,
            ),
            (
                "missed_targets",
                m.false_negatives,
                self.allowed_missed_targets,
            ),
        ] {
            if let Some(maximum) = maximum {
                if actual > maximum {
                    failures.push(ValidationFailure::CountExceeded {
                        metric: name.into(),
                        actual,
                        maximum,
                    });
                }
            }
        }
        for (name, actual, minimum) in [
            ("precision", m.precision, self.minimum_precision),
            ("recall", m.recall, self.minimum_recall),
        ] {
            if let Some(minimum) = minimum {
                match actual {
                    None => failures.push(ValidationFailure::UndefinedMetric {
                        metric: name.into(),
                    }),
                    Some(actual) if actual < minimum => {
                        failures.push(ValidationFailure::BelowMinimum {
                            metric: name.into(),
                            actual,
                            minimum,
                        })
                    }
                    _ => (),
                }
            }
        }
        // No matched targets means no error measurement. Requiring an error
        // limit therefore fails explicitly, instead of passing vacuously.
        for (name, actual, maximum) in [
            (
                "absolute_apparent_range_error_m",
                m.matches
                    .iter()
                    .map(|m| m.apparent_range_error_m.abs())
                    .reduce(f64::max),
                self.max_absolute_range_error_m,
            ),
            (
                "absolute_velocity_error_m_s",
                m.matches
                    .iter()
                    .map(|m| m.velocity_error_m_s.abs())
                    .reduce(f64::max),
                self.max_absolute_velocity_error_m_s,
            ),
        ] {
            if let Some(maximum) = maximum {
                match actual {
                    None => failures.push(ValidationFailure::UndefinedMetric {
                        metric: name.into(),
                    }),
                    Some(actual) if actual > maximum => {
                        failures.push(ValidationFailure::AboveMaximum {
                            metric: name.into(),
                            actual,
                            maximum,
                        })
                    }
                    _ => (),
                }
            }
        }
        Ok(ValidationOutcome {
            passed: failures.is_empty(),
            failures,
        })
    }
}
