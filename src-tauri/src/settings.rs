use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::job::Result;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Where finished files go. None means next to the source.
    pub output_dir: Option<PathBuf>,
    pub record_dir: Option<PathBuf>,
    pub record: RecordSettings,
    pub hotkeys: Hotkeys,
    /// Set once the short capture test has picked defaults for this machine.
    pub capture_tested: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecordSettings {
    /// screen, 1080 or 720
    pub size: String,
    pub fps: u32,
    /// auto or an encoder id
    pub encoder: String,
    /// light, balanced or high
    pub quality: String,
    pub system_sound: bool,
    pub microphone: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Hotkeys {
    pub toggle: String,
    pub replay: String,
    pub marker: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            output_dir: None,
            record_dir: None,
            record: RecordSettings::default(),
            hotkeys: Hotkeys::default(),
            capture_tested: false,
        }
    }
}

impl Default for RecordSettings {
    fn default() -> Self {
        Self {
            size: "screen".into(),
            fps: 30,
            encoder: "auto".into(),
            quality: "light".into(),
            system_sound: true,
            microphone: false,
        }
    }
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self { toggle: "F9".into(), replay: "F10".into(), marker: "F11".into() }
    }
}

impl Settings {
    pub fn load(file: &Path) -> Self {
        fs::read(file).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> Result<()> {
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        let temp = file.with_extension("tmp");
        fs::write(&temp, serde_json::to_vec_pretty(self).unwrap_or_default())?;
        fs::rename(&temp, file)?;
        Ok(())
    }
}
