//! What the timeline shows: thumbnails, waveform and a playable copy when the webview needs one.

use std::collections::hash_map::DefaultHasher;
use std::ffi::OsString;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::UNIX_EPOCH;

use crate::ffmpeg::{self, Encoder};
use crate::job::{need_space, Failure, Job, Result};
use crate::picture::{self, FOR_JPG};
use crate::probe::{still_input, Media};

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

/// Writes a cached file under a temporary name of its own, so two requests for the same picture never meet.
fn cached(file: PathBuf, make: impl FnOnce(&Path) -> Result<()>) -> Result<PathBuf> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    if file.exists() {
        return Ok(file);
    }
    let temp = file.with_extension(format!("{}.part", COUNT.fetch_add(1, Ordering::Relaxed)));
    let made = make(&temp).and_then(|()| {
        if fs::metadata(&temp)?.len() == 0 {
            return Err(Failure::new("There is no picture at this time."));
        }
        Ok(fs::rename(&temp, &file)?)
    });
    if made.is_err() {
        let _ = fs::remove_file(&temp);
    }
    made.map(|()| file)
}

pub fn thumbnail(job: &Job, cache: &Path, path: &Path, time: f64) -> Result<PathBuf> {
    fs::create_dir_all(cache)?;
    cached(cache.join(format!("{}-{:.2}.jpg", cache_key(path), time)), |temp| {
        let grab = |time: f64| {
            let list = args![
                "-v", "error", "-nostdin", "-y", "-threads", "1", "-ss", format!("{time:.3}"), "-i", path, "-map", "0:V:0",
                "-frames:v", "1", "-vf", format!("scale=200:112:force_original_aspect_ratio=increase:{FOR_JPG},crop=200:112,setsar=1"),
                "-q:v", "5", "-update", "1", "-f", "mjpeg", temp
            ];
            ffmpeg::capture(job, "ffmpeg", &list)
        };
        grab(time)?;
        // Seeking past the last frame gives an empty file, so step back a little.
        if fs::metadata(temp).map_or(0, |m| m.len()) == 0 {
            grab((time - 1.0).max(0.0))?;
        }
        Ok(())
    })
}

/// A frame at its full shape, for the Join preview and for cropping.
pub fn still(job: &Job, cache: &Path, path: &Path, time: f64) -> Result<PathBuf> {
    fs::create_dir_all(cache)?;
    cached(cache.join(format!("{}-{:.2}-still.jpg", cache_key(path), time)), |temp| {
        let mut list = args!["-v", "error", "-nostdin", "-y"];
        if time > 0.0 {
            // Any seek, even to zero, makes FFmpeg skip a photo.
            list.extend(args!["-ss", format!("{time:.3}")]);
        }
        list.extend(still_input(path));
        list.extend(args![
            "-i", path, "-map", "0:V:0", "-frames:v", "1",
            "-vf", format!("scale=iw*sar:ih,scale=640:640:force_original_aspect_ratio=decrease:{FOR_JPG},setsar=1"), "-q:v", "4",
            "-update", "1", "-f", "mjpeg", temp
        ]);
        ffmpeg::capture(job, "ffmpeg", &list).map(|_| ())
    })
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
/// `encode` skips the first two, for a file the webview turned down. Exports never read from it.
pub fn playable(job: &Job, cache: &Path, media: &Media, encode: bool) -> Result<PathBuf> {
    let source = PathBuf::from(&media.path);
    let direct = media.container.contains("mp4") || media.container.contains("webm") && source.extension().is_some_and(|e| e == "webm");
    if plays_in_webview(media) && direct && !encode {
        return Ok(source);
    }
    fs::create_dir_all(cache)?;
    let remux = plays_in_webview(media) && media.size < 600 << 20 && !encode;
    let best = ffmpeg::best_encoder();
    let mut ways = vec![Some(best)];
    if remux {
        // MP4 cannot hold every codec the webview plays, VP8 for one, so encoding stays as a second way.
        ways.insert(0, None);
    }
    if best != Encoder::Cpu {
        ways.push(Some(Encoder::Cpu));
    }
    let name = format!("{}{}.mp4", cache_key(&source), if encode { "-encoded" } else { "" });
    cached(cache.join(name), |temp| {
        trim_cache(cache);
        need_space(cache, if remux { media.size } else { (media.duration * 200_000.0) as u64 })?;
        let mut last = Failure::default();
        for way in ways {
            match ffmpeg::run(job, &preview_command(media, way, temp), media.duration, "Preparing the preview") {
                Err(e) if !e.cancelled => last = e,
                other => return other.map(|_| ()),
            }
        }
        Err(last)
    })
}

/// Copies the streams when there is no encoder.
fn preview_command(media: &Media, encoder: Option<Encoder>, output: &Path) -> Vec<OsString> {
    let input = args!["-i", media.path.clone(), "-map", "0:V:0", "-map", "0:a:0?"];
    let mut list = args!["-y"];
    if let Some(encoder) = encoder {
        let mut chain = vec!["scale=-2:'min(480,ih)':flags=fast_bilinear,setsar=1".to_string()];
        if let Some(video) = &media.video {
            if video.coded_height > 1200 && encoder != Encoder::Cpu {
                list.extend(args!["-hwaccel", "d3d11va"]);
            }
            if video.sar != (1, 1) {
                chain.insert(0, "scale=iw*sar:ih".into());
            }
            if video.interlaced {
                // Scaling first would melt the two halves of each picture together.
                chain.splice(0..0, picture::clean(video));
            } else {
                chain.extend(picture::clean(video));
            }
        }
        list.extend(input);
        list.extend(args!["-vf", chain.join(",")]);
        // Short keyframe distance makes scrubbing quick.
        list.extend(encoder.h264(28, 15));
        list.extend(args!["-c:a", "aac", "-b:a", "96k", "-ac", "2"]);
    } else {
        list.extend(input);
        list.extend(args!["-c", "copy"]);
    }
    list.extend(args!["-movflags", "+faststart", "-f", "mp4", output]);
    list
}

/// Drops the oldest previews once the cache is over its limit.
pub fn trim_cache(cache: &Path) {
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
