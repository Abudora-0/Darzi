use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cut::Output;
use crate::ffmpeg::{self, Encoder};
use crate::job::{need_space, publish, safe_name, Failure, Job, Result, Workspace};
use crate::picture::{self, Fit};
use crate::probe::{probe, ratio, Frames, Media};
use crate::stitch::{self, Piece};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub width: u32,
    pub height: u32,
    /// A rate FFmpeg understands, such as "30" or "30000/1001".
    pub fps: String,
    pub fit: Fit,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinRequest {
    pub paths: Vec<PathBuf>,
    pub target: Target,
    /// mp4, mkv or mov
    pub format: String,
    pub name: String,
    pub output_dir: Option<PathBuf>,
}

/// Decision for one clip, shown in the list before the job starts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub copy: bool,
    pub differs: Vec<String>,
    /// Things handled on the way, such as silence for a clip with no sound.
    pub handled: Vec<String>,
    pub upscaled: bool,
}

pub fn judge(media: &Media, target: &Target) -> Verdict {
    let mut verdict = Verdict { copy: false, differs: Vec::new(), handled: Vec::new(), upscaled: false };
    let Some(video) = &media.video else {
        verdict.differs.push("no video".into());
        return verdict;
    };
    let differs = &mut verdict.differs;
    let (clip, wanted) = (
        f64::from(video.width) / f64::from(video.height.max(1)),
        f64::from(target.width) / f64::from(target.height.max(1)),
    );
    if (clip - wanted).abs() / wanted > 0.01 {
        differs.push("shape".into());
    } else if (video.width, video.height) != (target.width, target.height) {
        differs.push("size".into());
    }
    if video.variable_fps {
        differs.push("variable rate".into());
    } else if (video.fps - ratio(&target.fps)).abs() > 0.005 {
        differs.push("rate".into());
    }
    if video.codec != "h264" {
        differs.push("codec".into());
    }
    if video.hdr {
        differs.push("HDR color".into());
    } else if video.pixel_format != "yuv420p" {
        differs.push("pixel format".into());
    }
    if video.sar != (1, 1) {
        differs.push("pixel shape".into());
    }
    if video.rotation != 0 {
        differs.push("rotation".into());
    }
    if video.interlaced {
        differs.push("interlaced".into());
    }
    verdict.copy = verdict.differs.is_empty();
    if media.audio.is_none() {
        verdict.handled.push("silence added".into());
    }
    if video.rotation != 0 {
        verdict.handled.push("turned upright".into());
    }
    let (w, _) = picture::scaled(video, target.width, target.height, target.fit == Fit::Crop);
    verdict.upscaled = f64::from(w) > f64::from(video.width) * 1.25;
    verdict
}

struct Clip {
    media: Media,
    copy: bool,
}

