use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::adjust::{self, Adjust};
use crate::convert::{self, CombineRequest, ConvertRequest, FileInfo};
use crate::cut::{self, CutRequest, Mode, Output, Plan, Segment};
use crate::extract::{self, FrameRequest};
use crate::ffmpeg;
use crate::job::{Failure, Job, Jobs, Result, Workspace, is_preview};
use crate::join::{self, JoinRequest, Target, Verdict};
use crate::preview::{self, Waveform};
use crate::probe::{probe, Frames, Media};
use crate::scenes;
use crate::settings::Settings;
use crate::silence;
use crate::studio;
use crate::system;

#[derive(Default)]
struct App {
    jobs: Jobs,
    clips: Mutex<HashMap<PathBuf, Arc<(Media, Frames)>>>,
    /// Details of files already read. Join asks for them again on every change of the target.
    probed: Mutex<HashMap<PathBuf, Media>>,
    settings: Mutex<Settings>,
    /// Two at a time, so opening a long timeline does not choke a small laptop.
    slots: Slots,
}

struct Slots(Mutex<u32>, std::sync::Condvar);

impl Default for Slots {
    fn default() -> Self {
        Self(Mutex::new(2), std::sync::Condvar::new())
    }
}

impl Slots {
    fn hold<T>(&self, work: impl FnOnce() -> T) -> T {
        let mut free = self.0.lock().unwrap();
        while *free == 0 {
            free = self.1.wait(free).unwrap();
        }
        *free -= 1;
        drop(free);
        let result = work();
        *self.0.lock().unwrap() += 1;
        self.1.notify_one();
        result
    }
}

/// Runs blocking work off the UI thread.
pub async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .unwrap_or_else(|e| Err(Failure::with_log("Something went wrong inside Darzi.", e.to_string())))
}

fn cache_dir(app: &AppHandle) -> PathBuf {
    app.path().app_cache_dir().unwrap_or_else(|_| std::env::temp_dir().join("darzi")).join("previews")
}

