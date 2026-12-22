use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use serde::Serialize;

use crate::job::{Failure, Job, Result};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY: u32 = 0x0000_4000;

/// Sidecars sit next to the exe when installed and in `binaries` during tests.
pub fn tool(name: &str) -> PathBuf {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(format!("{name}.exe"))));
    if let Some(path) = beside.filter(|p| p.exists()) {
        return path;
    }
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("binaries")
        .join(format!("{name}-x86_64-pc-windows-msvc.exe"));
    if dev.exists() { dev } else { PathBuf::from(format!("{name}.exe")) }
}

pub fn hidden(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Ties a child to this process, so FFmpeg dies with the app even after a crash.
pub fn tie_to_app(child: &Child) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::*;
    static JOB: OnceLock<usize> = OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        let Ok(job) = CreateJobObjectW(None, None) else { return 0 };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let _ = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of_val(&info) as u32,
        );
        job.0 as usize
    });
    if job != 0 {
        unsafe {
            let _ = AssignProcessToJobObject(HANDLE(job as *mut _), HANDLE(child.as_raw_handle()));
        }
    }
}

/// Builds an argument list from mixed strings and paths.
#[macro_export]
macro_rules! args {
    ($($arg:expr),* $(,)?) => {{
        let list: Vec<std::ffi::OsString> = vec![$(std::ffi::OsString::from($arg)),*];
        list
    }};
}

/// Runs a tool to the end and returns stdout. Honours cancel.
pub fn capture(job: &Job, name: &str, args: &[OsString]) -> Result<Vec<u8>> {
    job.check()?;
    let mut child = hidden(tool(name))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Failure::with_log(format!("{name} could not start."), e.to_string()))?;
    tie_to_app(&child);
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out = thread::spawn(move || {
        let mut data = Vec::new();
        let _ = stdout.read_to_end(&mut data);
        data
    });
    let err = thread::spawn(move || {
        let mut data = Vec::new();
        let _ = stderr.read_to_end(&mut data);
        String::from_utf8_lossy(&data).into_owned()
    });
    let status = wait(job, &mut child)?;
    let (data, log) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if status { Ok(data) } else { Err(explain(&log)) }
}

fn wait(job: &Job, child: &mut Child) -> Result<bool> {
    loop {
        if job.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Failure::cancelled());
        }
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        thread::sleep(Duration::from_millis(25));
    }
}

/// Runs ffmpeg with real progress. `seconds` is the expected output length.
/// Returns what ffmpeg printed to stderr.
pub fn run(job: &Job, args: &[OsString], seconds: f64, message: &str) -> Result<String> {
    job.check()?;
    job.progress(0.0, message);
    let shown: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
    job.note(&format!("ffmpeg {}", shown.join(" | ")));
    // Long exports leave room for other programs. On a busy PC that can make them many times slower.
    let priority = if job.is_urgent() { 0 } else { BELOW_NORMAL_PRIORITY };
    let mut child = hidden(tool("ffmpeg"))
        .creation_flags(CREATE_NO_WINDOW | priority)
        .args(["-hide_banner", "-nostdin", "-loglevel", "warning", "-progress", "pipe:1", "-stats_period", "0.25"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Failure::with_log("FFmpeg could not start.", e.to_string()))?;
    tie_to_app(&child);

    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (reporter, text) = (job.clone(), message.to_string());
    let progress = thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(std::result::Result::ok) {
            if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) {
                if seconds > 0.0 {
                    reporter.progress(us / 1e6 / seconds, &text);
                }
            }
        }
    });
    let errors = thread::spawn(move || {
        // Keep the tail only: a broken file can print a line per frame.
        let mut lines = std::collections::VecDeque::new();
        let mut reader = BufReader::new(stderr);
        let mut raw = Vec::new();
        while reader.read_until(b'\n', &mut raw).is_ok_and(|n| n > 0) {
            lines.push_back(String::from_utf8_lossy(&raw).trim_end().to_string());
            raw.clear();
            if lines.len() > 200 {
                lines.pop_front();
            }
        }
        lines.into_iter().collect::<Vec<_>>().join("\n")
    });

    let status = wait(job, &mut child);
    let _ = progress.join();
    let log = errors.join().unwrap_or_default();
    job.note(&log);
    if status? {
        job.progress(1.0, message);
        Ok(log)
    } else {
        Err(explain(&log))
    }
}

