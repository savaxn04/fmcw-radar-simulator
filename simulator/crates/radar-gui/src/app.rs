use crate::{
    batch_job::BatchJob,
    help,
    input::InputState,
    job::{CompletedRun, JobState, JobStatus},
    plots::{self, View, ViewState},
    report, scenario_file,
    units::{self, Unit, UnitFields},
};
use eframe::egui::{self, Color32};
use radar_validation::{batch::RunOutcome, presets};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Duration,
};

pub struct RadarApp {
    pub input: InputState,
    pub units: UnitFields,
    pub show_configuration: bool,
    scenario_window: bool,
    scenario_path: String,
    scenario_status: Option<String>,
    input_error: bool,
    styled: bool,
    guide_open: bool,
    details_open: bool,
    batch_detail: Option<usize>,
    pub job: JobState,
    pub completed: Option<CompletedRun>,
    pub view: ViewState,
    pub validation: BatchJob,
    scenario_ids: Vec<String>,
    selected_scenario: String,
    texture: Option<egui::TextureHandle>,
    export_path: String,
    batch_export_path: String,
    export_batch: bool,
    export_status: Option<String>,
    export_receiver: Option<Receiver<Result<String, String>>>,
}

fn field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        help::field_label(ui, label);
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(105.0)
                .horizontal_align(egui::Align::RIGHT),
        );
        ui.small(match label {
            "Chirp count" => "chirps",
            "VALID start" | "VALID end" => "index",
            "Noise seed" => "u64",
            "ADC bits" => "bits",
            "Nominal Pfa" => "0 < p < 1",
            "Minimum power" => "rel. power",
            "Relative amplitude" | "Noise sigma" | "ADC full scale" => "rel. IF",
            _ => "bins/side",
        });
    });
}

