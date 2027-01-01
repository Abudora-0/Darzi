use std::ffi::OsString;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::ffmpeg;
use crate::job::{Failure, Job, Result};

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Video {
    pub index: u32,
    pub codec: String,
    pub profile: String,
    /// Coded size, before rotation and pixel aspect ratio.
    pub coded_width: u32,
    pub coded_height: u32,
    /// Size as a player shows it.
    pub width: u32,
    pub height: u32,
    pub rotation: i32,
    pub sar: (u32, u32),
    pub fps: f64,
    pub fps_ratio: String,
    pub variable_fps: bool,
    pub pixel_format: String,
    pub hdr: bool,
    pub transfer: String,
    /// Empty or "unknown" when the file does not say.
    pub color_space: String,
    pub interlaced: bool,
    pub start: f64,
    /// Hash of codec parameters (SPS and PPS). Equal hashes are safe to join by copy.
    pub params: String,
    pub time_base: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Audio {
    pub index: u32,
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub params: String,
    pub start: f64,
    /// Real length of the sound, which can differ from the file. None when the file does not say.
    pub length: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub path: String,
    pub name: String,
    pub container: String,
    pub duration: f64,
    /// Container start time. FFmpeg seeks count from here, packet times do not.
    pub start: f64,
    pub size: u64,
    pub video: Option<Video>,
    pub audio: Option<Audio>,
    /// Codec names of every sound track, the first one included.
    pub sounds: Vec<String>,
    /// Codec names of every subtitle stream.
    pub subtitles: Vec<String>,
    /// A photo or other single picture, which has no length of its own.
    pub still: bool,
    /// Chapter starts, which is where a recording keeps its markers.
    pub chapters: Vec<f64>,
}

/// Options to open a photo by its exact name. FFmpeg would read a percent sign in it as a counter.
pub fn still_input(path: &Path) -> Vec<OsString> {
    let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if path.to_string_lossy().contains('%') && PICTURES.contains(&kind.as_str()) { args!["-f", "image2", "-pattern_type", "none"] } else { Vec::new() }
}

const PICTURES: [&str; 7] = ["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"];

fn number(value: &Value) -> f64 {
    value.as_f64().or_else(|| value.as_str()?.parse().ok()).unwrap_or(0.0)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

pub fn ratio(value: &str) -> f64 {
    let mut parts = value.split(['/', ':']).filter_map(|p| p.parse::<f64>().ok());
    match (parts.next(), parts.next()) {
        (Some(n), Some(d)) if d > 0.0 => n / d,
        (Some(n), None) => n,
        _ => 0.0,
    }
}

pub fn probe(job: &Job, path: &Path) -> Result<Media> {
    let size = std::fs::metadata(path).map_err(|_| Failure::new("This file is missing or cannot be read."))?.len();
    let mut list = args!["-v", "error", "-show_format", "-show_streams", "-show_chapters", "-show_data_hash", "md5", "-of", "json"];
    list.extend(still_input(path));
    list.push(path.into());
    let json: Value = serde_json::from_slice(&ffmpeg::capture(job, "ffprobe", &list)?)
        .map_err(|e| Failure::with_log("The file details could not be read.", e.to_string()))?;
    let empty = Vec::new();
    let streams = json["streams"].as_array().unwrap_or(&empty);
    let of_type = |kind: &'static str| streams.iter().filter(move |s| s["codec_type"] == kind);

    let mut video = of_type("video").find(|s| s["disposition"]["attached_pic"] != 1).map(read_video);
    let audio = of_type("audio").next().map(|s| Audio {
        index: number(&s["index"]) as u32,
        codec: text(&s["codec_name"]),
        sample_rate: number(&s["sample_rate"]) as u32,
        channels: number(&s["channels"]) as u32,
        params: text(&s["extradata_hash"]),
        start: number(&s["start_time"]),
        // Matroska gives the length of the whole file here, and marks its streams with this tag.
        length: Some(number(&s["duration"])).filter(|d| *d > 0.0 && s["tags"]["DURATION"].is_null()),
    });
    let mut duration = number(&json["format"]["duration"]);
    if duration <= 0.0 {
        duration = streams.iter().map(|s| number(&s["duration"])).fold(0.0, f64::max);
    }
    let container = text(&json["format"]["format_name"]);
    let still = container == "image2" || container.ends_with("_pipe");
    if still {
        duration = 0.0;
        if let Some(video) = video.as_mut().filter(|v| v.codec == "mjpeg") {
            turn_photo(job, path, video)?;
        }
    } else if duration <= 0.0 && (video.is_some() || audio.is_some()) {
        duration = measure(job, path)? - number(&json["format"]["start_time"]);
    }
    Ok(Media {
        path: path.to_string_lossy().into_owned(),
        name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        container,
        still,
        duration,
        start: number(&json["format"]["start_time"]),
        size,
        video,
        audio,
        sounds: of_type("audio").map(|s| text(&s["codec_name"])).collect(),
        subtitles: of_type("subtitle").map(|s| text(&s["codec_name"])).collect(),
        chapters: json["chapters"].as_array().unwrap_or(&empty).iter().map(|c| number(&c["start_time"])).filter(|t| *t > 0.0).collect(),
    })
}

/// Cameras store photos sideways with a note on how to turn them. For a photo, ffprobe gives that note with the picture itself.
fn turn_photo(job: &Job, path: &Path, video: &mut Video) -> Result<()> {
    let mut list = args!["-v", "error", "-select_streams", "v:0", "-show_entries", "frame_side_data=rotation", "-of", "json"];
    list.extend(still_input(path));
    list.push(path.into());
    let json: Value = serde_json::from_slice(&ffmpeg::capture(job, "ffprobe", &list)?).unwrap_or_default();
    video.rotation = rotation(&json["frames"][0]["side_data_list"]);
    if video.rotation % 180 == 90 {
        std::mem::swap(&mut video.width, &mut video.height);
    }
    Ok(())
}

fn rotation(side_data: &Value) -> i32 {
    let found = side_data.as_array().and_then(|list| list.iter().find_map(|d| d["rotation"].as_f64()));
    found.map_or(0, |r| (r as i32).rem_euclid(360))
}

/// Reads the whole file for its last time stamp. A recording that was cut off by a crash has no length written down.
fn measure(job: &Job, path: &Path) -> Result<f64> {
    let list = args!["-v", "quiet", "-show_entries", "packet=pts_time", "-of", "csv=p=0", path];
    let text = ffmpeg::capture(job, "ffprobe", &list)?;
    Ok(String::from_utf8_lossy(&text).lines().filter_map(|l| l.trim_end_matches(',').parse().ok()).fold(0.0, f64::max))
}

fn read_video(s: &Value) -> Video {
    let (coded_width, coded_height) = (number(&s["width"]) as u32, number(&s["height"]) as u32);
    let rotation = rotation(&s["side_data_list"]);
    let sar = text(&s["sample_aspect_ratio"]);
    let mut parts = sar.split(':').filter_map(|p| p.parse::<u32>().ok());
    let sar = match (parts.next(), parts.next()) {
        (Some(n), Some(d)) if n > 0 && d > 0 => (n, d),
        _ => (1, 1),
    };
    let shown = (f64::from(coded_width) * f64::from(sar.0) / f64::from(sar.1)).round() as u32;
    let (width, height) =
        if rotation % 180 == 90 { (coded_height, shown) } else { (shown, coded_height) };

    let (average, nominal) = (text(&s["avg_frame_rate"]), text(&s["r_frame_rate"]));
    let (average_fps, nominal_fps) = (ratio(&average), ratio(&nominal));
    let variable_fps = average_fps > 0.0 && (average_fps - nominal_fps).abs() / average_fps > 0.01;
    let (fps, fps_ratio) = if average_fps > 0.0 && !variable_fps {
        (average_fps, average)
    } else if average_fps > 0.0 && nominal_fps > 240.0 {
        // Some phones give their clock rate here, such as 90000.
        (average_fps.round().max(1.0), format!("{:.0}", average_fps.round().max(1.0)))
    } else {
        (nominal_fps, nominal)
    };
    let transfer = text(&s["color_transfer"]);
    Video {
        index: number(&s["index"]) as u32,
        codec: text(&s["codec_name"]),
        profile: text(&s["profile"]),
        coded_width,
        coded_height,
        width,
        height,
        rotation,
        sar,
        fps,
        fps_ratio,
        variable_fps,
        pixel_format: text(&s["pix_fmt"]),
        hdr: transfer == "smpte2084" || transfer == "arib-std-b67",
        transfer,
        color_space: text(&s["color_space"]),
        interlaced: !matches!(s["field_order"].as_str(), None | Some("progressive" | "unknown")),
        start: number(&s["start_time"]),
        params: text(&s["extradata_hash"]),
        time_base: text(&s["time_base"]),
    }
}

/// Every video frame time and every keyframe time, in seconds from the container start.
#[derive(Debug, Clone, Default)]
pub struct Frames {
    pub times: Vec<f64>,
    pub keys: Vec<f64>,
}

impl Frames {
    /// Reads packet headers only, no decoding.
    pub fn read(job: &Job, media: &Media) -> Result<Self> {
        let Some(video) = &media.video else { return Ok(Self::default()) };
        let list = args![
            "-v", "error", "-select_streams", video.index.to_string(),
            "-show_entries", "packet=pts_time,dts_time,flags", "-of", "csv=p=0", media.path.clone(),
        ];
        let data = ffmpeg::capture(job, "ffprobe", &list)?;
        let mut frames = Self::default();
        for line in String::from_utf8_lossy(&data).lines() {
            let mut cells = line.split(',');
            let pts = cells.next().and_then(|v| v.parse::<f64>().ok());
            let dts = cells.next().and_then(|v| v.parse::<f64>().ok());
            let flags = cells.next().unwrap_or_default();
            // D marks packets a player must drop, such as MP4 edit list pre-roll.
            let Some(time) = pts.or(dts).filter(|_| !flags.contains('D')) else { continue };
            let time = time - media.start;
            frames.times.push(time);
            if flags.starts_with('K') {
                frames.keys.push(time);
            }
        }
        frames.times.sort_by(f64::total_cmp);
        frames.keys.sort_by(f64::total_cmp);
        Ok(frames)
    }

    pub fn key_at_or_before(&self, time: f64) -> f64 {
        let next = self.keys.partition_point(|&k| k <= time + 1e-4);
        if next == 0 { self.keys.first().copied().unwrap_or(0.0) } else { self.keys[next - 1] }
    }

    pub fn key_at_or_after(&self, time: f64) -> Option<f64> {
        self.keys.get(self.keys.partition_point(|&k| k < time - 1e-4)).copied()
    }

    /// The first frame shown at or after a time, or None past the last frame.
    pub fn snap(&self, time: f64) -> Option<f64> {
        self.times.get(self.times.partition_point(|&t| t < time - 1e-3)).copied()
    }

    /// Start time of the frame that is on screen at a time.
    pub fn shown_at(&self, time: f64) -> f64 {
        let next = self.times.partition_point(|&t| t <= time + 1e-4);
        self.times.get(next.saturating_sub(1)).copied().unwrap_or(0.0)
    }

    pub fn count(&self, from: f64, to: f64) -> usize {
        self.times.partition_point(|&t| t < to - 1e-3) - self.times.partition_point(|&t| t < from - 1e-3)
    }
}
