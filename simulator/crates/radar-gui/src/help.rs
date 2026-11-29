//! Presentation-only vocabulary and accessible explanations; no DSP or policy.
use eframe::egui::{self, Align, FontFamily, FontId, TextStyle};
use radar_validation::criteria::ValidationFailure;

pub fn style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    // One proportional family, exactly three application text levels.
    for (kind, size) in [
        (TextStyle::Heading, 21.0),
        (TextStyle::Body, 15.0),
        (TextStyle::Button, 15.0),
        (TextStyle::Monospace, 15.0),
        (TextStyle::Small, 13.0),
    ] {
        style
            .text_styles
            .insert(kind, FontId::new(size, FontFamily::Proportional));
    }
    style.spacing.item_spacing = egui::vec2(8.0, 7.0);
    style.spacing.button_padding = egui::vec2(9.0, 5.0);
    style.visuals.override_text_color = Some(egui::Color32::from_rgb(220, 225, 232));
    ctx.set_style(style);
}

pub fn text(label: &str) -> &'static str {
    match label {
        "Map cursor" => "Nearest FFT cell to the cursor: apparent range in m, radial velocity in m/s, zero-based Doppler row and range-bin index, normalized coefficient power, and its display value in dB. This cell readout is not a target detection. The plotted dB scale has a display floor.",
        "Initial range" => "Distance to the target at simulation start, in m or km. Increasing it delays the echo and moves its peak along the range axis. The map uses the validator's expected apparent range, which can differ for a moving target.",
        "Radial velocity" => "Motion along the line of sight, in m/s or km/h. Positive means receding; negative means approaching. Changing it shifts Doppler and can also bias apparent range.",
        "Relative amplitude" => "Dimensionless echo amplitude in relative IF units. Increasing it strengthens this target relative to noise and other targets. It is not calibrated received power or radar cross section.",
        "Carrier frequency" => "Reference frequency in Hz, kHz, MHz or GHz. It determines the wavelength used to convert Doppler frequency to radial velocity. Changing the carrier changes velocity calibration and unambiguous velocity.",
        "Sweep bandwidth" => "Frequency excursion over one ramp, in Hz, kHz, MHz or GHz. Together with ramp duration it sets chirp slope. A wider bandwidth generally gives finer range bins for the same usable fraction of the ramp.",
        "Ramp duration" => "Duration of one rising or falling frequency ramp, in us, ms or s. With sample rate it sets the RAW sample count; with bandwidth it sets the chirp slope. Changing it does not silently change the explicit VALID indices.",
        "Same-slope PRI" => "Time between starts of two ramps with the same slope, in us, ms or s. It sets slow-time sampling, velocity-bin spacing and unambiguous velocity. In the triangular model, turnaround hold = PRI/2 minus ramp duration.",
        "Sample rate" => "ADC samples per second (S/s, kS/s or MS/s). RAW samples per ramp = sample rate times ramp duration. Increasing it samples faster and changes the range axis; the explicit VALID crop must remain physically valid.",
        "Chirp count" => "Number of same-slope ramps processed in one coherent interval, an integer count. More chirps increase processing time and usually make Doppler bins finer. The approved example uses 64 same-slope chirps (128 physical ramps).",
        "VALID start" => "Zero-based first sample included in the FFT, an integer RAW sample index. Increasing it discards more of the start of each ramp. The approved crop begins at index 340; original physical timestamps are retained.",
        "VALID end" => "Exclusive end of the FFT crop, an integer RAW sample index. Sample at this index is not used. The approved [340,2490) crop contains 2150 samples from 2500 RAW samples. Shortening the usable record changes FFT-bin spacing.",
        "Add noise (AWGN)" => "Enable additive white Gaussian noise before ADC quantization. It uses the entered sigma and seed. Enabling it can cause missed targets and false detections; disabling it removes this noise model.",
        "Noise sigma" => "Standard deviation of Gaussian noise in relative IF amplitude units. Increasing it reduces input signal-to-noise ratio for unchanged target amplitudes, usually making detection harder.",
        "Noise seed" => "Unsigned 64-bit integer selecting the deterministic noise sequence. The same seed and all the same inputs reproduce the same samples; changing it changes the realization, not sigma.",
        "Quantize ADC" => "Enable an ideal uniform ADC quantizer. Bit depth and full scale control quantization error and clipping. Disabling it retains ideal floating-point ADC samples.",
        "ADC bits" => "Integer bit depth from 1 to 24 bits. More bits give a finer quantization step for the same full scale. They do not prevent clipping when the input exceeds full scale.",
        "ADC full scale" => "Input amplitude limit in relative IF units. Increasing it accommodates larger signals but increases quantization step at fixed bit depth. Inputs beyond the quantizer limits are clipped.",
        "Nominal Pfa" => "Dimensionless nominal false-alarm probability used in the CA-CFAR threshold formula; strictly between 0 and 1. A smaller value raises the threshold under its noise assumptions. It is not a measured or calibrated false-alarm probability of this windowed radar map.",
        "Minimum power" => "Lower power floor for accepting a detection, in squared map-coefficient units. Raising it rejects weaker peaks, including some noise peaks and potentially real weak targets.",
        "Training: range" | "Training: Doppler" => "Number of training cells per side beyond the guard region, in range or Doppler bins. These cells estimate local background power. A larger region averages more background but may include other targets; Doppler wraps and range does not.",
        "Guard: range" | "Guard: Doppler" => "Number of guard cells per side, in range or Doppler bins. They are excluded from the CFAR background estimate to reduce contamination by the tested peak. Increasing the guard region excludes more neighboring samples.",
        "Suppress: range" | "Suppress: Doppler" => "Radius in range or Doppler bins for removing weaker neighboring peaks after CFAR. Increasing it reduces duplicate detections but can merge close targets. It is an extraction setting, separate from guard cells.",
        "TP" => "True positives: detections matched one-to-one to model targets within the validator's range and velocity gates. A count of matched pairs, not a probability.",
        "FP" => "False positives: extracted detections with no matched model target. This is an observed count for this scene and seed, not a calibrated Pfa.",
        "FN" => "False negatives: model targets without a matched detection. A missed target contributes to FN and does not contribute a matched error measurement.",
        "Precision" => "TP / (TP + FP): the fraction of detections that match targets. Dimensionless, from 0 to 1. Undefined when there are no detections.",
        "Recall" => "TP / (TP + FN): the fraction of model targets found. Dimensionless, from 0 to 1. Undefined when there are no model targets. Recall on one scene is not a statistical estimate of detection probability Pd.",
        "Apparent range" | "Apparent range error" => "Uncompensated range coordinate inferred from beat frequency, in metres. Motion can shift it from geometric range. Error is detected apparent range minus the validator's expected apparent range; displayed mean/max errors are absolute values over matched pairs only.",
        "Geometric range error" => "Error relative to the model's physical target distance at the validator's reference time, in metres. The detection itself is an uncompensated apparent-range estimate. Mean/max absolute errors include matched pairs only.",
        "Velocity error" => "Detected minus expected radial velocity, in m/s. Displayed mean and maximum are absolute errors over matched pairs only; missed targets are not assigned zero error.",
        "Range FFT step" | "Velocity FFT step" => "Spacing between adjacent FFT bins, in metres or m/s. This is not guaranteed two-target resolution: windowing, noise, target amplitudes and peak suppression also affect separation.",
        "Clipped samples" => "Count of ADC input samples outside the ideal quantizer's representable limits. Nonzero clipping distorts the recorded waveform. With ideal floating-point ADC, this quantizer clipping is absent.",
        "Peak input" => "Largest absolute input amplitude before ADC quantization, in relative IF units. Compare it with ADC full scale to understand clipping risk; it is not calibrated RF power.",
        "RAW / VALID" => "RAW is the full sampled ramp; VALID is the explicit subset supplied to the FFT. Counts are samples per ramp. Discarded samples can be inspected but are not processed by FFT.",
        "Criteria met" => "Number of scenarios meeting every configured acceptance criterion, divided by all scenarios. Unmet criteria are valid computed outcomes. This fraction is not Pd or hardware reliability.",
        "Execution errors" => "Number of runs that did not produce a completed simulation result. Distinct from a completed run whose detection metrics fail acceptance criteria.",
        "Completed runs" => "Number of scenarios that produced a simulation result. Completion alone does not imply that acceptance criteria were met.",
        "Criteria not met" => "Completed outcomes or execution failures that do not meet all acceptance criteria. Inspect reasons for each run; changing the UI never changes the thresholds.",
        "Criteria" => "Acceptance limits inherited from the base scenario. Range and velocity limits use maximum absolute matched errors. Allowed FP/FN and minimum precision/recall are separate checks. A disabled check imposes no limit.",
        "Detections" => "Consolidated peaks remaining after CFAR, minimum-power filtering and neighborhood suppression. Counts can differ from raw CFAR hits. Circles mark matched detections; squares mark unmatched detections (FP).",
        "Raw CFAR hits" => "Number of map cells passing the local CFAR threshold before power-floor filtering and peak suppression. These are not all final detections or false alarms.",
        "Evaluated cells" => "Number of map cells tested by CFAR. Range edges without a complete training window are skipped; Doppler is periodic.",
        "Power" => "Squared magnitude of a complex range-Doppler coefficient, in relative linear power units. Detection operates on this linear value, not the clipped display colour.",
        "CFAR threshold" => "Local CFAR decision threshold in relative linear power units, derived from training-cell background power and nominal Pfa.",
        "Effective threshold" => "Effective threshold for the displayed detection, including the configured minimum-power floor, in relative linear power units.",
        "Range bin" => "Zero-based range FFT bin index of this detection. Its physical coordinate is the apparent-range axis value, in metres.",
        "Doppler row" => "Zero-based row index in the shifted Doppler map. Rows are ordered from negative to positive radial velocity.",
        "Signed bin" => "Signed Doppler FFT index relative to zero velocity; negative means approaching in this model. It is an index, not m/s.",
        "Measured velocity" => "Estimated signed radial velocity in m/s. Positive means receding, negative means approaching. Its error is evaluated against the model target only when a match exists.",
        "Model targets" => "Validator reference coordinates: expected apparent range in metres and radial velocity in m/s. Diamonds indicate matched targets; crosses indicate misses (FN). Turning this overlay off does not change any result.",
        "Match lines" => "Lines connect the one-to-one associations selected by the validator. Near-coincident markers may hide a short line; the positions are not artificially offset. Both target and detection overlays must be visible.",
        "Colour scale" => "Relative power = 10 log10(|coefficient| squared), in dB relative to unit coefficient power. Colours saturate below -120 dB and above +20 dB; CFAR uses the original linear values. This is not dBm.",
        "Chirp index" => "Zero-based same-slope chirp index to inspect. It selects an existing ADC record or range spectrum and does not rerun the simulation.",
        "Sample index" => "Zero-based RAW ADC sample to inspect. The VALID interval identifies whether the sample was included in the FFT.",
        "ADC sample" => "Selected real ADC output in relative IF amplitude units, plus its quantized integer code when enabled. VALID membership tells whether the FFT uses it.",
        "Sample time" => "Fast time is measured from ramp start in microseconds. Physical time in seconds adds the original chirp start epoch; cropping does not reset that epoch.",
        "Report file" => "Destination for the completed result report (JSON schema 1). An existing file is refused. Relative paths use the launch working directory, which the shortcut sets to the unpacked application folder.",
        "Scenario file" => "Path to the independent version-1 scenario JSON document. It stores editable inputs, phases, noise seed, ADC, VALID, CFAR and unit preferences. Open restores inputs; Run scenario computes a result. Existing files are not overwritten.",
        _ => "Explanation unavailable for this label.",
    }
}

