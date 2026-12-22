//! What the timeline shows: thumbnails, waveform and a playable copy when the webview needs one.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::ffmpeg;
use crate::job::{need_space, Job, Result};
use crate::picture;
use crate::probe::Media;

const CACHE_LIMIT: u64 = 1 << 30;

/// Changes when the file does, so an edited file never shows an old preview.
fn cache_key(path: &Path) -> String {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    if let Ok(meta) = fs::metadata(path) {
        meta.len().hash(&mut hasher);
        let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        modified.map(|d| d.as_nanos()).hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}

pub fn thumbnail(job: &Job, cache: &Path, path: &Path, time: f64) -> Result<PathBuf> {
    fs::create_dir_all(cache)?;
    let file = cache.join(format!("{}-{:.2}.jpg", cache_key(path), time));
    if file.exists() {
        return Ok(file);
    }
    let temp = file.with_extension("part");
    let grab = |time: f64| {
        let list = args![
            "-v", "error", "-nostdin", "-y", "-threads", "1", "-ss", format!("{time:.3}"), "-i", path, "-map", "0:V:0",
            "-frames:v", "1", "-vf", "scale=200:112:force_original_aspect_ratio=increase,crop=200:112,setsar=1",
            "-q:v", "5", "-update", "1", "-f", "mjpeg", temp.clone()
        ];
        ffmpeg::capture(job, "ffmpeg", &list)
    };
    grab(time)?;
    // Seeking past the last frame gives an empty file, so step back a little.
    if fs::metadata(&temp).map_or(0, |m| m.len()) == 0 {
        grab((time - 1.0).max(0.0))?;
    }
    fs::rename(&temp, &file)?;
    Ok(file)
}

/// A frame at its full shape, for the Join preview.
pub fn still(job: &Job, cache: &Path, path: &Path, time: f64) -> Result<PathBuf> {
    fs::create_dir_all(cache)?;
    let file = cache.join(format!("{}-{:.2}-still.jpg", cache_key(path), time));
    if !file.exists() {
        let temp = file.with_extension("part");
        let list = args![
            "-v", "error", "-nostdin", "-y", "-ss", format!("{time:.3}"), "-i", path, "-map", "0:V:0", "-frames:v", "1",
            "-vf", "scale=iw*sar:ih,scale=640:640:force_original_aspect_ratio=decrease,setsar=1", "-q:v", "4",
            "-update", "1", "-f", "mjpeg", temp.clone()
        ];
        ffmpeg::capture(job, "ffmpeg", &list)?;
        fs::rename(&temp, &file)?;
    }
    Ok(file)
}

#[derive(serde::Serialize)]
pub struct Waveform {
    pub per_second: f64,
    /// Peak loudness of each slice, 0 to 255.
    pub peaks: Vec<u8>,
}

pub fn waveform(job: &Job, media: &Media) -> Result<Waveform> {
    const RATE: f64 = 8000.0;
    let per_second = (40_000.0 / media.duration.max(1.0)).clamp(1.0, 50.0);
    if media.audio.is_none() {
        return Ok(Waveform { per_second, peaks: Vec::new() });
    }
    let list = args![
        "-v", "error", "-nostdin", "-vn", "-i", media.path.clone(), "-map", "0:a:0", "-af",
        "aresample=8000:async=1:first_pts=0", "-ac", "1", "-c:a", "pcm_s8", "-f", "s8", "-"
    ];
    let samples = ffmpeg::capture(job, "ffmpeg", &list)?;
    let slice = (RATE / per_second) as usize;
    let peaks = samples
        .chunks(slice.max(1))
        .map(|c| c.iter().map(|&s| (s as i8).unsigned_abs()).max().unwrap_or(0).saturating_mul(2))
        .collect();
    Ok(Waveform { per_second: RATE / slice.max(1) as f64, peaks })
}

fn plays_in_webview(media: &Media) -> bool {
    let Some(video) = &media.video else { return false };
    let picture = matches!(video.codec.as_str(), "h264" | "vp8" | "vp9" | "av1")
        && matches!(video.pixel_format.as_str(), "yuv420p" | "yuvj420p")
        && video.coded_height <= 2160;
    let sound = media
        .audio
        .as_ref()
        .is_none_or(|a| matches!(a.codec.as_str(), "aac" | "mp3" | "opus" | "vorbis" | "flac"));
    picture && sound
}

/// A file the webview can play: the source itself, a quick remux, or a small encoded copy.
/// Exports never read from it.
pub fn playable(job: &Job, cache: &Path, media: &Media) -> Result<PathBuf> {
    let source = PathBuf::from(&media.path);
    let direct = media.container.contains("mp4") || media.container.contains("webm") && source.extension().is_some_and(|e| e == "webm");
    if plays_in_webview(media) && direct {
        return Ok(source);
    }
    fs::create_dir_all(cache)?;
    let file = cache.join(format!("{}.mp4", cache_key(&source)));
    if file.exists() {
        return Ok(file);
    }
    trim_cache(cache);
    let temp = file.with_extension("part");
    let video = media.video.as_ref();
    let mut list = args!["-y"];
    let remux = plays_in_webview(media) && media.size < 600 << 20;
    if remux {
        need_space(cache, media.size)?;
        list.extend(args!["-i", media.path.clone(), "-map", "0:V:0", "-map", "0:a:0?", "-c", "copy"]);
    } else {
        need_space(cache, (media.duration * 200_000.0) as u64)?;
        if video.is_some_and(|v| v.coded_height > 1200) {
            list.extend(args!["-hwaccel", "d3d11va"]);
        }
        let mut chain = vec!["scale=-2:'min(480,ih)':flags=fast_bilinear,setsar=1".to_string()];
        if let Some(video) = video {
            if video.sar != (1, 1) {
                chain.insert(0, "scale=iw*sar:ih".into());
            }
            chain.extend(picture::clean(video));
        }
        list.extend(args!["-i", media.path.clone(), "-map", "0:V:0", "-map", "0:a:0?", "-vf", chain.join(",")]);
        // Short keyframe distance makes scrubbing quick.
        list.extend(ffmpeg::best_encoder().h264(28, 15));
        list.extend(args!["-c:a", "aac", "-b:a", "96k", "-ac", "2"]);
    }
    list.extend(args!["-movflags", "+faststart", "-f", "mp4", temp.clone()]);
    if let Err(e) = ffmpeg::run(job, &list, media.duration, "Preparing the preview") {
        let _ = fs::remove_file(&temp);
        return Err(e);
    }
    fs::rename(&temp, &file)?;
    Ok(file)
}

/// Drops the oldest previews once the cache is over its limit.
fn trim_cache(cache: &Path) {
    let Ok(entries) = fs::read_dir(cache) else { return };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|e| e.metadata().ok().map(|m| (m.modified().unwrap_or(UNIX_EPOCH), m.len(), e.path())))
        .collect();
    files.sort();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    for (_, size, path) in files {
        if total <= CACHE_LIMIT {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}
