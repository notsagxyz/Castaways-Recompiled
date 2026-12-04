//! launcher-state.json: the fingerprint each completed stage was run with, so an unchanged stage is
//! skipped and a cancelled or failed run resumes from the first stage that did not complete.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::layout::Layout;
use crate::util::{self, Result};

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct State {
    #[serde(default)]
    pub stages: BTreeMap<String, String>,
    /// The disc image the installed game was built from.
    pub image: Option<PathBuf>,
    pub installed_at: Option<u64>,
    /// The launcher version the installed game was built with (None: built before versions were
    /// recorded, or from a development checkout).
    #[serde(default)]
    pub built_version: Option<String>,
    /// The player turned the moving beach off: it is drawn once and then stays still.
    #[serde(default)]
    pub still_background: bool,
}

impl State {
    pub fn load(layout: &Layout) -> State {
        std::fs::read(layout.state_file()).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
    }

    pub fn save(&self, layout: &Layout) -> Result<()> {
        let data = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        util::write_atomic(&layout.state_file(), &data)
    }

    pub fn is_done(&self, stage: &str, fingerprint: &str) -> bool {
        self.stages.get(stage).is_some_and(|f| f == fingerprint)
    }
}
