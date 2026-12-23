//! Screen recording and instant replay. One FFmpeg process does the capture, for a file, the replay buffer or both.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::capture::{self, Grab, Source};
use crate::ffmpeg::{self, Encoder, best_encoder, hidden, tie_to_app, tool};
use crate::job::{Failure, Job, Result, Workspace, free_name, free_space, need_space, publish, size_text};
use crate::probe::probe;
use crate::settings::RecordSettings;
use crate::sound::{Clock, Feed, Levels, Sound};
use crate::system::Awake;

const PART_SECONDS: usize = 2;
const MEGABYTE: u64 = 1_000_000;

#[derive(Debug, Clone)]
pub struct Setup {
    pub source: Source,
    pub settings: RecordSettings,
    pub dir: PathBuf,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    #[default]
    Idle,
    Starting,
    Recording,
    Saving,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub phase: Phase,
    pub replay: bool,
    pub seconds: f64,
    pub bytes: u64,
    pub markers: usize,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Saved {
    pub replay: bool,
    pub file: Option<PathBuf>,
    pub notes: Vec<String>,
    pub failure: Option<Failure>,
}

pub enum Event {
    Status(Status),
    Saved(Saved),
}

struct Session {
    child: Child,
    clock: Arc<Clock>,
    sound: Arc<Sound>,
    feed: Option<Feed>,
    log: Arc<Mutex<VecDeque<String>>>,
    setup: Setup,
    fps: u32,
    file: Option<PathBuf>,
    buffer: Option<Workspace>,
    markers: Vec<f64>,
    started: Instant,
    /// Picture count and time once the encoder has warmed up.
    warm: Option<(u32, Instant)>,
    full_screen: bool,
}

#[derive(Default)]
struct Control {
    session: Option<Session>,
    /// Tells an old watcher thread that its session is gone.
    round: u64,
}

pub struct Recorder {
    control: Mutex<Control>,
    status: Mutex<Status>,
    report: Box<dyn Fn(Event) + Send + Sync>,
    lengths: Mutex<HashMap<(PathBuf, u64), f64>>,
}

impl Recorder {
    pub fn new(report: impl Fn(Event) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            control: Mutex::default(),
            status: Mutex::default(),
            report: Box::new(report),
            lengths: Mutex::default(),
        })
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    fn update(&self, change: impl FnOnce(&mut Status)) {
        let mut status = self.status.lock().unwrap();
        change(&mut status);
        (self.report)(Event::Status(status.clone()));
    }

    /// Meters of the running capture, if there is one.
    pub fn levels(&self) -> Option<Levels> {
        self.control.try_lock().ok()?.session.as_ref().map(|s| s.sound.levels())
    }

    pub fn is_busy(&self) -> bool {
        self.status.lock().unwrap().phase != Phase::Idle
    }

    pub fn toggle(self: &Arc<Self>, setup: Setup) {
        match self.status().phase {
            Phase::Idle => self.start(setup),
            Phase::Recording => self.stop(),
            _ => {}
        }
    }

    pub fn start(self: &Arc<Self>, setup: Setup) {
        let mut control = self.control.lock().unwrap();
        if self.is_busy() {
            return;
        }
        self.update(|s| *s = Status { phase: Phase::Starting, replay: s.replay, ..Default::default() });
        // The replay buffer starts again together with the recording.
        if let Some(old) = control.session.take() {
            old.end();
        }
        let replay = self.status().replay;
        let file = free_name(&setup.dir, &timestamp(), "mkv");
        match Session::start(setup.clone(), Some(file), replay) {
            Ok(session) => {
                self.adopt(&mut control, session);
                self.update(|s| s.phase = Phase::Recording);
            }
            Err(failure) => {
                self.update(|s| s.phase = Phase::Idle);
                (self.report)(Event::Saved(Saved { failure: Some(failure), ..Default::default() }));
                self.resume_replay(&mut control, setup);
            }
        }
    }

    pub fn stop(self: &Arc<Self>) {
        let mut control = self.control.lock().unwrap();
        if let Some(session) = control.session.take_if(|s| s.file.is_some()) {
            self.finish(&mut control, session, None);
        }
    }

