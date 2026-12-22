//! The app side of recording: commands, global hotkeys, live meters and the region picker.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutEvent, ShortcutState};

use crate::capture::{self, Display, Source, Window};
use crate::commands::{blocking, change_settings, settings};
use crate::job::{Result, free_space};
use crate::record::{self, Event, Phase, Recorder, Recording, Setup, Status, Tested};
use crate::sound::{Levels, Sound};
use crate::system::{Cue, play};

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Toggle,
    Replay,
    Marker,
}

pub struct Studio {
    recorder: Arc<Recorder>,
    hotkeys: Mutex<Vec<(Shortcut, Action)>>,
    hotkeys_paused: AtomicBool,
    /// Raised on every start and stop of the meters, so an old meter thread knows it is done.
    meters: AtomicU32,
    /// Recording and replay state the hotkeys were last set for.
    known: Mutex<(bool, bool)>,
    /// True while a hotkey is being carried out. Only then does the result make a sound.
    by_hotkey: AtomicBool,
}

pub fn setup(app: &AppHandle) {
    let handle = app.clone();
    let recorder = Recorder::new(move |event| match event {
        Event::Status(status) => {
            let state = (status.phase == Phase::Recording, status.replay);
            let _ = handle.emit("record-status", status);
            if let Some(studio) = handle.try_state::<Studio>() {
                let changed = std::mem::replace(&mut *studio.known.lock().unwrap(), state) != state;
                if changed {
                    // Registering waits for the main thread, which may be waiting for the recorder.
                    let app = handle.clone();
                    thread::spawn(move || set_hotkeys(&app));
                }
            }
        }
        Event::Saved(saved) => {
            if handle.try_state::<Studio>().is_some_and(|s| s.by_hotkey.swap(false, Ordering::SeqCst)) {
                let cue = if saved.failure.is_some() { Cue::Failed } else { Cue::Saved };
                thread::spawn(move || play(cue));
            }
            let _ = handle.emit("record-saved", saved);
        }
    });
    app.manage(Studio {
        recorder,
        hotkeys: Mutex::default(),
        hotkeys_paused: AtomicBool::new(false),
        meters: AtomicU32::new(0),
        known: Mutex::default(),
        by_hotkey: AtomicBool::new(false),
    });
    let app = app.clone();
    thread::spawn(move || {
        set_hotkeys(&app);
        record::clean_up(&folder(&app));
    });
}

pub fn is_busy(app: &AppHandle) -> bool {
    app.state::<Studio>().recorder.is_busy()
}

pub fn shut_down(app: &AppHandle) {
    app.state::<Studio>().recorder.shut_down();
}

fn folder(app: &AppHandle) -> PathBuf {
    settings(app).record_dir.unwrap_or_else(|| app.path().video_dir().unwrap_or_else(|_| std::env::temp_dir()).join("Darzi"))
}

fn current(app: &AppHandle) -> Setup {
    let settings = settings(app);
    let source = settings.record_source.map_or(Source::Display { id: String::new() }, Source::found_again);
    Setup { source, settings: settings.record, dir: folder(app) }
}

/// F9 works all the time. The other two are taken only while they can do something, because games and browsers use them too.
pub fn set_hotkeys(app: &AppHandle) {
    let studio = app.state::<Studio>();
    let mut active = studio.hotkeys.lock().unwrap();
    let shortcuts = app.global_shortcut();
    for (old, _) in active.drain(..) {
        let _ = shortcuts.unregister(old);
    }
    let mut taken: Vec<String> = Vec::new();
    if !studio.hotkeys_paused.load(Ordering::SeqCst) {
        let keys = settings(app).hotkeys;
        let status = studio.recorder.status();
        let wanted = [
            (keys.toggle, Action::Toggle, true),
            (keys.replay, Action::Replay, status.replay),
            (keys.marker, Action::Marker, status.phase == Phase::Recording),
        ];
        for (name, action, useful) in wanted {
            let Ok(shortcut) = name.parse::<Shortcut>() else {
                taken.push(name);
                continue;
            };
            if !useful {
                continue;
            }
            match shortcuts.register(shortcut) {
                Ok(()) => active.push((shortcut, action)),
                Err(_) => taken.push(name),
            }
        }
    }
    let _ = app.emit("hotkeys-taken", taken);
}

pub fn on_hotkey(app: &AppHandle, shortcut: &Shortcut, event: ShortcutEvent) {
    if event.state != ShortcutState::Pressed {
        return;
    }
    let app = app.clone();
    let shortcut = *shortcut;
    thread::spawn(move || {
        let studio = app.state::<Studio>();
        let action = studio.hotkeys.lock().unwrap().iter().find(|(s, _)| *s == shortcut).map(|(_, a)| *a);
        let setup = current(&app);
        let cues = setup.settings.cues && action != Some(Action::Marker);
        studio.by_hotkey.store(cues, Ordering::SeqCst);
        match action {
            Some(Action::Toggle) => {
                // Before the start, so the tone is not in the recording.
                if cues && !studio.recorder.is_busy() {
                    play(Cue::Started);
                }
                studio.recorder.toggle(setup);
            }
            Some(Action::Replay) => studio.recorder.save_replay(),
            Some(Action::Marker) => studio.recorder.mark(),
            None => {}
        }
        studio.by_hotkey.store(false, Ordering::SeqCst);
    });
}

#[derive(Serialize)]
pub struct Sources {
    displays: Vec<Display>,
    windows: Vec<Window>,
}

#[tauri::command]
pub async fn record_sources() -> Result<Sources> {
    blocking(|| Ok(Sources { displays: capture::displays(), windows: capture::windows() })).await
}

