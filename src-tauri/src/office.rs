use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::ffmpeg::{hidden, tie_to_app};
use crate::job::{Failure, Job, Result, Workspace};

const TIMEOUT: Duration = Duration::from_secs(180);
const SCRIPT: &str = include_str!("office.ps1");

/// COM applications are not safe to drive from two jobs at once.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

pub fn installed() -> bool {
    ["WINWORD.EXE", "EXCEL.EXE", "POWERPNT.EXE"].iter().any(|exe| {
        let key = format!(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}");
        hidden("reg").args(["query", &key]).output().is_ok_and(|o| o.status.success())
    })
}

pub fn to_pdf(job: &Job, app: &str, source: &Path, work: &Workspace) -> Result<PathBuf> {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    job.progress(0.05, "Starting Office");
    // Office gets a copy with a short plain name. The real file is never opened.
    let ext = source.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let copy = work.file(&format!("document.{ext}"));
    fs::copy(source, &copy)?;
    let script = work.file("office.ps1");
    // Windows PowerShell reads a script as UTF-8 only when it starts with a byte order mark.
    fs::write(&script, format!("\u{feff}{SCRIPT}"))?;
    let target = work.file("document.pdf");

    let mut child = hidden("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .args(["-App", app, "-Source"])
        .arg(&copy)
        .arg("-Target")
        .arg(&target)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Failure::with_log("Office could not be started.", e.to_string()))?;
    tie_to_app(&child);

    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = lines.clone();
    let stdout = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(std::result::Result::ok) {
            sink.lock().unwrap().push(line);
        }
    });

    let started = Instant::now();
    let stopped = loop {
        if child.try_wait()?.is_some() {
            break None;
        }
        if job.is_cancelled() {
            break Some(Failure::cancelled());
        }
        if started.elapsed() > TIMEOUT {
            break Some(Failure::new("Office took too long and was stopped. The file may be waiting for an answer in a hidden window."));
        }
        // Office reports nothing while it works, so this only shows that time is passing.
        let passed = started.elapsed().as_secs_f64();
        job.progress(0.1 + 0.8 * (1.0 - (-passed / 15.0).exp()), "Office is making the PDF");
        thread::sleep(Duration::from_millis(100));
    };
    if let Some(failure) = stopped {
        let _ = child.kill();
        let _ = child.wait();
        stop_office(&lines.lock().unwrap());
        return Err(failure);
    }
    let _ = reader.join();
    let log = lines.lock().unwrap().join("\n");
    job.note(&log);
    let is_pdf = fs::read(&target).is_ok_and(|data| data.starts_with(b"%PDF"));
    if !log.contains("DONE") || !is_pdf {
        return Err(Failure::with_log("Office could not turn this file into a PDF. It may be locked or damaged.", log));
    }
    job.progress(1.0, "Done");
    Ok(target)
}

/// Stops the hidden instance that the script started. An instance with a window on screen is in use, so it stays.
fn stop_office(lines: &[String]) {
    for pid in lines.iter().filter_map(|l| l.strip_prefix("PID ")?.trim().parse::<u32>().ok()) {
        let command = format!("Get-Process -Id {pid} | Where-Object MainWindowHandle -eq 0 | Stop-Process -Force");
        let _ = hidden("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", &command]).output();
    }
}
