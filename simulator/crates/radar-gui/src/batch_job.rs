//! Background orchestration of unchanged presets; all metrics remain in the core.
use crate::job::JobStatus;
use radar_validation::{
    batch::{aggregate, run_batch, BatchReport, RunReport},
    presets,
};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::mpsc::{self, Receiver, TryRecvError},
};

enum Message {
    Progress(usize, usize),
    Finished(Result<Box<BatchReport>, String>),
}

#[derive(Default)]
pub struct BatchJob {
    pub status: JobStatus,
    pub progress: (usize, usize),
    pub report: Option<BatchReport>,
    pub json: Option<String>,
    receiver: Option<Receiver<Message>>,
}

/// Calls the existing runner for each preset to expose progress without retaining
/// sample arrays. Report ordering, settings, seeds and aggregation are unchanged.
pub fn execute(mut progress: impl FnMut(usize, usize)) -> Result<BatchReport, String> {
    let cases = presets::approved_suite().map_err(|e| e.to_string())?;
    let mut runs: Vec<RunReport> = Vec::with_capacity(cases.len());
    progress(0, cases.len());
    for (index, case) in cases.iter().enumerate() {
        let mut one =
            run_batch("s7-dd019", std::slice::from_ref(case)).map_err(|e| e.to_string())?;
        let mut run = one.runs.remove(0);
        run.run_index = index;
        runs.push(run);
        progress(index + 1, cases.len());
    }
    Ok(BatchReport {
        schema_version: 1,
        engine_version: env!("CARGO_PKG_VERSION").into(),
        batch_id: "s7-dd019".into(),
        aggregate: aggregate(&runs),
        runs,
    })
}

impl BatchJob {
    pub fn running(&self) -> bool {
        self.receiver.is_some()
    }

    pub fn start(&mut self, repaint: impl Fn() + Send + 'static) -> Result<(), String> {
        if self.running() {
            return Err("A validation batch is already running.".into());
        }
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("radar-batch".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    execute(|done, total| {
                        let _ = tx.send(Message::Progress(done, total));
                        repaint();
                    })
                }))
                .unwrap_or_else(|_| {
                    Err("Batch worker panicked; restore a preset and retry.".into())
                });
                let _ = tx.send(Message::Finished(result.map(Box::new)));
                repaint();
            })
            .map_err(|e| format!("Cannot start batch worker: {e}"))?;
        self.receiver = Some(rx);
        self.status = JobStatus::Running;
        self.progress = (0, 20);
        self.report = None;
        self.json = None;
        Ok(())
    }

    pub fn poll(&mut self) {
        while let Some(rx) = &self.receiver {
            match rx.try_recv() {
                Ok(Message::Progress(done, total)) => self.progress = (done, total),
                Ok(Message::Finished(result)) => {
                    self.receiver = None;
                    match result.and_then(|report| {
                        let json = report.to_json().map_err(|e| e.to_string())?;
                        Ok((report, json))
                    }) {
                        Ok((report, json)) => {
                            self.report = Some(*report);
                            self.json = Some(json);
                            self.status = JobStatus::Completed;
                        }
                        Err(e) => self.status = JobStatus::Failed(e),
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.receiver = None;
                    self.status = JobStatus::Failed("Batch worker disconnected.".into());
                }
            }
        }
    }
}