#[tauri::command]
pub async fn source_preview(source: Source) -> Result<tauri::ipc::Response> {
    blocking(move || Ok(tauri::ipc::Response::new(source.preview().unwrap_or_default()))).await
}

#[tauri::command]
pub async fn record_toggle(app: AppHandle) -> Result<()> {
    blocking(move || {
        app.state::<Studio>().recorder.toggle(current(&app));
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn set_replay(app: AppHandle, on: bool) -> Result<()> {
    blocking(move || {
        app.state::<Studio>().recorder.set_replay(on, current(&app));
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn save_replay(app: AppHandle) -> Result<()> {
    blocking(move || {
        app.state::<Studio>().recorder.save_replay();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn add_marker(app: AppHandle) -> Result<()> {
    blocking(move || {
        app.state::<Studio>().recorder.mark();
        Ok(())
    })
    .await
}

#[tauri::command]
pub fn record_status(app: AppHandle) -> Status {
    app.state::<Studio>().recorder.status()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shelf {
    folder: PathBuf,
    free: Option<u64>,
    recent: Vec<Recording>,
    megabytes_per_minute: Option<f64>,
}

#[tauri::command]
pub async fn record_shelf(app: AppHandle) -> Result<Shelf> {
    blocking(move || {
        let folder = folder(&app);
        Ok(Shelf {
            free: folder.ancestors().find(|p| p.exists()).and_then(free_space),
            recent: app.state::<Studio>().recorder.recent(&folder),
            megabytes_per_minute: record::megabytes_per_minute(&current(&app)).ok(),
            folder,
        })
    })
    .await
}

/// Checks whether this PC keeps up with 60 fps and picks the defaults from that.
#[tauri::command]
pub async fn test_capture(app: AppHandle) -> Result<Tested> {
    blocking(move || {
        let mut setup = current(&app);
        setup.source = Source::Display { id: String::new() };
        let tested = record::test_speed(setup)?;
        change_settings(&app, |settings| {
            settings.capture_tested = true;
            settings.record.fps = if tested.smooth { 60 } else { 30 };
            settings.record.quality = if tested.smooth { "balanced" } else { "light" }.into();
        });
        Ok(tested)
    })
    .await
}

/// Shows live levels while the Record tab is open. The microphone is only opened when it is switched on.
#[tauri::command]
pub fn watch_levels(app: AppHandle, on: bool) {
    let round = app.state::<Studio>().meters.fetch_add(1, Ordering::SeqCst) + 1;
    if !on {
        return;
    }
    thread::spawn(move || {
        let studio = app.state::<Studio>();
        let mut own: Option<(Sound, (bool, bool))> = None;
        while studio.meters.load(Ordering::SeqCst) == round {
            let levels: Levels = if studio.recorder.is_busy() || studio.recorder.status().replay {
                own = None;
                studio.recorder.levels().unwrap_or_default()
            } else {
                let record = settings(&app).record;
                let wanted = (record.system_sound, record.microphone);
                if own.as_ref().is_none_or(|(_, had)| *had != wanted) {
                    own = Some((Sound::open(wanted.0, wanted.1), wanted));
                }
                own.as_ref().map(|(sound, _)| sound.levels()).unwrap_or_default()
            };
            let _ = app.emit("levels", levels);
            thread::sleep(Duration::from_millis(80));
        }
    });
}

#[tauri::command]
pub async fn pause_hotkeys(app: AppHandle, paused: bool) -> Result<()> {
    blocking(move || {
        app.state::<Studio>().hotkeys_paused.store(paused, Ordering::SeqCst);
        set_hotkeys(&app);
        Ok(())
    })
    .await
}

/// Covers one display with a clear window to draw a region on. Darzi steps aside meanwhile.
#[tauri::command]
pub async fn pick_region(app: AppHandle, display: String) -> Result<()> {
    let displays = capture::displays();
    let Some(display) = displays.iter().find(|d| d.id == display).or(displays.first()).cloned() else { return Ok(()) };
    if app.get_webview_window("region").is_some() {
        return Ok(());
    }
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.minimize();
    }
    let made = WebviewWindowBuilder::new(&app, "region", WebviewUrl::default())
        .title("Darzi region")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .visible(false)
        .build();
    match made {
        Ok(window) => {
            // Alt+F4 closes the picker without an answer. Darzi has to come back then too.
            let main = app.clone();
            window.on_window_event(move |event| {
                if let tauri::WindowEvent::Destroyed = event {
                    show_main(&main);
                }
            });
            let _ = window.set_position(PhysicalPosition::new(display.x, display.y));
            let _ = window.set_size(PhysicalSize::new(display.width as u32, display.height as u32));
            let _ = window.show();
            let _ = window.set_focus();
            app.state::<RegionDisplay>().0.lock().unwrap().clone_from(&display.id);
        }
        Err(e) => {
            show_main(&app);
            return Err(crate::job::Failure::with_log("The region picker could not open.", e.to_string()));
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct RegionDisplay(Mutex<String>);

#[derive(Deserialize)]
pub struct Area {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[tauri::command]
pub async fn region_picked(app: AppHandle, area: Option<Area>) -> Result<()> {
    if let Some(window) = app.get_webview_window("region") {
        let _ = window.destroy();
    }
    show_main(&app);
    if let Some(Area { x, y, width, height }) = area {
        let display = app.state::<RegionDisplay>().0.lock().unwrap().clone();
        let _ = app.emit("region", Source::Region { display, x, y, width, height });
    }
    Ok(())
}

pub fn show_main(app: &AppHandle) {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.unminimize();
        let _ = main.set_focus();
    }
}
