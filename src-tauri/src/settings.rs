use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::capture::Source;
use crate::job::Result;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub theme: Theme,
    /// Where finished files go. None means next to the source.
    pub output_dir: Option<PathBuf>,
    pub record_dir: Option<PathBuf>,
    /// The last picked source. None means the main display.
    pub record_source: Option<Source>,
    pub record: RecordSettings,
    pub hotkeys: Hotkeys,
    /// Set once the short capture test has picked defaults for this machine.
    pub capture_tested: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    /// Follows the app color chosen in Windows.
    #[default]
    System,
    Light,
    Dark,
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
    /// Short tones that tell someone inside a game that a hotkey worked.
    pub cues: bool,
    /// How much instant replay keeps.
    pub replay_seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Hotkeys {
    pub toggle: String,
    pub replay: String,
    pub marker: String,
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
            cues: true,
            replay_seconds: 30,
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
