//! Joins H.264 pieces by stream copy and checks the result.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use crate::ffmpeg;
use crate::job::{Failure, Job, Result, Workspace};
use crate::probe::{probe, ratio};

/// One video-only MPEG-TS file. TS keeps SPS and PPS in the stream, so pieces from different
/// encoders can follow each other.
#[derive(Debug, Clone)]
pub struct Piece {
    pub file: PathBuf,
    pub frames: usize,
}

pub fn concat_list(items: &[(&Path, f64)]) -> String {
    let mut list = String::from("ffconcat version 1.0\n");
    for (file, seconds) in items {
        let path = file.to_string_lossy().replace('\\', "/").replace('\'', r"'\''");
        list.push_str(&format!("file 'file:{path}'\nduration {seconds:.6}\n"));
    }
    list
}

/// Puts every frame on an exact grid. Pieces have different decode delays, so the decode times
/// are rebuilt from the packet number, with room for the deepest B-frame reordering in use.
pub fn grid_filter(fps: &str) -> String {
    const DELAY: u32 = 5;
    let rate = format!("({})", fps.replace(':', "/"));
    format!(
        "setts=pts='round(round(PTS*TB*{rate})/{rate}/TB)':dts='round((N-{DELAY})/{rate}/TB)':duration='round(1/{rate}/TB)'"
    )
}

/// `audio` holds the arguments for the sound inputs plus the ones for the output side.
pub fn join(
    job: &Job,
    work: &Workspace,
    pieces: &[Piece],
    fps: &str,
    rotation: i32,
    audio: Option<(Vec<OsString>, Vec<OsString>)>,
    output: &Path,
) -> Result<()> {
    let rate = ratio(fps);
    let items: Vec<_> = pieces.iter().map(|p| (p.file.as_path(), p.frames as f64 / rate)).collect();
    let list = work.file("video.txt");
    fs::write(&list, concat_list(&items))?;
    let seconds: f64 = items.iter().map(|i| i.1).sum();

    let mut command = args!["-y"];
    if rotation != 0 {
        command.extend(args!["-display_rotation:v:0", rotation.to_string()]);
    }
    command.extend(args!["-f", "concat", "-safe", "0", "-i", list]);
    let output_side = match audio {
        Some((inputs, output_side)) => {
            command.extend(inputs);
            output_side
        }
        None => Vec::new(),
    };
    command.extend(args!["-map", "0:v:0", "-c:v", "copy", "-bsf:v", grid_filter(fps)]);
    command.extend(output_side);
    command.extend(args!["-t", format!("{seconds:.6}"), "-video_track_timescale", "90000"]);
    if output.extension().is_some_and(|e| e != "mkv") {
        command.extend(args!["-movflags", "+faststart"]);
    }
    command.push(output.into());
    ffmpeg::run(job, &command, seconds, "Joining")?;
    Ok(())
}

pub fn count_frames(job: &Job, file: &Path) -> Result<usize> {
    let list = args![
        "-v", "error", "-select_streams", "v:0", "-count_packets", "-show_entries", "stream=nb_read_packets",
        "-of", "csv=p=0", file
    ];
    let data = ffmpeg::capture(job, "ffprobe", &list)?;
    // MPEG-TS lists each stream twice, once under its program.
    let text = String::from_utf8_lossy(&data);
    Ok(text.lines().find_map(|line| line.trim().trim_end_matches(',').parse().ok()).unwrap_or(0))
}

/// Decodes a short window around each point. Any decoder complaint counts as a failure.
pub fn decode_around(job: &Job, file: &Path, points: &[f64]) -> Result<()> {
    for (i, point) in points.iter().enumerate() {
        job.progress(i as f64 / points.len() as f64, "Checking the joins");
        let list = args![
            "-nostdin", "-v", "error", "-ss", format!("{:.3}", (point - 0.7).max(0.0)), "-t", "1.4",
            "-i", file, "-map", "0:v:0", "-map", "0:a:0?", "-f", "null", "-"
        ];
        let complaints = decoder_output(job, &list)?;
        if !complaints.is_empty() {
            return Err(Failure::with_log("The joined video did not decode cleanly.", complaints));
        }
    }
    Ok(())
}

fn decoder_output(job: &Job, list: &[OsString]) -> Result<String> {
    // stderr is what matters here, so send it to stdout through the report-free null muxer.
    job.check()?;
    let output = ffmpeg::hidden(ffmpeg::tool("ffmpeg"))
        .args(list)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| Failure::with_log("FFmpeg could not start.", e.to_string()))?;
    let text = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() && text.is_empty() {
        return Ok("The decoder stopped early.".into());
    }
    Ok(text)
}

/// Checks frame count, length, sound length and a clean decode at every join.
pub fn validate(job: &Job, file: &Path, frames: usize, fps: &str, joins: &[f64]) -> Result<()> {
    let rate = ratio(fps);
    let expected = frames as f64 / rate;
    let media = probe(job, file)?;
    let found = count_frames(job, file)?;
    if found != frames {
        return Err(Failure::with_log(
            "The result has a wrong number of frames.",
            format!("expected {frames}, found {found}"),
        ));
    }
    let (video, audio) = stream_lengths(job, file)?;
    let allowed = 0.1 + 1.0 / rate;
    if (media.duration - expected).abs() > allowed || (video - expected).abs() > allowed {
        return Err(Failure::with_log(
            "The result has a wrong length.",
            format!("expected {expected:.3}, container {:.3}, video {video:.3}", media.duration),
        ));
    }
    if let Some(audio) = audio.filter(|a| (a - expected).abs() > allowed) {
        return Err(Failure::with_log(
            "Sound and picture have different lengths.",
            format!("expected {expected:.3}, sound {audio:.3}"),
        ));
    }
    decode_around(job, file, joins)
}

/// Real first-to-last length of the video and audio packets, not what the header claims.
fn stream_lengths(job: &Job, file: &Path) -> Result<(f64, Option<f64>)> {
    let measure = |selector: &str| -> Result<Option<f64>> {
        let list = args![
            "-v", "error", "-select_streams", selector, "-show_entries", "packet=pts_time,duration_time",
            "-of", "csv=p=0", file
        ];
        let data = ffmpeg::capture(job, "ffprobe", &list)?;
        let (mut first, mut last) = (f64::MAX, f64::MIN);
        for line in String::from_utf8_lossy(&data).lines() {
            let mut cells = line.split(',').map(|c| c.parse::<f64>().unwrap_or(0.0));
            let pts = cells.next().unwrap_or(0.0);
            first = first.min(pts);
            last = last.max(pts + cells.next().unwrap_or(0.0));
        }
        Ok((last > first).then_some(last - first.max(0.0)))
    };
    Ok((measure("v:0")?.unwrap_or(0.0), measure("a:0")?))
}