pub fn info(ui: &mut egui::Ui, label: &str) {
    let explanation = text(label);
    let r = ui.add_sized([23.0, 23.0], egui::Button::new("i").frame(false));
    ui.painter().circle_stroke(
        r.rect.center(),
        9.0,
        egui::Stroke::new(
            if r.has_focus() { 2.0 } else { 1.0 },
            ui.visuals().text_color(),
        ),
    );
    r.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("About {label}"))
    });
    if r.has_focus() {
        r.show_tooltip_text(explanation);
    }
    if r.clicked() {
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new("open-explanation"),
                Some((label.to_string(), explanation.to_string())),
            )
        });
    }
    r.on_hover_text(explanation);
}

pub fn field_label(ui: &mut egui::Ui, label: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(164.0, 25.0),
        egui::Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(164.0);
            ui.label(label);
        },
    );
    info(ui, label);
}

pub fn metric(ui: &mut egui::Ui, label: &str, value: impl Into<String>) {
    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            ui.add_sized([225.0, 25.0], egui::Label::new(label));
            info(ui, label);
            ui.label(value.into());
        });
    });
}

pub fn badge(ui: &mut egui::Ui, label: &str, value: impl std::fmt::Display) {
    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            ui.strong(format!("{label}  {value}"));
            info(ui, label);
        });
    });
}