pub fn run(job: &Job, request: &JoinRequest) -> Result<Output> {
    if request.paths.len() < 2 {
        return Err(Failure::new("Add at least two clips to join."));
    }
    let target = &request.target;
    if target.width < 16 || target.height < 16 || target.width % 2 != 0 || target.height % 2 != 0 {
        return Err(Failure::new("The target width and height must be even numbers of at least 16."));
    }
    if !(1.0..=240.0).contains(&ratio(&target.fps)) {
        return Err(Failure::new("The target frame rate must be between 1 and 240."));
    }
    job.progress(0.0, "Reading the clips");
    let mut clips = Vec::new();
    for path in &request.paths {
        let media = probe(job, path)?;
        if media.video.is_none() {
            return Err(Failure::new(format!("{} has no video.", media.name)));
        }
        let copy = judge(&media, target).copy;
        clips.push(Clip { media, copy });
    }

    let dir = crate::cut::output_dir(&request.paths[0], request.output_dir.as_deref());
    // Pieces, PCM sound and the final file exist at the same time.
    let seconds: f64 = clips.iter().map(|c| c.media.duration).sum();
    let megabits = f64::from(target.width * target.height) * ratio(&target.fps) * 0.12 / 1e6;
    let copied: u64 = clips.iter().filter(|c| c.copy).map(|c| c.media.size).sum();
    need_space(&dir, (seconds * (megabits * 1e6 / 8.0 * 2.0 + 192_000.0)) as u64 + copied * 2)?;
    let work = Workspace::beside(&dir)?;
    let output = work.file(&format!("joined.{}", request.format));
    let mut notes = Vec::new();

    let mixed = clips.iter().any(|c| c.copy);
    match attempt(job, &work, &clips, target, &output, false, &mut notes) {
        Err(e) if !e.cancelled && mixed => {
            job.note(&format!("Copy join rejected: {} {}", e.message, e.log));
            notes.push("Copying some clips did not pass the check, so every clip was normalized.".into());
            attempt(job, &work, &clips, target, &output, true, &mut notes)?;
        }
        other => other?,
    }
    job.check()?;
    let name = Some(safe_name(&request.name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Joined video".into());
    let path = publish(&output, &dir, &name, &request.format)?;
    notes.dedup();
    Ok(Output { files: vec![path.to_string_lossy().into_owned()], notes })
}

fn attempt(
    job: &Job,
    work: &Workspace,
    clips: &[Clip],
    target: &Target,
    output: &Path,
    normalize_all: bool,
    notes: &mut Vec<String>,
) -> Result<()> {
    let rate = ratio(&target.fps);
    // Weight progress by work: decoding cost follows source pixels, copies are nearly free.
    let costs: Vec<f64> = clips
        .iter()
        .map(|c| {
            let v = c.media.video.as_ref().unwrap();
            let source = f64::from(v.coded_width * v.coded_height) * v.fps;
            let made = f64::from(target.width * target.height) * rate;
            c.media.duration * if c.copy && !normalize_all { made * 0.05 } else { source + made }
        })
        .collect();
    let total: f64 = costs.iter().sum::<f64>().max(1.0);

    let mut encoder = ffmpeg::best_encoder();
    let (mut pieces, mut sounds, mut joins) = (Vec::new(), Vec::new(), Vec::new());
    let (mut frames, mut done) = (0, 0.0);
    for (i, clip) in clips.iter().enumerate() {
        let step = job.part(done / total * 0.88, (done + costs[i]) / total * 0.88);
        done += costs[i];
        let piece = work.file(&format!("clip-{i}.ts"));
        let count = if clip.copy && !normalize_all {
            copy_video(&step, clip, i, &piece)?
        } else {
            let count = ((clip.media.duration * rate).round() as usize).max(1);
            let label = format!("Normalizing clip {:02}", i + 1);
            let mut result = normalize(&step, &clip.media, target, encoder, count, &label, &piece);
            if encoder != Encoder::Cpu && result.as_ref().is_err_and(|e| !e.cancelled) {
                job.note(&format!("{} failed: {}", encoder.label(), result.unwrap_err().log));
                notes.push(format!("{} failed on clip {:02}, so the CPU was used.", encoder.label(), i + 1));
                encoder = Encoder::Cpu;
                result = normalize(&step, &clip.media, target, encoder, count, &label, &piece);
            }
            result?;
            count
        };
        let found = stitch::count_frames(job, &piece)?;
        if found != count {
            return Err(Failure::with_log(
                format!("Clip {:02} came out with a wrong number of frames.", i + 1),
                format!("expected {count}, found {found}"),
            ));
        }
        let sound = work.file(&format!("clip-{i}.w64"));
        make_sound(&step.part(0.98, 1.0), &clip.media, count as f64 / rate, &sound)?;
        sounds.push((sound, count as f64 / rate));
        if frames > 0 {
            joins.push(frames as f64 / rate);
        }
        frames += count;
        pieces.push(Piece { file: piece, frames: count });
    }

    let list = work.file("sound.txt");
    let items: Vec<_> = sounds.iter().map(|(file, seconds)| (file.as_path(), *seconds)).collect();
    fs::write(&list, stitch::concat_list(&items))?;
    // Sound is joined as PCM and encoded once: joining AAC files would leave gaps at every join.
    let audio = (
        args!["-f", "concat", "-safe", "0", "-i", list],
        args!["-map", "1:a:0", "-c:a", "aac", "-b:a", "192k"],
    );
    stitch::join(&job.part(0.88, 0.95), work, &pieces, &target.fps, 0, Some(audio), output)?;
    stitch::validate(&job.part(0.95, 1.0), output, frames, &target.fps, &joins)
}

fn copy_video(job: &Job, clip: &Clip, index: usize, piece: &Path) -> Result<usize> {
    let count = Frames::read(job, &clip.media)?.times.len();
    let list = args![
        "-y", "-i", clip.media.path.clone(), "-map", "0:V:0", "-an", "-sn", "-dn", "-c:v", "copy",
        "-bsf:v", "h264_mp4toannexb", "-muxdelay", "0", "-muxpreload", "0", "-f", "mpegts", piece
    ];
    ffmpeg::run(job, &list, clip.media.duration, &format!("Copying clip {:02}", index + 1))?;
    Ok(count)
}

/// Hardware decoding pays off for large frames. FFmpeg falls back to software by itself.
fn decode_hint(media: &Media) -> Vec<OsString> {
    match &media.video {
        Some(v) if v.coded_height > 1200 && matches!(v.codec.as_str(), "h264" | "hevc" | "vp9") => {
            args!["-hwaccel", "d3d11va"]
        }
        _ => Vec::new(),
    }
}

fn normalize(
    job: &Job,
    media: &Media,
    target: &Target,
    encoder: Encoder,
    count: usize,
    label: &str,
    piece: &Path,
) -> Result<()> {
    let video = media.video.as_ref().unwrap();
    let rate = ratio(&target.fps);
    // Dropping frames before scaling saves work; adding them is cheapest at the end.
    let resample = format!("fps={}:start_time=0", target.fps);
    let picture = picture::fit(video, target.width, target.height, target.fit);
    let chain = if video.fps > rate { format!("{resample},{picture}") } else { format!("{picture},{resample}") };
    let mut list = args!["-y"];
    list.extend(decode_hint(media));
    list.extend(args![
        "-i", media.path.clone(), "-filter_complex",
        format!("[0:V:0]{chain},tpad=stop=-1:stop_mode=clone,format={}[v]", encoder.pixel_format()),
        "-map", "[v]", "-an", "-frames:v", count.to_string()
    ]);
    list.extend(encoder.h264(21, (rate * 2.0).round() as u32));
    list.extend(args![
        "-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", "-color_range", "tv",
        "-muxdelay", "0", "-muxpreload", "0", "-f", "mpegts", piece
    ]);
    ffmpeg::run(job, &list, count as f64 / rate, label)?;
    Ok(())
}

/// 48 kHz stereo PCM with exactly the length of the picture.
fn make_sound(job: &Job, media: &Media, seconds: f64, file: &Path) -> Result<()> {
    let samples = (seconds * 48_000.0).round() as u64;
    let mut list = args!["-y"];
    if media.audio.is_some() {
        list.extend(args![
            "-i", media.path.clone(), "-map", "0:a:0", "-af",
            format!("aresample=48000:async=1:first_pts=0,aformat=channel_layouts=stereo,apad,atrim=end_sample={samples}")
        ]);
    } else {
        list.extend(args!["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo", "-af", format!("atrim=end_sample={samples}")]);
    }
    list.extend(args!["-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2", "-f", "w64", file]);
    ffmpeg::run(job, &list, seconds, "Preparing the sound")?;
    Ok(())
}
