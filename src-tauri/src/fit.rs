//! Makes a video small enough for a mail or chat limit.

use std::ffi::OsString;
use std::path::Path;

use crate::ffmpeg;
use crate::job::{need_space, size_text, Failure, Job, Result, Workspace};
use crate::picture;
use crate::probe::{probe, Media, Video};

/// Bits per pixel that still look decent with x264.
const DECENT: f64 = 0.055;
const LOWEST_KBPS: f64 = 80.0;
const HEIGHTS: [u32; 6] = [1080, 720, 540, 480, 360, 240];

#[derive(Debug, PartialEq)]
struct Shape {
    width: u32,
    height: u32,
    fps: String,
}

/// The largest picture that the bits are enough for. `kbps` is for the picture alone.
fn shape(video: &Video, kbps: f64) -> Shape {
    let half_rate = video.variable_fps || video.fps > 31.0;
    let fps = if half_rate { 30.0 } else { video.fps };
    let short = video.width.min(video.height).max(1);
    let even = |side: u32, height: u32| ((f64::from(side) * f64::from(height) / f64::from(short) / 2.0).round() as u32 * 2).max(2);
    let size = |height: u32| (even(video.width, height), even(video.height, height));
    let needs = |(w, h): (u32, u32), fps: f64| f64::from(w) * f64::from(h) * fps * DECENT / 1000.0;
    let sizes: Vec<_> = std::iter::once(short).filter(|s| *s < HEIGHTS[0]).chain(HEIGHTS.into_iter().filter(|h| *h <= short)).map(size).collect();
    let picked = sizes.iter().copied().find(|s| needs(*s, fps) <= kbps).or(sizes.last().copied()).unwrap_or(size(short));
    // Smooth motion stays when there are bits to spare.
    let smooth = !video.variable_fps && needs(picked, video.fps) <= kbps;
    Shape { width: picked.0, height: picked.1, fps: if half_rate && !smooth { "30".into() } else { video.fps_ratio.clone() } }
}

pub fn run(job: &Job, media: &Media, megabytes: f64, dir: &Path, work: &Workspace, file: &Path, notes: &mut Vec<String>) -> Result<()> {
    let video = media.video.as_ref().ok_or_else(|| Failure::new("This file has no video."))?;
    if !(1.0..=100_000.0).contains(&megabytes) {
        return Err(Failure::new("Write a size of 1 MB or more."));
    }
    // Sites count a megabyte in two ways. The smaller one is safe for both.
    let limit = (megabytes * 1e6) as u64;
    if media.size <= limit {
        return Err(Failure::new(format!("This file is only {}, so it already fits.", size_text(media.size))));
    }
    need_space(dir, limit)?;
    let total = limit as f64 * 8.0 / 1000.0 / media.duration.max(0.1) * 0.97;
    let sound = match &media.audio {
        None => 0.0,
        Some(_) if total > 1200.0 => 128.0,
        Some(_) if total > 400.0 => 96.0,
        Some(_) => 48.0,
    };
    let mut kbps = total - sound;
    if kbps < LOWEST_KBPS {
        let least = (LOWEST_KBPS + 48.0) / 0.97 * media.duration * 1000.0 / 8.0 / 1e6;
        return Err(Failure::new(format!("The video is too long for {megabytes} MB. It needs at least {:.0} MB, or a shorter cut.", least.ceil())));
    }
    if !media.subtitles.is_empty() {
        notes.push("Subtitles were left out.".into());
    }
    let shape = shape(video, kbps);
    for attempt in 0..3 {
        encode(&job.part(0.0, 1.0), media, video, &shape, kbps, sound, work, file)?;
        let made = std::fs::metadata(file)?.len();
        if made <= limit {
            let found = probe(job, file)?.duration;
            if (found - media.duration).abs() > 1.0 + media.duration * 0.01 {
                return Err(Failure::with_log("The new file has a wrong length.", format!("source {:.2} s, result {found:.2} s", media.duration)));
            }
            notes.push(format!("{} became {}, at {}x{}.", size_text(media.size), size_text(made), shape.width, shape.height));
            return Ok(());
        }
        job.note(&format!("Try {} gave {made} bytes at {kbps:.0} kbps, the limit is {limit}", attempt + 1));
        kbps *= limit as f64 / made as f64 * 0.95;
    }
    Err(Failure::new(format!("The result stayed above {megabytes} MB. Try a larger size or a shorter cut.")))
}

/// Two passes, because the first one tells x264 where the bits are needed. Hardware encoders miss a size by too much.
#[allow(clippy::too_many_arguments)]
fn encode(job: &Job, media: &Media, video: &Video, shape: &Shape, kbps: f64, sound: f64, work: &Workspace, file: &Path) -> Result<()> {
    let mut filters = picture::clean(video);
    filters.push(format!("scale={}:{},setsar=1", shape.width, shape.height));
    let pass = |number: &str| -> Vec<OsString> {
        args![
            "-y", "-i", media.path.clone(), "-map", "0:V:0", "-vf", filters.join(","), "-fps_mode", "cfr", "-r", shape.fps.clone(),
            "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-b:v", format!("{kbps:.0}k"),
            "-pass:v", number, "-passlogfile:v", work.file("bits")
        ]
    };
    let mut first = pass("1");
    first.extend(args!["-an", "-f", "null", "-"]);
    ffmpeg::run(&job.part(0.0, 0.4), &first, media.duration, "Measuring the video")?;

    let mut second = pass("2");
    if media.audio.is_some() {
        second.extend(args!["-map", "0:a:0", "-c:a", "aac", "-b:a", format!("{sound:.0}k"), "-ac", if sound < 60.0 { "1" } else { "2" }]);
    }
    second.extend(args!["-movflags", "+faststart", file]);
    ffmpeg::run(&job.part(0.4, 1.0), &second, media.duration, "Making it fit")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(width: u32, height: u32, fps: f64) -> Video {
        Video { width, height, fps, fps_ratio: format!("{fps}/1"), ..Video::default() }
    }

    #[test]
    fn the_picture_follows_the_bits() {
        let wide = |kbps| shape(&video(1920, 1080, 30.0), kbps);
        assert_eq!((wide(4000.0).width, wide(4000.0).height), (1920, 1080));
        assert_eq!((wide(1600.0).width, wide(1600.0).height), (1280, 720));
        assert_eq!((wide(90.0).width, wide(90.0).height), (426, 240));
    }

    #[test]
    fn upright_and_small_videos_keep_their_shape() {
        let phone = shape(&video(1080, 1920, 30.0), 1600.0);
        assert_eq!((phone.width, phone.height), (720, 1280));
        let small = shape(&video(640, 360, 25.0), 5000.0);
        assert_eq!((small.width, small.height, small.fps.as_str()), (640, 360, "25/1"));
    }

    #[test]
    fn smooth_motion_goes_only_when_bits_are_short() {
        assert_eq!(shape(&video(1280, 720, 60.0), 9000.0).fps, "60/1");
        assert_eq!(shape(&video(1280, 720, 60.0), 1600.0).fps, "30");
    }
}