pub fn explanation_window(ctx: &egui::Context) {
    let id = egui::Id::new("open-explanation");
    if let Some((label, text)) = ctx
        .data(|d| d.get_temp::<Option<(String, String)>>(id))
        .flatten()
    {
        let mut open = true;
        egui::Window::new(format!("About {label}")).id(id).open(&mut open).default_width(440.0).show(ctx,|ui|{ui.label(text);ui.small("Tab focuses an info button. Enter or Space opens this explanation. Escape closes it.");});
        if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.data_mut(|d| d.insert_temp::<Option<(String, String)>>(id, None));
        }
    }
}

pub fn scenario_name(id: &str) -> String {
    match id.strip_prefix("s7-").unwrap_or(id) {
        "clean-single" => "Single stationary target",
        "separated" => "Separated targets",
        "same-range" => "Targets at the same range",
        "similar-velocity" => "Similar target velocities",
        "unequal-amplitude" => "Strong and weak targets",
        "noisy" => "Targets with noise",
        "quantized-noisy" => "Noise and ADC quantization",
        "nearby" => "Nearby targets",
        "low-snr" => "Low signal-to-noise ratio",
        "noise-only" => "Noise without targets",
        "stationary-10m" => "Stationary target at 10 m",
        "stationary-1000m" => "Stationary target at 1000 m",
        "positive-velocity" => "Receding target",
        "negative-velocity" => "Approaching target",
        "positive-envelope" => "Maximum receding velocity",
        "negative-envelope" => "Maximum approaching velocity",
        "adjacent-range" => "Adjacent range bins",
        "adjacent-doppler" => "Adjacent Doppler bins",
        "near-threshold" => "Target near detection threshold",
        "empty" => "Empty scene",
        _ => "Custom scenario",
    }
    .into()
}