    /// Ends a recording, turns it into MP4 and goes back to the replay buffer if that is on.
    fn finish(self: &Arc<Self>, control: &mut Control, session: Session, reason: Option<String>) {
        control.round += 1;
        self.update(|s| s.phase = Phase::Saving);
        let setup = session.setup.clone();
        let saved = session.save(reason);
        self.update(|s| *s = Status { replay: s.replay, ..Default::default() });
        (self.report)(Event::Saved(saved));
        self.resume_replay(control, setup);
    }

    pub fn set_replay(self: &Arc<Self>, on: bool, setup: Setup) {
        let mut control = self.control.lock().unwrap();
        self.update(|s| {
            s.replay = on;
            s.warning = None;
        });
        // A running recording keeps its files. The change counts from the next start.
        if control.session.as_ref().is_some_and(|s| s.file.is_some()) {
            return;
        }
        if let Some(old) = control.session.take() {
            control.round += 1;
            old.end();
        }
        self.resume_replay(&mut control, setup);
    }

    fn resume_replay(self: &Arc<Self>, control: &mut Control, setup: Setup) {
        if !self.status().replay {
            return;
        }
        match Session::start(setup, None, true) {
            Ok(session) => self.adopt(control, session),
            Err(failure) => {
                self.update(|s| s.replay = false);
                (self.report)(Event::Saved(Saved { replay: true, failure: Some(failure), ..Default::default() }));
            }
        }
    }

    pub fn mark(&self) {
        let mut control = self.control.lock().unwrap();
        if let Some(session) = control.session.as_mut().filter(|s| s.file.is_some()) {
            session.markers.push(session.started.elapsed().as_secs_f64());
            let count = session.markers.len();
            drop(control);
            self.update(|s| s.markers = count);
        }
    }

    pub fn save_replay(&self) {
        let copied = {
            // Held while copying, so no part is deleted in the middle of it.
            let control = self.control.lock().unwrap();
            let Some((session, buffer)) = control.session.as_ref().and_then(|s| Some((s, s.buffer.as_ref()?))) else { return };
            copy_last_parts(buffer, &session.setup)
        };
        let result = copied.and_then(|(work, dir)| save_replay(&dir, &work));
        let saved = match result {
            Ok(file) => Saved { replay: true, file: Some(file), ..Default::default() },
            Err(failure) => Saved { replay: true, failure: Some(failure), ..Default::default() },
        };
        (self.report)(Event::Saved(saved));
    }

    /// Stops everything, for closing the app. A recording is still saved.
    pub fn shut_down(self: &Arc<Self>) {
        self.status.lock().unwrap().replay = false;
        self.stop();
        if let Some(session) = self.control.lock().unwrap().session.take() {
            session.end();
        }
    }

    fn adopt(self: &Arc<Self>, control: &mut Control, session: Session) {
        control.round += 1;
        let recording = session.file.is_some();
        control.session = Some(session);
        let (recorder, round) = (self.clone(), control.round);
        thread::spawn(move || {
            // A screen that turns itself off would end the recording.
            let _awake = recording.then(Awake::screen);
            recorder.watch(round);
        });
    }

    fn watch(self: Arc<Self>, round: u64) {
        loop {
            thread::sleep(Duration::from_millis(500));
            // Someone else is starting or stopping right now. Look again later.
            let Ok(mut control) = self.control.try_lock() else { continue };
            if control.round != round {
                return;
            }
            let Some(session) = control.session.as_mut() else { return };
            session.drop_old_parts();
            session.full_screen |= capture::exclusive_full_screen();
            if session.warm.is_none() && session.is_flowing() && session.started.elapsed() > Duration::from_secs(2) {
                session.warm = Some((session.clock.pictures(), Instant::now()));
            }
            let gone = session.setup.source.is_gone();
            let ended = gone || session.child.try_wait().ok().flatten().is_some();
            let full = free_space(&session.setup.dir).is_some_and(|free| free < 300 * MEGABYTE);
            if session.file.is_some() {
                if ended || full {
                    let session = control.session.take().unwrap();
                    let reason = if full {
                        "The disk is almost full, so the recording was stopped."
                    } else if gone {
                        "The window was closed, so the recording was stopped."
                    } else {
                        "The recording stopped by itself. The screen mode may have changed."
                    };
                    self.finish(&mut control, session, Some(reason.into()));
                    return;
                }
                let bytes = session.file.as_ref().and_then(|f| fs::metadata(f).ok()).map_or(0, |m| m.len());
                let (seconds, warning) = (session.started.elapsed().as_secs_f64(), session.warning());
                self.update(|s| {
                    s.seconds = seconds;
                    s.bytes = bytes;
                    s.warning = warning;
                });
            } else if ended || full {
                let failure = control.session.take().unwrap().failure("Instant replay stopped.");
                self.update(|s| s.replay = false);
                (self.report)(Event::Saved(Saved { replay: true, failure: Some(failure), ..Default::default() }));
                return;
            } else {
                let warning = session.warning();
                if self.status().warning != warning {
                    self.update(|s| s.warning = warning);
                }
            }
        }
    }

