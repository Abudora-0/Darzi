use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;

pub type Result<T> = std::result::Result<T, Failure>;

/// What the user reads (`message`) and what the copy log button copies (`log`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct Failure {
    pub message: String,
    pub log: String,
    pub cancelled: bool,
}

impl Failure {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), ..Default::default() }
    }

    pub fn with_log(message: impl Into<String>, log: impl Into<String>) -> Self {
        Self { message: message.into(), log: log.into(), cancelled: false }
    }

    pub fn cancelled() -> Self {
        Self { message: "Cancelled".into(), log: String::new(), cancelled: true }
    }
}

impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Self {
        Self::with_log("Windows could not read or write a file.", e.to_string())
    }
}

type Reporter = Box<dyn Fn(f64, &str) + Send + Sync>;

/// Shared by one running job: cancel flag, progress and a log.
#[derive(Clone)]
pub struct Job {
    pub id: String,
    cancel: Arc<AtomicBool>,
    report: Arc<Reporter>,
    span: (f64, f64),
    log: Arc<Mutex<String>>,
}

impl Job {
    pub fn new(id: impl Into<String>, report: impl Fn(f64, &str) + Send + Sync + 'static) -> Self {
        Self {
            id: id.into(),
            cancel: Arc::default(),
            report: Arc::new(Box::new(report)),
            span: (0.0, 1.0),
            log: Arc::default(),
        }
    }

    pub fn quiet() -> Self {
        Self::new("quiet", |_, _| {})
    }

    /// A view of this job whose 0..1 progress maps to a slice of the whole.
    pub fn part(&self, from: f64, to: f64) -> Self {
        let (start, end) = self.span;
        let width = end - start;
        Self { span: (start + width * from, start + width * to), ..self.clone() }
    }

    pub fn progress(&self, fraction: f64, message: &str) {
        let (start, end) = self.span;
        (self.report)(start + (end - start) * fraction.clamp(0.0, 1.0), message);
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() { Err(Failure::cancelled()) } else { Ok(()) }
    }

    pub fn note(&self, line: &str) {
        let mut log = self.log.lock().unwrap();
        log.push_str(line);
        log.push('\n');
    }

    pub fn log(&self) -> String {
        self.log.lock().unwrap().clone()
    }
}

#[derive(Default)]
pub struct Jobs(Mutex<HashMap<String, Job>>);

impl Jobs {
    pub fn add(&self, job: Job) {
        self.0.lock().unwrap().insert(job.id.clone(), job);
    }

    pub fn remove(&self, id: &str) {
        self.0.lock().unwrap().remove(id);
    }

    pub fn cancel(&self, id: &str) {
        if let Some(job) = self.0.lock().unwrap().get(id) {
            job.cancel();
        }
    }

    pub fn cancel_all(&self) {
        self.0.lock().unwrap().values().for_each(Job::cancel);
    }

    pub fn is_empty(&self) -> bool {
        self.0.lock().unwrap().is_empty()
    }
}

/// A hidden working folder next to the output, so the final rename stays on one drive.
/// It is removed when dropped, whatever way the job ends.
pub struct Workspace(PathBuf);

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl Workspace {
    pub fn beside(output_dir: &Path) -> Result<Self> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or_default();
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = output_dir.join(format!(".darzi-{:x}-{count}", nanos ^ u64::from(std::process::id())));
        fs::create_dir_all(&dir).map_err(|e| {
            Failure::with_log(format!("Cannot write to {}. Pick another folder.", output_dir.display()), e.to_string())
        })?;
        Ok(Self(dir))
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn name(&self) -> String {
        self.0.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        // A killed FFmpeg can hold its file for a moment.
        for _ in 0..40 {
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// NTFS allows 255 UTF-16 units in a name. Leave room for " (99)" and the extension.
fn shorten(stem: &str, limit: usize) -> String {
    let mut units = 0;
    stem.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= limit
        })
        .collect::<String>()
        .trim_end()
        .to_string()
}

pub fn free_name(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let stem = shorten(stem, 235);
    let dot = if ext.is_empty() { "" } else { "." };
    let first = dir.join(format!("{stem}{dot}{ext}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){dot}{ext}")))
        .find(|p| !p.exists())
        .expect("a free number always exists")
}

/// Moves a validated temp file to its final name without ever replacing a file.
pub fn publish(temp: &Path, dir: &Path, stem: &str, ext: &str) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let target = free_name(dir, stem, ext);
    fs::rename(temp, &target)?;
    Ok(target)
}

pub fn stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into())
}

pub fn free_space(dir: &Path) -> Option<u64> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut free = 0u64;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(dir.as_os_str()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

pub fn need_space(dir: &Path, bytes: u64) -> Result<()> {
    const MARGIN: u64 = 200 << 20;
    match free_space(dir) {
        Some(free) if free < bytes + MARGIN => Err(Failure::new(format!(
            "Not enough disk space. This needs about {} and {} is free.",
            size_text(bytes + MARGIN),
            size_text(free)
        ))),
        _ => Ok(()),
    }
}

pub fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{:.0} MB", mb.max(1.0)) }
}