fn settings_file(app: &AppHandle) -> PathBuf {
    app.path().app_config_dir().unwrap_or_else(|_| std::env::temp_dir().join("darzi")).join("settings.json")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EncoderInfo {
    id: &'static str,
    label: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SystemInfo {
    encoders: Vec<EncoderInfo>,
    office: bool,
    ffmpeg: bool,
}

#[tauri::command]
async fn system_info() -> Result<SystemInfo> {
    blocking(|| {
        let info = |e: &ffmpeg::Encoder| EncoderInfo { id: e.id(), label: e.label() };
        let encoders: Vec<_> = ffmpeg::encoders().iter().map(info).collect();
        Ok(SystemInfo { ffmpeg: !encoders.is_empty(), encoders, office: crate::office::installed() })
    })
    .await
}

#[derive(Serialize)]
struct OpenClip {
    media: Media,
    keys: Vec<f64>,
}

fn load_clip(app: &AppHandle, path: &Path) -> Result<Arc<(Media, Frames)>> {
    let state = app.state::<App>();
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or_default();
    if let Some(clip) = state.clips.lock().unwrap().get(path).filter(|c| c.0.size == size) {
        return Ok(clip.clone());
    }
    let job = Job::quiet();
    let media = probe(&job, path)?;
    if media.still {
        return Err(Failure::new(format!("{} is a picture. Join can use it as a clip, and Convert can change its format.", media.name)));
    }
    if media.video.is_none() {
        return Err(Failure::new(format!("{} has no video.", media.name)));
    }
    let frames = Frames::read(&job, &media)?;
    let clip = Arc::new((media, frames));
    let mut clips = state.clips.lock().unwrap();
    if clips.len() > 8 {
        clips.clear();
    }
    clips.insert(path.into(), clip.clone());
    Ok(clip)
}

fn details(app: &AppHandle, path: &Path) -> Result<Media> {
    let state = app.state::<App>();
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or_default();
    if let Some(media) = state.probed.lock().unwrap().get(path).filter(|m| m.size == size) {
        return Ok(media.clone());
    }
    let media = probe(&Job::quiet(), path)?;
    let mut probed = state.probed.lock().unwrap();
    if probed.len() > 200 {
        probed.clear();
    }
    probed.insert(path.into(), media.clone());
    Ok(media)
}

#[tauri::command]
async fn open_clip(app: AppHandle, path: PathBuf) -> Result<OpenClip> {
    blocking(move || {
        let clip = load_clip(&app, &path)?;
        Ok(OpenClip { media: clip.0.clone(), keys: clip.1.keys.clone() })
    })
    .await
}

#[tauri::command]
async fn probe_media(app: AppHandle, path: PathBuf) -> Result<Media> {
    blocking(move || details(&app, &path)).await
}

#[tauri::command]
async fn cut_plan(app: AppHandle, path: PathBuf, segments: Vec<Segment>, mode: Mode) -> Result<Vec<Plan>> {
    blocking(move || {
        let clip = load_clip(&app, &path)?;
        Ok(cut::plan(&clip.0, &clip.1, &segments, mode))
    })
    .await
}

#[tauri::command]
async fn join_verdicts(app: AppHandle, paths: Vec<PathBuf>, target: Target) -> Result<Vec<Verdict>> {
    blocking(move || paths.iter().map(|p| details(&app, p).map(|m| join::judge(&m, &target))).collect()).await
}

#[tauri::command]
async fn detect_file(path: PathBuf) -> Result<FileInfo> {
    blocking(move || convert::detect(&Job::quiet(), &path)).await
}

#[tauri::command]
async fn thumbnail(app: AppHandle, path: PathBuf, time: f64) -> Result<PathBuf> {
    blocking(move || app.state::<App>().slots.hold(|| preview::thumbnail(&Job::quiet(), &cache_dir(&app), &path, time))).await
}

#[tauri::command]
async fn still_frame(app: AppHandle, path: PathBuf, time: f64) -> Result<PathBuf> {
    blocking(move || app.state::<App>().slots.hold(|| preview::still(&Job::quiet(), &cache_dir(&app), &path, time))).await
}

#[tauri::command]
async fn waveform(app: AppHandle, path: PathBuf) -> Result<Waveform> {
    blocking(move || {
        let media = details(&app, &path)?;
        app.state::<App>().slots.hold(|| preview::waveform(&Job::quiet(), &media))
    })
    .await
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Work {
    Cut(CutRequest),
    Join(JoinRequest),
    Convert(ConvertRequest),
    Combine(CombineRequest),
    Frame(FrameRequest),
    /// `encode` asks for a small copy, for a file the webview could not play.
    Preview { path: PathBuf, encode: bool },
}

#[derive(Clone, Serialize)]
struct Progress<'a> {
    id: &'a str,
    value: f64,
    message: &'a str,
}

fn tracked_job(app: &AppHandle, id: String) -> Job {
    let (handle, name) = (app.clone(), id.clone());
    let last = Mutex::new((Instant::now() - Duration::from_secs(1), String::new()));
    Job::new(id, move |value, message| {
        // Ten updates a second look smooth and cost nothing.
        let mut last = last.lock().unwrap();
        if last.0.elapsed() > Duration::from_millis(100) || last.1 != message || value >= 1.0 {
            *last = (Instant::now(), message.to_string());
            let _ = handle.emit("progress", Progress { id: &name, value, message });
            if !is_preview(&name) {
                show_on_taskbar(&handle, Some(value));
            }
        }
    })
}

fn show_on_taskbar(app: &AppHandle, value: Option<f64>) {
    let Some(window) = app.get_webview_window("main") else { return };
    let status = if value.is_some() { ProgressBarStatus::Normal } else { ProgressBarStatus::None };
    let _ = window.set_progress_bar(ProgressBarState { status: Some(status), progress: value.map(|v| (v * 100.0) as u64) });
}

/// Clears the taskbar, and blinks there when the user is busy in another program.
fn finish_on_taskbar(app: &AppHandle, cancelled: bool) {
    show_on_taskbar(app, None);
    let Some(window) = app.get_webview_window("main") else { return };
    if !cancelled && !window.is_focused().unwrap_or(true) {
        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
    }
}

#[tauri::command]
async fn run_job(app: AppHandle, id: String, work: Work) -> Result<Output> {
    let handle = app.clone();
    tracked(app, id, move |job| match work {
        Work::Cut(request) => cut::run(job, &request),
        Work::Join(request) => join::run(job, &request),
        Work::Convert(request) => convert::run(job, &request),
        Work::Combine(request) => convert::combine(job, &request),
        Work::Frame(request) => {
            let clip = load_clip(&handle, &request.path)?;
            extract::frame(job, &clip.0, &clip.1, &request)
        }
        Work::Preview { path, encode } => {
            let media = probe(job, &path)?;
            preview::playable(job, &cache_dir(&handle), &media, encode)
                .map(|file| Output { files: vec![file.to_string_lossy().into_owned()], notes: Vec::new() })
        }
    })
    .await
}

/// The parts of a video that are not silent.
#[tauri::command]
async fn find_sound(app: AppHandle, id: String, path: PathBuf, below: f64, gap: f64) -> Result<Vec<Segment>> {
    let handle = app.clone();
    tracked(app, id, move |job| {
        let clip = load_clip(&handle, &path)?;
        silence::find(job, &clip.0, below, gap, &Workspace::beside(&cache_dir(&handle))?)
    })
    .await
}

/// The video as one part per shot.
#[tauri::command]
async fn find_scenes(app: AppHandle, id: String, path: PathBuf, change: f64) -> Result<Vec<Segment>> {
    let handle = app.clone();
    tracked(app, id, move |job| {
        let clip = load_clip(&handle, &path)?;
        scenes::find(job, &clip.0, change, &Workspace::beside(&cache_dir(&handle))?)
    })
    .await
}

/// One picture of a video with the chosen changes, as a JPG.
#[tauri::command]
async fn adjust_look(app: AppHandle, path: PathBuf, adjust: Adjust, time: f64) -> Result<tauri::ipc::Response> {
    blocking(move || {
        let media = details(&app, &path)?;
        let work = Workspace::beside(&cache_dir(&app))?;
        app.state::<App>().slots.hold(|| adjust::look(&Job::quiet(), &media, &adjust, time, &work)).map(tauri::ipc::Response::new)
    })
    .await
}

/// Runs work that reports progress, can be cancelled and explains a failure.
async fn tracked<T: Send + 'static>(app: AppHandle, id: String, work: impl FnOnce(&Job) -> Result<T> + Send + 'static) -> Result<T> {
    let job = tracked_job(&app, id.clone());
    app.state::<App>().jobs.add(job.clone());
    let result = blocking(move || {
        let _awake = system::Awake::system();
        // The full job log says more than the last FFmpeg message.
        work(&job).map_err(|mut e| {
            if !e.cancelled {
                e.log = format!("Darzi {}\n{}\n\n{}\n{}", env!("CARGO_PKG_VERSION"), e.message, e.log, job.log());
            }
            e
        })
    })
    .await;
    app.state::<App>().jobs.remove(&id);
    if !is_preview(&id) {
        finish_on_taskbar(&app, result.as_ref().is_err_and(|e| e.cancelled));
    }
    result
}

#[tauri::command]
fn cancel_job(state: State<App>, id: String) {
    state.jobs.cancel(&id);
}

#[tauri::command]
fn has_jobs(app: AppHandle) -> bool {
    app.state::<App>().jobs.has_exports() || studio::is_busy(&app)
}

#[tauri::command]
fn get_settings(state: State<App>) -> Settings {
    state.settings.lock().unwrap().clone()
}

pub fn settings(app: &AppHandle) -> Settings {
    app.state::<App>().settings.lock().unwrap().clone()
}

/// Changes settings from the Rust side and tells the window about it.
pub fn change_settings(app: &AppHandle, change: impl FnOnce(&mut Settings)) {
    let state = app.state::<App>();
    let mut settings = state.settings.lock().unwrap();
    change(&mut settings);
    let _ = settings.save(&settings_file(app));
    let _ = app.emit("settings", settings.clone());
}

#[tauri::command]
async fn save_settings(app: AppHandle, settings: Settings) -> Result<()> {
    blocking(move || {
        let old = {
            let state = app.state::<App>();
            let mut current = state.settings.lock().unwrap();
            let old = std::mem::replace(&mut *current, settings.clone());
            settings.save(&settings_file(&app))?;
            old
        };
        if old.hotkeys != settings.hotkeys {
            studio::set_hotkeys(&app);
        }
        Ok(())
    })
    .await
}

#[tauri::command]
fn reveal(path: PathBuf) {
    use std::os::windows::process::CommandExt;
    // Explorer wants the path quoted right after the comma, which normal quoting would break.
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
}

#[tauri::command]
fn open_file(path: PathBuf) {
    system::open(&path);
}

#[tauri::command]
fn free_space(path: PathBuf) -> Option<u64> {
    crate::job::free_space(path.ancestors().find(|p| p.exists())?)
}

/// The window is drawn for 1360x860. Small or scaled screens have less room above the taskbar.
fn fit_to_screen(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else { return };
    let (Ok(Some(monitor)), Ok(size)) = (window.current_monitor(), window.inner_size()) else { return };
    let area = monitor.work_area();
    let (width, height) = (size.width.min(area.size.width), size.height.min(area.size.height));
    if (width, height) != (size.width, size.height) {
        let _ = window.set_size(tauri::PhysicalSize::new(width, height));
        let x = area.position.x + (area.size.width - width) as i32 / 2;
        let y = area.position.y + (area.size.height - height) as i32 / 2;
        let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
    }
}

pub fn start() {
    if !system::is_first() {
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().with_handler(studio::on_hotkey).build())
        .manage(App::default())
        .manage(studio::RegionDisplay::default())
        .setup(|app| {
            let handle = app.handle();
            *app.state::<App>().settings.lock().unwrap() = Settings::load(&settings_file(handle));
            studio::setup(handle);
            fit_to_screen(handle);
            let app = handle.clone();
            system::on_second_start(move || studio::show_main(&app));
            let cache = cache_dir(handle);
            std::thread::spawn(move || preview::trim_cache(&cache));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            system_info, open_clip, probe_media, cut_plan, join_verdicts, detect_file, thumbnail, still_frame, waveform,
            run_job, find_sound, find_scenes, adjust_look, cancel_job, has_jobs, get_settings, save_settings, reveal, open_file, free_space,
            studio::record_sources, studio::source_preview, studio::record_toggle, studio::set_replay, studio::save_replay,
            studio::add_marker, studio::record_status, studio::record_shelf, studio::test_capture, studio::watch_levels,
            studio::pause_hotkeys, studio::pick_region, studio::region_picked
        ])
        .build(tauri::generate_context!())
        .expect("Darzi could not start")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                // Give running jobs a moment to kill FFmpeg and remove their temp files.
                let state = app.state::<App>();
                state.jobs.cancel_all();
                studio::shut_down(app);
                let started = Instant::now();
                while !state.jobs.is_empty() && started.elapsed() < Duration::from_secs(4) {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
}