impl RadarApp {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            input: InputState::load("s7-clean-single")?,
            units: UnitFields::default(),
            show_configuration: true,
            scenario_window: false,
            scenario_path: "my-scenario.json".into(),
            scenario_status: None,
            input_error: false,
            styled: false,
            guide_open: false,
            details_open: false,
            batch_detail: None,
            job: JobState::default(),
            completed: None,
            view: ViewState {
                markers: true,
                truth: true,
                matches: true,
                ..Default::default()
            },
            validation: BatchJob::default(),
            scenario_ids: presets::approved_suite()
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|s| s.id)
                .collect(),
            selected_scenario: "s7-clean-single".into(),
            texture: None,
            export_path: "radar-result.json".into(),
            batch_export_path: "model-validation.json".into(),
            export_batch: false,
            export_status: None,
            export_receiver: None,
        })
    }

    pub fn run(&mut self, ctx: &egui::Context) {
        if self.job.running() {
            return;
        }
        self.input_error = self.input.scenario().is_err();
        let launch = self.input.scenario().and_then(|scenario| {
            let ctx = ctx.clone();
            self.job.start(scenario, move || ctx.request_repaint())
        });
        match launch {
            Ok(()) => {
                self.completed = None;
                self.texture = None;
                self.export_status = None;
                self.export_batch = false;
                self.view.selected = View::RangeDoppler;
            }
            Err(error) => self.job.status = JobStatus::Failed(error),
        }
    }

    pub fn load(&mut self, id: &str) {
        if self.job.running() {
            return;
        }
        match InputState::load(id) {
            Ok(input) => {
                self.input = input;
                self.units = UnitFields::default();
                self.selected_scenario = id.into();
                self.job.status = JobStatus::Idle;
            }
            Err(error) => self.job.status = JobStatus::Failed(error),
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        self.validation.poll();
        if let Some(run) = self.job.poll() {
            self.texture = Some(ctx.load_texture(
                "range-doppler",
                run.plots.image.clone(),
                egui::TextureOptions::NEAREST,
            ));
            self.view.chirp = 0;
            self.view.generation += 1;
            self.completed = Some(run);
        }
        if let Some(rx) = &self.export_receiver {
            let message = match rx.try_recv() {
                Ok(result) => Some(result.unwrap_or_else(|e| e)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some("Export worker disconnected.".into()),
            };
            if let Some(message) = message {
                self.export_status = Some(message);
                self.export_receiver = None;
            }
        }
        if self.job.running() || self.validation.running() || self.export_receiver.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    pub fn open_scenario(&mut self, path: &std::path::Path) -> Result<(), String> {
        let (input, preferences) = scenario_file::open(path)?;
        self.selected_scenario = input.source.id.clone();
        self.input = input;
        self.units = UnitFields::default();
        self.units.preferences = preferences;
        self.completed = None;
        self.texture = None;
        self.job.status = JobStatus::Idle;
        self.show_configuration = true;
        self.view.selected = View::RangeDoppler;
        Ok(())
    }

    fn configuration(&mut self, ui: &mut egui::Ui) {
        ui.heading("Scene & settings");
        ui.horizontal(|ui| {
            if ui.button("Run example").clicked() {
                self.load("s7-clean-single");
                self.run(ui.ctx());
            }
            if ui.button("Run scenario").clicked() {
                self.run(ui.ctx());
            }
        });
        if ui.button("Save / open scenario").clicked() {
            self.scenario_window = true;
        }
        ui.small(
            "Edit inputs, then Run scenario. Run example restores the stationary-target example.",
        );
        ui.separator();
        let mut remove = None;
        for (n, target) in self.input.targets.iter_mut().enumerate() {
            ui.push_id(n, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(format!("Target {}", n + 1));
                    if ui.small_button("Remove").clicked() {
                        remove = Some(n);
                    }
                });
                self.units.field(
                    ui,
                    &format!("target-{n}-range"),
                    "Initial range",
                    &mut target.range,
                    Unit::Metres,
                    units::RANGE,
                );
                self.units.field(
                    ui,
                    &format!("target-{n}-velocity"),
                    "Radial velocity",
                    &mut target.velocity,
                    Unit::Mps,
                    units::VELOCITY,
                );
                field(ui, "Relative amplitude", &mut target.amplitude);
                ui.separator();
            });
        }
        if let Some(n) = remove {
            self.input.targets.remove(n);
            self.units = UnitFields::default();
        }
        if ui.button("Add target").clicked() {
            if let Err(e) = self.input.add_target() {
                self.input_error = true;
                self.job.status = JobStatus::Failed(e);
            }
        }
        ui.add_space(7.0);
        ui.collapsing("Radar & sampling",|ui| {
            let i=&mut self.input;
            self.units.field(ui,"carrier","Carrier frequency",&mut i.carrier,Unit::Ghz,units::FREQUENCY);
            self.units.field(ui,"bandwidth","Sweep bandwidth",&mut i.bandwidth,Unit::Mhz,units::FREQUENCY);
            self.units.field(ui,"ramp","Ramp duration",&mut i.ramp,Unit::Us,units::TIME);
            self.units.field(ui,"pri","Same-slope PRI",&mut i.pri,Unit::Us,units::TIME);
            self.units.field(ui,"sample_rate","Sample rate",&mut i.sample_rate,Unit::Msamples,units::SAMPLING);
            field(ui,"Chirp count",&mut i.chirps);
            if i.source.request.radar.acquisition.valid_range.is_some() {
                field(ui,"VALID start",&mut i.valid_start);field(ui,"VALID end",&mut i.valid_end);
            }
            ui.small("Triangular waveform. Changing inputs creates an exploratory configuration; acceptance limits stay fixed.");
        });
        ui.collapsing("Noise & ADC", |ui| {
            let i = &mut self.input;
            toggle(ui, "Add noise (AWGN)", &mut i.noise_enabled);
            ui.add_enabled_ui(i.noise_enabled, |ui| {
                field(ui, "Noise sigma", &mut i.sigma);
                field(ui, "Noise seed", &mut i.seed);
            });
            toggle(ui, "Quantize ADC", &mut i.quantized);
            ui.add_enabled_ui(i.quantized, |ui| {
                field(ui, "ADC bits", &mut i.bits);
                field(ui, "ADC full scale", &mut i.full_scale);
            });
        });
        ui.collapsing("Detector (CFAR)", |ui| {
            let i = &mut self.input;
            for (label, value) in [
                ("Nominal Pfa", &mut i.pfa),
                ("Minimum power", &mut i.minimum_power),
                ("Training: range", &mut i.training_range),
                ("Training: Doppler", &mut i.training_doppler),
                ("Guard: range", &mut i.guard_range),
                ("Guard: Doppler", &mut i.guard_doppler),
                ("Suppress: range", &mut i.suppression_range),
                ("Suppress: Doppler", &mut i.suppression_doppler),
            ] {
                field(ui, label, value);
            }
            ui.small("Nominal Pfa is a threshold parameter, not calibrated radar performance.");
        });
        ui.collapsing("Example library", |ui| {
            egui::ComboBox::from_id_salt("scenario")
                .selected_text(help::scenario_name(&self.selected_scenario))
                .width(350.0)
                .show_ui(ui, |ui| {
                    for id in &self.scenario_ids {
                        ui.selectable_value(
                            &mut self.selected_scenario,
                            id.clone(),
                            help::scenario_name(id),
                        );
                    }
                });
            if ui.button("Load selected example").clicked() {
                self.load(&self.selected_scenario.clone());
            }
        });
        ui.small("Hover or Tab to an info button. Enter opens its explanation.");
    }

    fn scenario_dialog(&mut self, ctx: &egui::Context) {
        let mut open = self.scenario_window;
        egui::Window::new("Save / open scenario").open(&mut open).default_width(650.0).show(ctx,|ui| {
            ui.horizontal(|ui| {ui.label("Scenario file");help::info(ui,"Scenario file");});
            ui.add(egui::TextEdit::singleline(&mut self.scenario_path).desired_width(f32::INFINITY));
            ui.add_enabled_ui(!self.job.running(),|ui| {ui.horizontal(|ui| {
                if ui.button("Save scenario").clicked() {
                    self.scenario_status=Some(scenario_file::save(std::path::Path::new(self.scenario_path.trim()),&self.input,&self.units.preferences)
                        .map(|_|"Scenario saved. Reopen this file after restarting to restore all inputs.".into()).unwrap_or_else(|e|e));
                }
                if ui.button("Open scenario").clicked() {
                    let path=PathBuf::from(self.scenario_path.trim());
                    self.scenario_status=Some(self.open_scenario(&path).map(|_|"Scenario opened. Choose Run scenario to compute its result.".into()).unwrap_or_else(|e|e));
                }
            });});
            ui.small("Scenario files store inputs. Result reports store completed outputs. Existing files are never overwritten.");
            if let Some(status)=&self.scenario_status{ui.label(status);}
        });
        self.scenario_window = open;
    }

    fn guide(&mut self, ctx: &egui::Context) {
        egui::Window::new("User Guide · Ukrainian")
            .open(&mut self.guide_open)
            .default_width(790.0)
            .default_height(650.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for block in include_str!("../../../USER-GUIDE-uk.md").split("\n\n") {
                        let block = block.trim();
                        if block.starts_with('#') {
                            ui.heading(block.trim_start_matches('#').trim());
                        } else {
                            ui.label(
                                block
                                    .replace("**", "")
                                    .replace('`', "")
                                    .replace("ⓘ", "(i)")
                                    .replace('→', ">"),
                            );
                        }
                        ui.add_space(7.0);
                    }
                });
            });
    }

    pub fn start_batch(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        if let Err(error) = self.validation.start(move || ctx.request_repaint()) {
            self.validation.status = JobStatus::Failed(error);
        }
        self.view.selected = View::Batch;
        self.export_batch = true;
        self.export_status = None;
    }

    fn export(&mut self, ui: &mut egui::Ui) {
        let available = if self.export_batch {
            self.validation.json.is_some()
        } else {
            self.completed.is_some()
        };
        let clicked = ui
            .horizontal(|ui| {
                ui.label("Report file");
                help::info(ui, "Report file");
                ui.add(
                    egui::TextEdit::singleline(if self.export_batch {
                        &mut self.batch_export_path
                    } else {
                        &mut self.export_path
                    })
                    .desired_width(275.0),
                );
                ui.add_enabled(
                    available && self.export_receiver.is_none(),
                    egui::Button::new("Export JSON report"),
                )
                .clicked()
            })
            .inner;
        if clicked {
            let json = if self.export_batch {
                self.validation.json.as_ref().unwrap().clone()
            } else {
                self.completed.as_ref().unwrap().json.clone()
            };
            let path = PathBuf::from(if self.export_batch {
                self.batch_export_path.trim()
            } else {
                self.export_path.trim()
            });
            let (tx, rx) = mpsc::channel();
            let ctx = ui.ctx().clone();
            match std::thread::Builder::new()
                .name("radar-export".into())
                .spawn(move || {
                    let outcome = report::export_new(&path, &json)
                        .map(|_| format!("Exported {}", path.display()));
                    let _ = tx.send(outcome);
                    ctx.request_repaint();
                }) {
                Ok(_) => {
                    self.export_receiver = Some(rx);
                    self.export_status = Some("Exporting…".into());
                }
                Err(e) => self.export_status = Some(format!("Cannot start export: {e}")),
            }
        }
        ui.small("Use a new .json file in an existing folder. Existing files are not replaced.");
        if let Some(message) = &self.export_status {
            ui.label(message);
        }
    }
}
fn toggle(ui: &mut egui::Ui, label: &str, value: &mut bool) {
    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            help::field_label(ui, label);
            ui.checkbox(value, "");
        });
    });
}
fn optional(v: Option<f64>) -> String {
    v.map_or_else(|| "Undefined".into(), |v| format!("{v:.6}"))
}
fn criteria(ui: &mut egui::Ui, c: &radar_validation::criteria::ValidationCriteria) {
    ui.horizontal(|ui| {
        ui.strong("Acceptance limits");
        help::info(ui, "Criteria");
    });
    let limit = |v: Option<f64>| v.map_or_else(|| "Disabled".into(), |x| format!("{x:.6}"));
    help::metric(
        ui,
        "Apparent range error",
        format!("Maximum {} m", limit(c.max_absolute_range_error_m)),
    );
    help::metric(
        ui,
        "Velocity error",
        format!("Maximum {} m/s", limit(c.max_absolute_velocity_error_m_s)),
    );
    help::metric(
        ui,
        "FP",
        c.allowed_false_positives
            .map_or_else(|| "Check disabled".into(), |v| format!("At most {v}")),
    );
    help::metric(
        ui,
        "FN",
        c.allowed_missed_targets
            .map_or_else(|| "Check disabled".into(), |v| format!("At most {v}")),
    );
    help::metric(
        ui,
        "Precision",
        format!("Minimum {}", limit(c.minimum_precision)),
    );
    help::metric(ui, "Recall", format!("Minimum {}", limit(c.minimum_recall)));
}
fn metrics(ui: &mut egui::Ui, run: &CompletedRun) {
    let a = &run.report.aggregate;
    for (label, value) in [
        ("TP", a.true_positives),
        ("FP", a.false_positives),
        ("FN", a.false_negatives),
    ] {
        help::metric(ui, label, value.to_string());
    }
    help::metric(ui, "Precision", optional(a.precision));
    help::metric(ui, "Recall", optional(a.recall));
    for (label, mean, max, unit) in [
        (
            "Apparent range error",
            a.mean_absolute_range_error_m,
            a.max_absolute_range_error_m,
            "m",
        ),
        (
            "Geometric range error",
            a.mean_absolute_geometric_range_error_m,
            a.max_absolute_geometric_range_error_m,
            "m",
        ),
        (
            "Velocity error",
            a.mean_absolute_velocity_error_m_s,
            a.max_absolute_velocity_error_m_s,
            "m/s",
        ),
    ] {
        help::metric(
            ui,
            label,
            format!("Mean {} / max {} {unit}", optional(mean), optional(max)),
        );
    }
    let radar = &run.result.effective_request.radar;
    help::metric(
        ui,
        "Range FFT step",
        format!("{:.6} m", radar.range_bin_spacing_m()),
    );
    help::metric(
        ui,
        "Velocity FFT step",
        format!("{:.6} m/s", radar.velocity_bin_spacing_m_s()),
    );
    let adc = &run.result.adc_metadata;
    help::metric(
        ui,
        "RAW / VALID",
        format!(
            "{} / {} samples per ramp; [{}..{})",
            adc.raw_samples_per_ramp,
            adc.valid_samples_per_ramp,
            adc.valid_start_index,
            adc.valid_end_exclusive
        ),
    );
    help::metric(ui, "Chirp count", adc.same_slope_chirps.to_string());
    help::metric(ui, "Clipped samples", adc.clipped_samples.to_string());
    help::metric(
        ui,
        "Peak input",
        format!("{:.6} relative IF", adc.peak_input_magnitude),
    );
    ui.separator();
    if let RunOutcome::Completed {
        validation,
        criteria: policy,
        ..
    } = &run.report.runs[0].outcome
    {
        if !validation.passed {
            ui.strong("Why criteria were not met");
        }
        for reason in &validation.failures {
            ui.label(help::failure(reason));
        }
        ui.collapsing("Acceptance limits", |ui| criteria(ui, policy));
    }
    ui.small("Errors include matched pairs only. Undefined is not zero. Synthetic results do not establish hardware performance.");
}
fn detections(ui: &mut egui::Ui, run: &CompletedRun) {
    ui.horizontal_wrapped(|ui| {
        help::badge(ui, "Detections", run.result.detection.detections.len());
        help::badge(ui, "Raw CFAR hits", run.result.detection.cfar.hits.len());
        help::badge(
            ui,
            "Evaluated cells",
            run.result.detection.cfar.evaluated_cells,
        );
    });
    egui::ScrollArea::both().show(ui, |ui| {
        egui::Grid::new("detections").striped(true).show(ui, |ui| {
            for label in [
                "Apparent range",
                "Measured velocity",
                "Range bin",
                "Doppler row",
                "Signed bin",
                "Power",
                "CFAR threshold",
                "Effective threshold",
            ] {
                ui.vertical(|ui| {
                    ui.strong(label);
                    help::info(ui, label);
                });
            }
            ui.end_row();
            for d in &run.result.detection.detections {
                for value in [
                    format!("{:.4} m", d.range_m),
                    format!("{:.4} m/s", d.radial_velocity_m_s),
                    d.range_bin.to_string(),
                    d.doppler_row.to_string(),
                    d.signed_doppler_bin.to_string(),
                    format!("{:.5e}", d.power),
                    format!("{:.5e}", d.cfar_threshold),
                    format!("{:.5e}", d.threshold),
                ] {
                    ui.label(value);
                }
                ui.end_row();
            }
        });
    });
}