/// Turns FFmpeg output into one readable sentence.
fn explain(log: &str) -> Failure {
    let known = [
        ("No space left on device", "The disk is full."),
        ("Permission denied", "Windows did not allow access to that file or folder."),
        ("No such file or directory", "A file is missing. It may have been moved or renamed."),
        ("moov atom not found", "This video is incomplete or damaged, so it cannot be read."),
        ("Invalid data found when processing input", "This file is damaged or is not a media file."),
        ("does not contain any stream", "This file has nothing that can go into the chosen format."),
        ("Error while opening encoder", "The video encoder refused these settings."),
    ];
    let message = known
        .iter()
        .find(|(needle, _)| log.contains(needle))
        .map_or("FFmpeg stopped with an error.", |(_, text)| text);
    Failure::with_log(message, log)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Encoder {
    Qsv,
    Nvenc,
    Amf,
    MediaFoundation,
    Cpu,
}

impl Encoder {
    pub const ALL: [Encoder; 5] =
        [Encoder::Qsv, Encoder::Nvenc, Encoder::Amf, Encoder::MediaFoundation, Encoder::Cpu];

    pub fn label(self) -> &'static str {
        match self {
            Encoder::Qsv => "Intel Quick Sync",
            Encoder::Nvenc => "NVIDIA NVENC",
            Encoder::Amf => "AMD AMF",
            Encoder::MediaFoundation => "Windows Media Foundation",
            Encoder::Cpu => "CPU",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.id() == id)
    }

    pub fn id(self) -> &'static str {
        match self {
            Encoder::Qsv => "qsv",
            Encoder::Nvenc => "nvenc",
            Encoder::Amf => "amf",
            Encoder::MediaFoundation => "mediaFoundation",
            Encoder::Cpu => "cpu",
        }
    }

    pub fn pixel_format(self) -> &'static str {
        if self == Encoder::Cpu { "yuv420p" } else { "nv12" }
    }

    /// H.264 arguments. Lower quality number means better picture, as in CRF.
    pub fn h264(self, quality: u32, gop: u32) -> Vec<OsString> {
        let q = quality.to_string();
        let mut list = match self {
            Encoder::Qsv => args!["-c:v", "h264_qsv", "-preset", "veryfast", "-global_quality", q, "-look_ahead", "0"],
            Encoder::Nvenc => args!["-c:v", "h264_nvenc", "-preset", "p4", "-rc", "vbr", "-cq", q, "-b:v", "0"],
            Encoder::Amf => {
                args!["-c:v", "h264_amf", "-quality", "balanced", "-rc", "cqp", "-qp_i", q.clone(), "-qp_p", q]
            }
            Encoder::MediaFoundation => {
                let level = (100 - quality * 100 / 51).to_string();
                args!["-c:v", "h264_mf", "-hw_encoding", "1", "-rate_control", "quality", "-quality", level]
            }
            Encoder::Cpu => args!["-c:v", "libx264", "-preset", "veryfast", "-crf", q],
        };
        list.extend(args!["-pix_fmt", self.pixel_format(), "-profile:v", "high", "-g", gop.to_string()]);
        list
    }

    /// Arguments for live capture, where keeping up matters more than file size.
    pub fn live(self, kbps: u32, gop: u32) -> Vec<OsString> {
        let mut list = match self {
            Encoder::Qsv => args!["-c:v", "h264_qsv", "-preset", "veryfast", "-look_ahead", "0"],
            Encoder::Nvenc => args!["-c:v", "h264_nvenc", "-preset", "p3", "-rc", "vbr"],
            Encoder::Amf => args!["-c:v", "h264_amf", "-quality", "speed", "-rc", "vbr_peak"],
            Encoder::MediaFoundation => args!["-c:v", "h264_mf", "-hw_encoding", "1"],
            Encoder::Cpu => args!["-c:v", "libx264", "-preset", "superfast"],
        };
        let rate = |factor: f64| format!("{:.0}k", f64::from(kbps) * factor);
        list.extend(args!["-b:v", rate(1.0), "-maxrate", rate(1.5), "-bufsize", rate(2.0)]);
        list.extend(args!["-pix_fmt", self.pixel_format(), "-bf", "0", "-g", gop.to_string()]);
        list
    }

    fn works(self) -> bool {
        let mut list = args!["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=1"];
        list.extend(self.h264(23, 60));
        list.extend(args!["-f", "null", "-"]);
        capture(&Job::quiet(), "ffmpeg", &list).is_ok()
    }
}

/// Encoders that passed a real one second encode on this machine, best first.
pub fn encoders() -> &'static [Encoder] {
    static FOUND: OnceLock<Vec<Encoder>> = OnceLock::new();
    FOUND.get_or_init(|| {
        let tests: Vec<_> = Encoder::ALL.into_iter().map(|e| (e, thread::spawn(move || e.works()))).collect();
        tests.into_iter().filter_map(|(e, test)| test.join().unwrap_or(false).then_some(e)).collect()
    })
}

pub fn best_encoder() -> Encoder {
    encoders().first().copied().unwrap_or(Encoder::Cpu)
}
