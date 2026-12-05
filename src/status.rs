//! status.json: what `run` wrote after its last cycle.
use crate::cycle::CycleReport;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Status {
    pub pid: u32,
    pub started: u64,
    pub last_cycle: u64,
    pub next_cycle: u64,
    pub report: CycleReport,
}

impl Status {
    /// Write `<state>/status.json` (temp file and rename).
    pub fn save(&self, state: &Path) -> Result<()> {
        crate::apply::write_if_changed(&state.join("status.json"), &serde_json::to_vec(self)?)
            .map(|_| ())
    }

    pub fn load(state: &Path) -> Result<Status> {
        let path = state.join("status.json");
        let text =
            std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("read {}", path.display()))
    }
}
