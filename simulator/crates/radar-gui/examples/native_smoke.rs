//! Real native-window smoke: runs the production app/worker, visits every view,
//! exports the completed result, then closes. No coordinate-driven UI automation.
use eframe::{egui, App};
use radar_gui::{app::RadarApp, job::JobStatus, plots::View, report};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

struct Smoke {
    app: RadarApp,
    start: Instant,
    launched: bool,
    frames: usize,
    screenshots: usize,
    output: PathBuf,
    batch: bool,
    batch_started: bool,
    batch_frames: usize,
    invalid: bool,
    outcome: Arc<Mutex<Option<Result<(), String>>>>,
}
impl App for Smoke {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.outcome.lock().unwrap().is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        ctx.input(|input| {
            for event in &input.events {
                if let egui::Event::Screenshot {
                    image, user_data, ..
                } = event
                {
                    let name = user_data
                        .data
                        .as_ref()
                        .and_then(|v| v.downcast_ref::<String>())
                        .unwrap();
                    let path = self.output.with_file_name(format!(
                        "{}-{name}.png",
                        self.output.file_stem().unwrap().to_string_lossy()
                    ));
                    let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                    image::save_buffer(
                        path,
                        &bytes,
                        image.width() as u32,
                        image.height() as u32,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                    self.screenshots += 1;
                }
            }
        });
        if !self.launched {
            self.app.run(ctx);
            self.launched = true;
        }
        self.app.update(ctx, frame);
        let finish = if self.start.elapsed() > Duration::from_secs(180) {
            Some(Err("Native smoke timed out".into()))
        } else if let JobStatus::Failed(error) = &self.app.job.status {
            if self.invalid {
                self.frames += 1;
                if self.frames == 3 {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(
                        "invalid-input".to_owned(),
                    )));
                }
                if self.screenshots == 1 {
                    Some(report::export_new(
                        &self.output,
                        &serde_json::json!({"expected_rejection":true,"error":error}).to_string(),
                    ))
                } else {
                    None
                }
            } else {
                Some(Err(error.clone()))
            }
        } else if self.batch_started {
            if let JobStatus::Failed(error) = &self.app.validation.status {
                Some(Err(error.clone()))
            } else if self.app.validation.report.is_some() {
                self.batch_frames += 1;
                if self.batch_frames == 3 {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(
                        "batch".to_owned(),
                    )));
                }
                if self.screenshots == 5 {
                    let batch_path = self.output.with_file_name(format!(
                        "{}-batch.json",
                        self.output.file_stem().unwrap().to_string_lossy()
                    ));
                    Some(
                        report::export_new(&batch_path, self.app.validation.json.as_ref().unwrap())
                            .and_then(|_| {
                                report::export_new(
                                    &self.output,
                                    &self.app.completed.as_ref().unwrap().json,
                                )
                            }),
                    )
                } else {
                    None
                }
            } else {
                None
            }
        } else if self.app.completed.is_some() {
            self.frames += 1;
            let views = [
                (View::Adc, "adc"),
                (View::Range, "range"),
                (View::RangeDoppler, "range-doppler"),
                (View::Detections, "detections"),
            ];
            let stage = ((self.frames - 1) / 4).min(3);
            self.app.view.selected = views[stage].0;
            if self.frames % 4 == 3 && self.frames < 16 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(
                    views[stage].1.to_owned(),
                )));
            }
            if self.frames >= 16 && self.screenshots == 4 {
                if self.batch {
                    self.app.start_batch(ctx);
                    self.batch_started = true;
                    None
                } else {
                    Some(report::export_new(
                        &self.output,
                        &self.app.completed.as_ref().unwrap().json,
                    ))
                }
            } else {
                None
            }
        } else {
            None
        };
        if let Some(result) = finish {
            *self.outcome.lock().unwrap() = Some(result);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = std::env::args_os().nth(1).ok_or(
        "usage: native_smoke <new-output.json> [backend-scenario-id] [--batch] [--invalid]",
    )?;
    let mut radar_app = RadarApp::new()?;
    if let Some(id) = std::env::args().nth(2) {
        radar_app.load(&id);
        if let JobStatus::Failed(error) = &radar_app.job.status {
            return Err(error.clone().into());
        }
    }
    let batch = std::env::args().any(|a| a == "--batch");
    let mut args = std::env::args_os();
    while let Some(arg) = args.next() {
        if arg == "--scenario-file" {
            radar_app.open_scenario(std::path::Path::new(
                &args.next().ok_or("missing scenario path")?,
            ))?;
        }
    }
    let invalid = std::env::args().any(|a| a == "--invalid");
    if invalid {
        radar_app.input.carrier = "0".into();
    }
    let outcome = Arc::new(Mutex::new(None));
    let app = Smoke {
        app: radar_app,
        start: Instant::now(),
        launched: false,
        frames: 0,
        screenshots: 0,
        output: output.into(),
        batch,
        batch_started: false,
        batch_frames: 0,
        invalid,
        outcome: outcome.clone(),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1360.0, 900.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "FMCW Radar Simulator",
        options,
        Box::new(|_| Ok(Box::new(app))),
    )?;
    outcome
        .lock()
        .unwrap()
        .take()
        .ok_or("Window closed before smoke completed")??;
    println!(
        "Native production UI/worker smoke and export: PASS (see requested mode and screenshots)"
    );
    Ok(())
}
