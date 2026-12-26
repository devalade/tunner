//! One played case with a picture of every step: what QA shares and a dev opens.
use crate::spec::{Case, Source, Spec};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const EXTENSION: &str = "tunner";
const VERSION: u32 = 1;

#[derive(Clone, Serialize, Deserialize)]
pub struct Frame {
    /// JPEG, base64.
    pub image: String,
    pub outline: String,
    /// Where the step acted: left, top, width and height as fractions of the page.
    pub target: Option<[f32; 4]>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Recording {
    version: u32,
    pub case: Case,
    /// One per finished step, plus the screen at the failure.
    pub frames: Vec<Frame>,
    pub error: Option<String>,
    /// What a dev needs to run the same case: database, permissions and scripted replies.
    pub source: Source,
}

impl Recording {
    pub fn new(spec: &Spec, case: Case, frames: Vec<Frame>, error: Option<String>) -> Self {
        let source = spec.source_for(&case);
        Self { version: VERSION, case, frames, error, source }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        std::fs::write(path, serde_json::to_vec(self)?).with_context(|| path.display().to_string())
    }

    pub fn open(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| path.display().to_string())?;
        let recording: Self = serde_json::from_slice(&bytes).context("not a Tunner recording")?;
        if recording.version != VERSION {
            bail!("this recording needs another version of Tunner (format {})", recording.version);
        }
        Ok(recording)
    }

    pub fn file_name(&self) -> String {
        let plain = |c: char| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' };
        let name: String = self.case.id.chars().map(plain).collect();
        let words: Vec<_> = name.split('-').filter(|w| !w.is_empty()).collect();
        format!("{}.{EXTENSION}", words.join("-"))
    }
}