    pub fn recent(&self, dir: &Path) -> Vec<Recording> {
        let mut files: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let path = entry.path();
                let kind = path.extension()?.to_string_lossy().to_lowercase();
                let info = entry.metadata().ok()?;
                (info.is_file() && ["mp4", "mkv"].contains(&kind.as_str())).then_some((info.modified().ok()?, info.len(), path))
            })
            .collect();
        files.sort_by(|a, b| b.0.cmp(&a.0));
        files.truncate(6);
        // The file being written now is not a finished recording.
        let current = self.control.try_lock().ok().and_then(|c| c.session.as_ref()?.file.clone());
        files
            .into_iter()
            .filter(|(_, _, path)| Some(path) != current.as_ref())
            .map(|(_, size, path)| {
                let key = (path.clone(), size);
                let known = self.lengths.lock().unwrap().get(&key).copied();
                let seconds = known.unwrap_or_else(|| probe(&Job::quiet(), &path).map_or(0.0, |m| m.duration));
                self.lengths.lock().unwrap().insert(key, seconds);
                Recording { name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(), path, size, seconds }
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Recording {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub seconds: f64,
}

/// The size of the recorded picture, never larger than the source.
fn picture_size(grab: &Grab, size: &str) -> Option<(i32, i32)> {
    let height = size.parse::<i32>().ok().filter(|h| *h < grab.height)?;
    Some(((f64::from(grab.width) * f64::from(height) / f64::from(grab.height) / 2.0).round() as i32 * 2, height))
}

/// Kilobits per second for a preset. Balanced at 1080p30 is about 60 MB a minute.
pub fn bitrate(width: i32, height: i32, fps: u32, quality: &str) -> u32 {
    let base = match quality {
        "high" => 16_000.0,
        "balanced" => 8_000.0,
        _ => 4_000.0,
    };
    let area = f64::from(width) * f64::from(height) / f64::from(1920 * 1080);
    (base * area.powf(0.75) * (f64::from(fps) / 30.0).sqrt()).max(800.0) as u32
}

/// Expected megabytes per minute, sound included.
pub fn megabytes_per_minute(setup: &Setup) -> Result<f64> {
    let grab = setup.source.grab(setup.settings.fps)?;
    let (width, height) = picture_size(&grab, &setup.settings.size).unwrap_or((grab.width, grab.height));
    Ok(f64::from(bitrate(width, height, setup.settings.fps, &setup.settings.quality) + 160) * 60.0 / 8000.0)
}

impl Session {
    fn start(setup: Setup, file: Option<PathBuf>, replay: bool) -> Result<Self> {
        fs::create_dir_all(&setup.dir)
            .map_err(|e| Failure::with_log(format!("Cannot write to {}. Pick another folder.", setup.dir.display()), e.to_string()))?;
        if let Some(free) = free_space(&setup.dir).filter(|free| *free < 1000 * MEGABYTE) {
            return Err(Failure::new(format!(
                "Only {} is free on this drive. Recording needs at least 1 GB. Free some space or pick another folder.",
                size_text(free)
            )));
        }
        let buffer = if replay { Some(Workspace::beside(&setup.dir)?) } else { None };
        // FFmpeg runs inside the output folder, so its special characters in paths never matter.
        let mut targets = Vec::new();
        if let Some(name) = file.as_ref().and_then(|f| f.file_name()) {
            // Short clusters that go to disk at once, so a crash costs a second at most.
            targets.push(format!("[f=matroska:flush_packets=1:cluster_time_limit=1000]{}", name.to_string_lossy()));
        }
        if let Some(name) = buffer.as_ref().map(Workspace::name) {
            targets.push(format!(
                "[f=segment:segment_time={PART_SECONDS}:segment_format=mpegts:segment_format_options=flush_packets=1]{name}/%06d.ts"
            ));
        }
        let output = args!["-f", "tee", targets.join("|")];
        let mut session = Self::launch(setup, output).inspect_err(|_| {
            // FFmpeg may have made the file before it gave up. The name was free, so it is ours.
            if let Some(file) = &file {
                let _ = fs::remove_file(file);
            }
        })?;
        session.file = file;
        session.buffer = buffer;
        Ok(session)
    }

    /// Starts FFmpeg and waits until the first picture arrives.
    fn launch(setup: Setup, output: Vec<OsString>) -> Result<Self> {
        let settings = &setup.settings;
        let encoder = Encoder::from_id(&settings.encoder).unwrap_or_else(best_encoder);
        let grab = setup.source.grab(settings.fps)?;
        let size = picture_size(&grab, &settings.size);
        let (width, height) = size.unwrap_or((grab.width, grab.height));
        let clock = Arc::new(Clock::default());
        let sound = Arc::new(Sound::open(settings.system_sound, settings.microphone));
        let feed = if sound.is_on() { Some(Feed::start(sound.clone(), clock.clone())?) } else { None };

        let mut list = args!["-hide_banner", "-loglevel", "info", "-nostats", "-y"];
        if let Some(feed) = &feed {
            list.extend(feed.input());
        }
        list.extend(args!["-filter_complex_threads", "4", "-filter_complex", capture::filter(&grab, size, encoder.pixel_format()), "-map", "[v]"]);
        if feed.is_some() {
            list.extend(args!["-map", "0:a", "-c:a", "aac", "-b:a", "160k"]);
        }
        list.extend(encoder.live(bitrate(width, height, settings.fps, &settings.quality), settings.fps * PART_SECONDS as u32));
        list.extend(args!["-r", settings.fps.to_string(), "-fps_mode", "cfr", "-flags", "+global_header"]);
        list.extend(output);

        let mut child = hidden(tool("ffmpeg"))
            .args(&list)
            .current_dir(&setup.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Failure::with_log("FFmpeg could not start.", e.to_string()))?;
        tie_to_app(&child);

        let log = Arc::new(Mutex::new(VecDeque::from([format!("{list:?}")])));
        let (stderr, pictures, lines) = (child.stderr.take().unwrap(), clock.clone(), log.clone());
        thread::spawn(move || {
            for line in BufReader::new(stderr).split(b'\n').map_while(std::result::Result::ok) {
                let line = String::from_utf8_lossy(&line);
                if line.starts_with("[Parsed_showinfo") {
                    if let Some(pts) = line.split("pts_time:").nth(1).and_then(|t| t.split_whitespace().next()?.parse().ok()) {
                        pictures.picture(pts);
                    }
                    continue;
                }
                let mut lines = lines.lock().unwrap();
                lines.push_back(line.trim_end().to_string());
                if lines.len() > 200 {
                    lines.remove(1);
                }
            }
        });

        let fps = settings.fps;
        let mut session = Self {
            child,
            clock,
            sound,
            feed,
            log,
            setup,
            fps,
            file: None,
            buffer: None,
            markers: Vec::new(),
            started: Instant::now(),
            warm: None,
            full_screen: capture::exclusive_full_screen(),
        };
        while !session.clock.started() {
            if session.child.try_wait()?.is_some() || session.started.elapsed() > Duration::from_secs(10) {
                return Err(session.failure("The screen could not be captured. Try another source, or another encoder."));
            }
            thread::sleep(Duration::from_millis(20));
        }
        session.started = Instant::now();
        Ok(session)
    }

    fn failure(mut self, message: &str) -> Failure {
        self.quit(Duration::ZERO);
        Failure::with_log(message, self.log_text())
    }

    fn log_text(&self) -> String {
        self.log.lock().unwrap().iter().cloned().collect::<Vec<_>>().join("\n")
    }

    /// Asks FFmpeg to finish its files, and kills it if it does not.
    fn quit(&mut self, patience: Duration) {
        if let Some(mut stdin) = self.child.stdin.take() {
            let _ = stdin.write_all(b"q");
            let _ = stdin.flush();
            let asked = Instant::now();
            while asked.elapsed() < patience && matches!(self.child.try_wait(), Ok(None)) {
                thread::sleep(Duration::from_millis(20));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.feed = None;
    }

    fn end(mut self) {
        self.quit(Duration::from_secs(1));
    }

    /// The encoder opens after the first picture. On a busy PC that can take seconds, and nothing comes through until then.
    fn is_flowing(&self) -> bool {
        self.clock.pictures() >= 10
    }

    /// Share of pictures the PC had no time for. Only steady sources can tell.
    fn lost(&self) -> f64 {
        let Some((pictures, since)) = self.warm else { return 0.0 };
        let expected = since.elapsed().as_secs_f64() * f64::from(self.fps);
        if matches!(self.setup.source, Source::Window { .. }) || since.elapsed() < Duration::from_secs(3) {
            return 0.0;
        }
        (1.0 - f64::from(self.clock.pictures() - pictures) / expected).max(0.0)
    }

    fn warning(&self) -> Option<String> {
        if self.full_screen {
            Some("A game is in exclusive full screen. If the recording is black, switch the game to borderless windowed.".into())
        } else if self.sound.microphone_missing() {
            Some("No microphone was found, so your voice is not recorded.".into())
        } else if self.lost() > 0.1 {
            Some(format!("This PC skips {:.0}% of the frames. 30 fps or Light will look smoother.", self.lost() * 100.0))
        } else {
            None
        }
    }

    fn drop_old_parts(&self) {
        let Some(buffer) = &self.buffer else { return };
        let parts = part_files(buffer);
        let keep = replay_parts(&self.setup) + 2;
        for old in parts.iter().take(parts.len().saturating_sub(keep)) {
            let _ = fs::remove_file(old);
        }
    }

    fn save(mut self, reason: Option<String>) -> Saved {
        let mut notes: Vec<_> = reason.into_iter().chain(self.warning()).collect();
        // The capture of a closed window never ends by itself.
        self.quit(Duration::from_secs(if self.setup.source.is_gone() { 2 } else { 10 }));
        let Some(raw) = self.file.take() else { return Saved::default() };
        match to_mp4(&raw, &self.markers) {
            Ok(file) => Saved { file: Some(file), notes, ..Default::default() },
            Err(mut failure) if holds_recording(&raw) => {
                notes.push(format!("It stays an MKV file, because the MP4 could not be made: {}", failure.message));
                failure.log = format!("{}\n{}", failure.log, self.log_text());
                Saved { file: Some(raw), notes, ..Default::default() }
            }
            Err(failure) => {
                let _ = fs::remove_file(&raw);
                Saved { failure: Some(Failure::with_log("Nothing was recorded.", format!("{}\n{}", failure.log, self.log_text()))), notes, ..Default::default() }
            }
        }
    }
}

/// False for an MKV with nothing but its header. A bigger file is kept even if it cannot be read, it may be repairable.
fn holds_recording(raw: &Path) -> bool {
    fs::metadata(raw).is_ok_and(|m| m.len() > MEGABYTE) || probe(&Job::quiet(), raw).is_ok()
}

/// Repacks the crash-safe MKV as MP4 and removes the MKV only when the MP4 is complete.
fn to_mp4(raw: &Path, markers: &[f64]) -> Result<PathBuf> {
    let job = Job::quiet();
    let media = probe(&job, raw)?;
    let dir = raw.parent().unwrap_or(Path::new("."));
    need_space(dir, media.size)?;
    let work = Workspace::beside(dir)?;
    let output = work.file("recording.mp4");
    let mut list = args!["-i", raw];
    if !markers.is_empty() {
        let chapters = work.file("markers.txt");
        fs::write(&chapters, chapter_list(markers, media.duration))?;
        list.extend(args!["-f", "ffmetadata", "-i", &chapters, "-map_chapters", "1"]);
    }
    list.extend(args!["-map", "0:v", "-map", "0:a?", "-c", "copy", "-movflags", "+faststart", &output]);
    ffmpeg::run(&job, &list, media.duration, "Making the MP4")?;
    let made = probe(&job, &output)?;
    if made.video.is_none() || (made.duration - media.duration).abs() > 1.0 {
        return Err(Failure::new("the new file is not complete."));
    }
    let name = raw.file_stem().unwrap_or_default().to_string_lossy();
    let file = publish(&output, dir, &name, "mp4")?;
    // The MP4 is complete. An MKV that a virus scanner still holds is no reason to report a failure.
    let _ = fs::remove_file(raw);
    Ok(file)
}

/// Markers become chapters, which players and Darzi's own timeline can jump to.
fn chapter_list(markers: &[f64], duration: f64) -> String {
    let starts: Vec<_> = std::iter::once(0.0).chain(markers.iter().copied().filter(|m| *m < duration)).collect();
    let mut text = String::from(";FFMETADATA1\n");
    for (i, start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(duration);
        let title = if i == 0 { "Start".to_string() } else { format!("Marker {i}") };
        text += &format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={:.0}\nEND={:.0}\ntitle={title}\n", start * 1000.0, end * 1000.0);
    }
    text
}

fn part_files(buffer: &Workspace) -> Vec<PathBuf> {
    let mut parts: Vec<_> = fs::read_dir(buffer.file(""))
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "ts"))
        .collect();
    parts.sort();
    parts
}

/// Pieces that make up one replay, with one more for the piece that has just begun.
fn replay_parts(setup: &Setup) -> usize {
    setup.settings.replay_seconds.clamp(10, 300) as usize / PART_SECONDS + 1
}

/// Puts the last pieces in one file, including the one that is still being written.
fn copy_last_parts(buffer: &Workspace, setup: &Setup) -> Result<(Workspace, PathBuf)> {
    let work = Workspace::beside(&setup.dir)?;
    let mut joined = File::create(work.file("replay.ts"))?;
    let parts = part_files(buffer);
    for part in parts.iter().skip(parts.len().saturating_sub(replay_parts(setup))) {
        let part = File::open(part)?;
        let whole_packets = part.metadata()?.len() / 188 * 188;
        io::copy(&mut part.take(whole_packets), &mut joined)?;
    }
    Ok((work, setup.dir.clone()))
}

fn save_replay(dir: &Path, work: &Workspace) -> Result<PathBuf> {
    let job = Job::quiet();
    let (joined, output) = (work.file("replay.ts"), work.file("replay.mp4"));
    let empty = || Failure::new("The replay buffer is still empty. Try again in a few seconds.");
    if fs::metadata(&joined)?.len() == 0 {
        return Err(empty());
    }
    ffmpeg::run(
        &job,
        &args!["-i", &joined, "-map", "0:v", "-map", "0:a?", "-c", "copy", "-movflags", "+faststart", &output],
        0.0,
        "Saving the replay",
    )?;
    if probe(&job, &output)?.duration < 0.2 {
        return Err(empty());
    }
    publish(&output, dir, &format!("{} replay", timestamp()), "mp4")
}

fn timestamp() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Removes replay buffers that a crash left behind.
pub fn clean_up(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|age| age.as_secs() > 3600));
        let buffer = entry.file_name().to_string_lossy().starts_with(".darzi-");
        let only_parts = || fs::read_dir(entry.path()).is_ok_and(|mut files| files.all(|f| f.is_ok_and(|f| f.path().extension().is_some_and(|e| e == "ts"))));
        if old && buffer && only_parts() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tested {
    pub smooth: bool,
    /// Pictures per second this PC managed when 60 were asked for.
    pub fps: f64,
}

/// Records nothing for three seconds at 60 fps and counts the pictures that made it through.
pub fn test_speed(mut setup: Setup) -> Result<Tested> {
    setup.settings.fps = 60;
    setup.settings.system_sound = false;
    setup.settings.microphone = false;
    fs::create_dir_all(&setup.dir)?;
    let session = Session::launch(setup, args!["-f", "null", "-"])?;
    while !session.is_flowing() && session.started.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(20));
    }
    thread::sleep(Duration::from_millis(500));
    let (from, started) = (session.clock.pictures(), Instant::now());
    thread::sleep(Duration::from_secs(3));
    let fps = f64::from(session.clock.pictures() - from) / started.elapsed().as_secs_f64();
    session.end();
    Ok(Tested { smooth: fps >= 58.0, fps })
}
