use crate::{plots::PlotCache, report};
use radar_validation::{
    batch::{BatchReport, Scenario},
    engine::{SimulationEngine, SimulationResult},
};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

pub struct CompletedRun {
    pub scenario: Scenario,
    pub result: SimulationResult,
    pub report: BatchReport,
    pub json: String,
    pub plots: PlotCache,
}

pub fn execute(scenario: Scenario) -> Result<CompletedRun, String> {
    let result = SimulationEngine
        .run(&scenario.request)
        .map_err(|e| format!("Simulation rejected: {e}. Check radar, target and CFAR settings."))?;
    let report = report::from_result(&scenario, &result)?;
    let json = report
        .to_json()
        .map_err(|e| format!("Result serialization: {e}"))?;
    let plots = PlotCache::new(&result)?;
    Ok(CompletedRun {
        scenario,
        result,
        report,
        json,
        plots,
    })
}

#[derive(Debug, PartialEq, Eq, Default)]
pub enum JobStatus {
    #[default]
    Idle,
    Running,
    Completed,
    Failed(String),
}

#[derive(Default)]
pub struct JobState {
    pub status: JobStatus,
    receiver: Option<Receiver<Result<CompletedRun, String>>>,
}
impl JobState {
    pub fn running(&self) -> bool {
        self.receiver.is_some()
    }

    pub fn start(
        &mut self,
        scenario: Scenario,
        repaint: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        if self.running() {
            return Err("A simulation is already running.".into());
        }
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("radar-simulation".into())
            .spawn(move || {
                let result =
                    catch_unwind(AssertUnwindSafe(|| execute(scenario))).unwrap_or_else(|_| {
                        Err("Simulation worker panicked. Restore a preset and retry.".into())
                    });
                let _ = tx.send(result);
                repaint();
            })
            .map_err(|e| format!("Cannot start simulation worker: {e}"))?;
        self.receiver = Some(rx);
        self.status = JobStatus::Running;
        Ok(())
    }

    pub fn poll(&mut self) -> Option<CompletedRun> {
        let outcome = match self.receiver.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Err("Simulation worker disconnected. Retry with a preset.".into())
            }
        };
        self.receiver = None;
        match outcome {
            Ok(run) => {
                self.status = JobStatus::Completed;
                Some(run)
            }
            Err(error) => {
                self.status = JobStatus::Failed(error);
                None
            }
        }
    }
}