impl eframe::App for RadarApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.styled {
            help::style(ctx);
            self.styled = true;
        }
        self.poll(ctx);
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("FMCW Radar Simulator");
                ui.separator();
                if ui
                    .selectable_label(self.view.selected != View::Batch, "Simulation")
                    .clicked()
                {
                    self.view.selected = View::RangeDoppler;
                }
                if ui
                    .selectable_label(
                        self.view.selected == View::Batch,
                        "Model validation — 20 scenarios",
                    )
                    .clicked()
                {
                    self.view.selected = View::Batch;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.menu_button("Help", |ui| {
                        if ui.button("User Guide").clicked() {
                            self.guide_open = true;
                            ui.close();
                        }
                    });
                });
            });
        });
        if self.view.selected != View::Batch {
            egui::SidePanel::left("configuration")
                .default_width(452.0)
                .min_width(440.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.add_enabled_ui(!self.job.running(), |ui| self.configuration(ui));
                    });
                });
        }
        egui::CentralPanel::default().show(ctx,|ui| {
            self.export_batch=self.view.selected==View::Batch;
            if self.export_batch {
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.validation.running(),egui::Button::new("Run model validation")).clicked(){self.start_batch(ctx);}
                    ui.label("Fixed examples, seeds and acceptance limits. Scene edits do not affect this suite.");
                });
                if self.validation.report.is_some() {ui.group(|ui|self.export(ui));}
                batch_results(ui,&self.validation,&mut self.batch_detail);return;
            }
            match &self.job.status {
                JobStatus::Running=>{ui.horizontal(|ui|{ui.spinner();ui.label("Simulation running…");});},
                JobStatus::Completed=>{ui.colored_label(Color32::LIGHT_GREEN,"Simulation completed");},
                JobStatus::Failed(e)=>{ui.colored_label(Color32::LIGHT_RED,if self.input_error {"Input error"}else{"Simulation error"});ui.label(e);},
                JobStatus::Idle=>(),
            }
            let Some(run)=&self.completed else {
                ui.add_space(25.0);ui.heading("Start with one stationary target");
                ui.label("Choose Run example on the left to simulate a target at 100 m without noise.");
                ui.label("24.125 GHz carrier · 175 MHz bandwidth · 50 us ramp · 110 us PRI · 50 MS/s");
                ui.add_space(15.0);ui.label("For your own scene, edit the targets or open a scenario file, then choose Run scenario.");
                ui.small("Synthetic signal model. No hardware performance is measured.");return;
            };
            ui.heading(help::scenario_name(&run.scenario.id));
            let a=&run.report.aggregate;
            ui.horizontal_wrapped(|ui| {
                help::badge(ui,"TP",a.true_positives);help::badge(ui,"FP",a.false_positives);help::badge(ui,"FN",a.false_negatives);
                if let RunOutcome::Completed{validation,..}=&run.report.runs[0].outcome {
                    ui.colored_label(if validation.passed{Color32::LIGHT_GREEN}else{Color32::YELLOW},if validation.passed{"All criteria met"}else{"Criteria not met"});help::info(ui,"Criteria");
                }
                if ui.button("Metrics & criteria").clicked(){self.details_open=true;}
            });
            ui.small("Completed-run snapshot. Input edits apply to the next run.");
            ui.collapsing("Export result",|ui|self.export(ui));
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.view.selected,View::RangeDoppler,"Range–velocity map");
                ui.selectable_value(&mut self.view.selected,View::Range,"Range spectrum");
                ui.selectable_value(&mut self.view.selected,View::Adc,"ADC samples");
                ui.selectable_value(&mut self.view.selected,View::Detections,"Detections");
            });
            if self.view.selected==View::RangeDoppler {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.view.truth,"Model targets");help::info(ui,"Model targets");
                    ui.checkbox(&mut self.view.markers,"Detections");help::info(ui,"Detections");
                    ui.checkbox(&mut self.view.matches,"Match lines");help::info(ui,"Match lines");
                });
                ui.small("Diamond: matched target · cross: missed target · circle: TP · square: FP · line: validator match");
            }
            let run=self.completed.as_ref().unwrap();
            match self.view.selected {
                View::Adc=>plots::adc(ui,&run.plots,&mut self.view,&run.result),
                View::Range=>plots::range(ui,&run.plots,&mut self.view),
                View::RangeDoppler=>{if let Some(texture)=&self.texture {plots::range_doppler(ui,&run.plots,texture,&self.view,&run.result);}},
                View::Detections=>detections(ui,run),View::Batch=>unreachable!(),
            }
        });
        self.scenario_dialog(ctx);
        self.guide(ctx);
        egui::Window::new("Metrics & criteria")
            .open(&mut self.details_open)
            .default_width(760.0)
            .default_height(600.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if let Some(run) = &self.completed {
                        metrics(ui, run);
                    }
                });
            });
        if let Some(n) = self.batch_detail {
            let mut open = true;
            egui::Window::new("Validation details")
                .open(&mut open)
                .default_width(720.0)
                .show(ctx, |ui| {
                    if let Some(report) = &self.validation.report {
                        let run = &report.runs[n];
                        ui.heading(help::scenario_name(&run.scenario_id));
                        match &run.outcome {
                            RunOutcome::Completed {
                                validation,
                                criteria: policy,
                                summary,
                                ..
                            } => {
                                for failure in &validation.failures {
                                    ui.label(help::failure(failure));
                                }
                                if validation.passed {
                                    ui.label("Every configured acceptance criterion was met.");
                                }
                                if let Some(m) = &summary.metrics {
                                    help::metric(ui, "Precision", optional(m.precision));
                                    help::metric(ui, "Recall", optional(m.recall));
                                }
                                ui.separator();
                                criteria(ui, policy);
                            }
                            RunOutcome::ExecutionFailed { error } => {
                                ui.label(error);
                            }
                        }
                    }
                });
            if !open {
                self.batch_detail = None;
            }
        }
        help::explanation_window(ctx);
    }
}
fn batch_results(ui: &mut egui::Ui, batch: &BatchJob, detail: &mut Option<usize>) {
    ui.heading("Model validation — 20 scenarios");
    if let JobStatus::Failed(e) = &batch.status {
        ui.colored_label(Color32::LIGHT_RED, e);
    }
    let Some(report) = &batch.report else {
        if batch.running() {
            ui.label(format!(
                "Running: {} / {} completed",
                batch.progress.0, batch.progress.1
            ));
        } else {
            ui.label("Run the fixed model-validation suite to compare its results with the accepted baseline.");
        }
        return;
    };
    let a = &report.aggregate;
    ui.horizontal_wrapped(|ui| {
        help::badge(
            ui,
            "Criteria met",
            format!("{} / {}", a.passed_runs, a.run_count),
        );
        help::badge(ui, "Execution errors", a.execution_failed_runs);
        help::badge(ui, "TP", a.true_positives);
        help::badge(ui, "FP", a.false_positives);
        help::badge(ui, "FN", a.false_negatives);
    });
    ui.small("Batch finished. Unmet criteria and execution errors remain visible. Choose a scenario name for details.");
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.spacing_mut().button_padding.y = 1.0;
        egui::Grid::new("validation-table")
            .striped(true)
            .min_col_width(70.0)
            .show(ui, |ui| {
                ui.strong("Scenario");
                ui.strong("Criteria");
                for label in ["TP", "FP", "FN"] {
                    ui.horizontal(|ui| {
                        ui.strong(label);
                        help::info(ui, label);
                    });
                }
                ui.end_row();
                for (n, run) in report.runs.iter().enumerate() {
                    if ui.button(help::scenario_name(&run.scenario_id)).clicked() {
                        *detail = Some(n);
                    }
                    match &run.outcome {
                        RunOutcome::Completed {
                            summary,
                            validation,
                            ..
                        } => {
                            ui.colored_label(
                                if validation.passed {
                                    Color32::LIGHT_GREEN
                                } else {
                                    Color32::YELLOW
                                },
                                if validation.passed { "Met" } else { "Not met" },
                            );
                            if let Some(m) = &summary.metrics {
                                ui.label(m.true_positives.to_string());
                                ui.label(m.false_positives.to_string());
                                ui.label(m.false_negatives.to_string());
                            } else {
                                ui.label("—");
                                ui.label("—");
                                ui.label("—");
                            }
                        }
                        RunOutcome::ExecutionFailed { .. } => {
                            ui.colored_label(Color32::LIGHT_RED, "Execution error");
                            ui.label("—");
                            ui.label("—");
                            ui.label("—");
                        }
                    }
                    ui.end_row();
                }
            });
    });
}