pub fn failure(reason: &ValidationFailure) -> String {
    let name = |s: &str| match s {
        "false_positives" => "False detections (FP)",
        "missed_targets" => "Missed targets (FN)",
        "precision" => "Precision",
        "recall" => "Recall",
        "absolute_apparent_range_error_m" => "Maximum apparent-range error (m)",
        "absolute_velocity_error_m_s" => "Maximum velocity error (m/s)",
        _ => "Metric",
    };
    match reason {
        ValidationFailure::MissingGroundTruth => {
            "No model reference is available to validate this result.".into()
        }
        ValidationFailure::UndefinedMetric { metric } => format!(
            "{} cannot be evaluated: no applicable targets, detections or matched pairs.",
            name(metric)
        ),
        ValidationFailure::AboveMaximum {
            metric,
            actual,
            maximum,
        } => format!(
            "{} is {actual:.6}; the allowed maximum is {maximum:.6}.",
            name(metric)
        ),
        ValidationFailure::BelowMinimum {
            metric,
            actual,
            minimum,
        } => format!(
            "{} is {actual:.6}; at least {minimum:.6} is required.",
            name(metric)
        ),
        ValidationFailure::CountExceeded {
            metric,
            actual,
            maximum,
        } => format!(
            "{}: {actual} observed; at most {maximum} allowed.",
            name(metric)
        ),
    }
}
