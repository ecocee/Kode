use crate::error::InstallerError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageStatus {
    Pending,
    Running,
    Done,
    Failed,
    Skipped,
}

impl StageStatus {
    pub fn label(&self) -> &'static str {
        match self {
            StageStatus::Pending => "PENDING",
            StageStatus::Running => "RUNNING",
            StageStatus::Done => "DONE",
            StageStatus::Failed => "FAILED",
            StageStatus::Skipped => "SKIPPED",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Stage {
    pub name: &'static str,
    pub status: StageStatus,
    pub detail: Option<String>,
}

impl Stage {
    pub fn new(name: &'static str) -> Self {
        Self { name, status: StageStatus::Pending, detail: None }
    }
}

pub struct Pipeline {
    pub stages: Vec<Stage>,
}

impl Pipeline {
    pub fn new(names: &'static [&'static str]) -> Self {
        Self {
            stages: names.iter().map(|n| Stage::new(n)).collect(),
        }
    }

    pub fn set(&mut self, idx: usize, status: StageStatus, detail: Option<String>) {
        if let Some(s) = self.stages.get_mut(idx) {
            s.status = status;
            s.detail = detail;
        }
    }

    pub fn mark_failed(&mut self, idx: usize, err: &InstallerError) {
        self.set(idx, StageStatus::Failed, Some(err.to_string()));
    }

    pub fn overall_percent(&self) -> u64 {
        let total = self.stages.len() as u64;
        if total == 0 {
            return 100;
        }
        let done = self
            .stages
            .iter()
            .filter(|s| s.status == StageStatus::Done || s.status == StageStatus::Skipped)
            .count() as u64;
        done * 100 / total
    }
}
