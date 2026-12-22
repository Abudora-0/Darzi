//! Pictures taken out of a video: one frame as a PNG, or a short part as a GIF.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::cut::{output_dir, Output, Segment};
use crate::ffmpeg;
use crate::job::{publish, stem, Failure, Job, Result, Workspace};
use crate::picture;
use crate::probe::{Frames, Media};

/// GIF has no real compression. Past this length nobody wants the file.
pub const GIF_LIMIT: f64 = 120.0;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameRequest {
    pub path: PathBuf,
    pub time: f64,
    pub output_dir: Option<PathBuf>,
}

pub fn frame(job: &Job, media: &Media, frames: &Frames, request: &FrameRequest) -> Result<Output> {
    let video = media.video.as_ref().ok_or_else(|| Failure::new("This file has no video."))?;
    let time = frames.shown_at(request.time);
    let dir = output_dir(&request.path, request.output_dir.as_deref());
    let work = Workspace::beside(&dir)?;
    let file = work.file("frame.png");
    let mut filters = picture::clean(video);
    filters.push(format!("scale={}:{},setsar=1", video.width, video.height));
    let list = args![
        "-y", "-ss", format!("{:.6}", (time - 0.001).max(0.0)), "-i", request.path.clone(), "-map", "0:V:0", "-frames:v", "1",
        "-vf", filters.join(","), "-pix_fmt", "rgb24", "-c:v", "png", "-f", "image2pipe", file.clone()
    ];
    ffmpeg::run(job, &list, 0.0, "Saving the frame")?;
    if std::fs::metadata(&file).map_or(0, |m| m.len()) == 0 {
        return Err(Failure::new("There is no picture at this point of the video."));
    }
    let ms = (time * 1000.0).round() as u64;
    let clock = format!("{:02}-{:02}-{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000);
    let path = publish(&file, &dir, &format!("{} frame {clock}", stem(&request.path)), "png")?;
    Ok(Output { files: vec![path.to_string_lossy().into_owned()], notes: Vec::new() })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Gif {
    pub width: u32,
    pub fps: u32,
}

impl Default for Gif {
    fn default() -> Self {
        Self { width: 480, fps: 15 }
    }
}

/// Makes one GIF from one or more parts of a video.
pub fn gif(job: &Job, work: &Workspace, media: &Media, segments: &[Segment], options: &Gif, output: &Path) -> Result<()> {
    let video = media.video.as_ref().ok_or_else(|| Failure::new("This file has no video."))?;
    let seconds: f64 = segments.iter().map(|s| s.end - s.start).sum();
    if seconds > GIF_LIMIT {
        return Err(Failure::new("A GIF this long would be huge. Keep it under 2 minutes, or save it as MP4."));
    }
    let from = (segments.iter().map(|s| s.start).fold(f64::MAX, f64::min) - 0.001).max(0.0);
    let to = segments.iter().map(|s| s.end).fold(0.0, f64::max);
    let input = args!["-y", "-ss", format!("{from:.6}"), "-t", format!("{:.6}", to - from + 0.5), "-i", media.path.clone()];

    let width = options.width.clamp(64, 1920).min(video.width.max(1));
    let height = (f64::from(width) * f64::from(video.height) / f64::from(video.width.max(1))).round().max(1.0);
    let mut steps = vec![format!("fps={}", options.fps.clamp(1, 50))];
    steps.extend(picture::clean(video));
    steps.push(format!("scale={width}:{height}:flags=lanczos,setsar=1"));
    let kept = format!("{};[kept]{}", picture::keep("[0:V:0]", segments, from, "[kept]"), steps.join(","));

    // The palette gets a pass of its own. In one pass FFmpeg would hold every frame in memory.
    let palette = work.file("palette.png");
    let mut list = input.clone();
    list.extend(args!["-filter_complex", format!("{kept},palettegen=stats_mode=diff"), "-frames:v", "1", "-f", "image2pipe", "-c:v", "png", palette.clone()]);
    ffmpeg::run(&job.part(0.0, 0.45), &list, seconds, "Choosing the colors")?;

    let mut list = input;
    list.extend(args![
        "-i", palette, "-filter_complex", format!("{kept}[small];[small][1:v]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle"),
        "-f", "gif", output
    ]);
    ffmpeg::run(&job.part(0.45, 1.0), &list, seconds, "Making the GIF")?;
    let found = crate::probe::probe(job, output)?.duration;
    if (found - seconds).abs() > 0.5 {
        return Err(Failure::with_log("The GIF has a wrong length.", format!("expected {seconds:.2} s, result {found:.2} s")));
    }
    Ok(())
}
