use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cut::{output_dir, Output};
use crate::ffmpeg::{self, Encoder};
use crate::job::{free_name, need_space, publish, size_text, stem, Failure, Job, Result, Workspace};
use crate::probe::{probe, Media};
use crate::{office, pdf, picture, still};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Video,
    Audio,
    Image,
    Word,
    Excel,
    Powerpoint,
    Pdf,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub engine: String,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub path: String,
    pub name: String,
    pub kind: Kind,
    /// Real type from the content, such as "PNG". The extension can lie.
    pub real_type: String,
    pub detail: String,
    pub transparent: bool,
    pub pages: Option<usize>,
    pub choices: Vec<Choice>,
}

fn choice(id: &str, engine: impl Into<String>) -> Choice {
    let label = match id {
        "webm" => "WebM".into(),
        "webp" => "WebP".into(),
        "images" => "Images".into(),
        "split" => "Split".into(),
        other => other.to_uppercase(),
    };
    Choice { id: id.into(), label, engine: engine.into(), warning: None }
}

const IMAGES: [&str; 6] = ["png", "jpg", "webp", "bmp", "tiff", "ico"];
const SOUNDS: [&str; 4] = ["mp3", "wav", "flac", "m4a"];
const VIDEOS: [&str; 5] = ["mp4", "mkv", "mov", "avi", "webm"];

pub fn detect(job: &Job, path: &Path) -> Result<FileInfo> {
    let mut head = vec![0; 4096];
    let mut file = File::open(path).map_err(|_| Failure::new("This file is missing or cannot be read."))?;
    let read = file.read(&mut head)?;
    head.truncate(read);
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let size = size_text(fs::metadata(path)?.len());
    let mut info = FileInfo {
        path: path.to_string_lossy().into_owned(),
        name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        kind: Kind::Unknown,
        real_type: ext.to_uppercase(),
        detail: size.clone(),
        transparent: false,
        pages: None,
        choices: Vec::new(),
    };

    if head.starts_with(b"%PDF") {
        info.kind = Kind::Pdf;
        info.real_type = "PDF".into();
        let pages = pdf::page_count(path)?;
        info.pages = Some(pages);
        info.detail = format!("{pages} {} · {size}", if pages == 1 { "page" } else { "pages" });
        info.choices = vec![choice("images", "Windows PDF engine"), choice("split", "PDF engine")];
        return Ok(info);
    }
    if let Some((kind, app)) = office_kind(&head, path, &ext) {
        info.kind = kind;
        info.detail = format!("{app} file · {size}");
        info.choices = vec![choice("pdf", app)];
        return Ok(info);
    }
    if let Ok(format) = image::guess_format(&head) {
        if let Some(own) = image_id(format) {
            let picture = still::open(path)?;
            info.kind = Kind::Image;
            info.real_type = own.to_uppercase();
            info.transparent = still::has_transparency(&picture);
            info.detail = format!(
                "{}x{} · {}{}",
                picture.width(),
                picture.height(),
                own.to_uppercase(),
                if info.transparent { " with transparency" } else { "" }
            );
            info.choices = IMAGES.iter().filter(|id| **id != own).map(|id| choice(id, "Image engine")).collect();
            info.choices.push(choice("pdf", "PDF engine"));
            return Ok(info);
        }
    }

    let Ok(media) = probe(job, path) else { return Ok(info) };
    if let Some(video) = &media.video {
        info.kind = Kind::Video;
        let own = container_id(&media.container, &ext);
        info.real_type = if own.is_empty() { ext.to_uppercase() } else { own.to_uppercase() };
        info.detail = format!("{}x{} · {} · {size}", video.width, video.height, codec_name(&video.codec));
        for id in VIDEOS.iter().filter(|id| **id != own) {
            let plan = VideoPlan::new(&media, id);
            info.choices.push(Choice { warning: plan.warning(), ..choice(id, plan.engine()) });
        }
        if media.audio.is_some() {
            info.choices.extend(SOUNDS.iter().map(|id| choice(id, "FFmpeg · sound only")));
        }
    } else if let Some(audio) = &media.audio {
        info.kind = Kind::Audio;
        let own = SOUNDS.iter().find(|id| ext == **id).copied().unwrap_or_default();
        info.detail = format!("{} · {} Hz · {size}", codec_name(&audio.codec), audio.sample_rate);
        info.choices = SOUNDS.iter().filter(|id| **id != own).map(|id| choice(id, "FFmpeg")).collect();
    }
    Ok(info)
}

fn image_id(format: image::ImageFormat) -> Option<&'static str> {
    use image::ImageFormat::*;
    Some(match format {
        Png => "png",
        Jpeg => "jpg",
        WebP => "webp",
        Bmp => "bmp",
        Tiff => "tiff",
        Ico => "ico",
        _ => return None,
    })
}

fn office_kind(head: &[u8], path: &Path, ext: &str) -> Option<(Kind, &'static str)> {
    let zip = head.starts_with(b"PK\x03\x04");
    let old = head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]);
    let by_ext = match ext {
        "docx" | "docm" | "doc" | "rtf" => Some((Kind::Word, "Word")),
        "xlsx" | "xlsm" | "xlsb" | "xls" => Some((Kind::Excel, "Excel")),
        "pptx" | "pptm" | "ppt" => Some((Kind::Powerpoint, "PowerPoint")),
        _ => None,
    };
    if zip {
        // The main part name says what the document really is.
        let data = fs::read(path).ok()?;
        let has = |name: &[u8]| data.windows(name.len()).any(|w| w == name);
        if has(b"word/document") {
            return Some((Kind::Word, "Word"));
        }
        if has(b"xl/workbook") {
            return Some((Kind::Excel, "Excel"));
        }
        if has(b"ppt/presentation") {
            return Some((Kind::Powerpoint, "PowerPoint"));
        }
        return None;
    }
    by_ext.filter(|_| old || head.starts_with(b"{\\rtf"))
}

fn container_id(names: &str, ext: &str) -> &'static str {
    let has = |name: &str| names.split(',').any(|n| n == name);
    if has("matroska") {
        if ext == "webm" { "webm" } else { "mkv" }
    } else if has("mp4") {
        if ext == "mov" { "mov" } else { "mp4" }
    } else if has("avi") {
        "avi"
    } else {
        ""
    }
}

/// How one video goes into one container.
struct VideoPlan {
    copy_video: bool,
    copy_audio: bool,
    /// Codec to write subtitles in, or None when they have to go.
    subtitles: Option<&'static str>,
    lost_subtitles: usize,
}

impl VideoPlan {
    fn new(media: &Media, target: &str) -> Self {
        let video = media.video.as_ref().map(|v| v.codec.as_str()).unwrap_or_default();
        let audio = media.audio.as_ref().map(|a| a.codec.as_str()).unwrap_or_default();
        let (videos, sounds): (&[&str], &[&str]) = match target {
            "mkv" => (&[], &[]),
            "webm" => (&["vp8", "vp9", "av1"], &["opus", "vorbis"]),
            "avi" => (&["mpeg4", "mjpeg"], &["mp3", "ac3", "pcm_s16le"]),
            _ => (&["h264", "hevc", "av1", "mpeg4", "vp9"], &["aac", "mp3", "ac3", "eac3", "alac"]),
        };
        let mkv = target == "mkv";
        let is_text = |c: &String| matches!(c.as_str(), "subrip" | "ass" | "ssa" | "webvtt" | "mov_text" | "text");
        let texts = media.subtitles.iter().filter(|c| is_text(c)).count();
        let bitmaps = media.subtitles.len() - texts;
        let (subtitles, lost) = match target {
            "mkv" if media.subtitles.iter().any(|c| c == "mov_text") => (Some("srt"), bitmaps),
            "mkv" => (Some("copy"), 0),
            "mp4" | "mov" => (Some("mov_text"), bitmaps),
            "webm" => (Some("webvtt"), bitmaps),
            _ => (None, media.subtitles.len()),
        };
        Self {
            copy_video: mkv || videos.contains(&video),
            copy_audio: media.audio.is_none() || mkv || sounds.contains(&audio),
            subtitles: subtitles.filter(|_| media.subtitles.len() > lost),
            lost_subtitles: lost,
        }
    }

    fn engine(&self) -> &'static str {
        match (self.copy_video, self.copy_audio) {
            (true, true) => "FFmpeg · remux, no re-encode",
            (true, false) => "FFmpeg · picture copied, sound converted",
            _ => "FFmpeg · re-encode",
        }
    }

    fn warning(&self) -> Option<String> {
        (self.lost_subtitles > 0).then(|| {
            let tracks = if self.lost_subtitles == 1 { "track" } else { "tracks" };
            format!("{} subtitle {tracks} cannot go into this format and will be left out.", self.lost_subtitles)
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    pub background: String,
    pub icon_sizes: Vec<u32>,
    pub pages: String,
    pub dpi: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self { background: "#FFFFFF".into(), icon_sizes: vec![16, 24, 32, 48, 64, 128, 256], pages: String::new(), dpi: 150.0 }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertRequest {
    pub path: PathBuf,
    pub to: String,
    #[serde(default)]
    pub options: Options,
    pub output_dir: Option<PathBuf>,
}

pub fn run(job: &Job, request: &ConvertRequest) -> Result<Output> {
    let info = detect(job, &request.path)?;
    let to = request.to.as_str();
    let picked = info
        .choices
        .iter()
        .find(|c| c.id == to)
        .ok_or_else(|| Failure::new(format!("{} cannot become {}.", info.name, to.to_uppercase())))?;
    let dir = output_dir(&request.path, request.output_dir.as_deref());
    let name = stem(&request.path);
    let work = Workspace::beside(&dir)?;
    let mut notes: Vec<String> = picked.warning.iter().cloned().collect();
    let file = work.file(&format!("result.{to}"));

    match info.kind {
        Kind::Pdf => {
            let folder = work.file("pages");
            if to == "split" {
                pdf::split(job, &request.path, &request.options.pages, &folder)?;
            } else {
                pdf::to_images(job, &request.path, request.options.dpi.clamp(36.0, 600.0), &folder)?;
            }
            job.check()?;
            let target = free_name(&dir, &format!("{name} pages"), "");
            fs::rename(&folder, &target)?;
            return Ok(Output { files: vec![target.to_string_lossy().into_owned()], notes });
        }
        Kind::Word => fs::rename(office::to_pdf(job, "word", &request.path, &work)?, &file)?,
        Kind::Excel => fs::rename(office::to_pdf(job, "excel", &request.path, &work)?, &file)?,
        Kind::Powerpoint => fs::rename(office::to_pdf(job, "powerpoint", &request.path, &work)?, &file)?,
        Kind::Image if to == "pdf" => {
            pdf::from_images(job, std::slice::from_ref(&request.path), &request.options.background, &file)?;
        }
        Kind::Image => {
            still::convert(job, &request.path, to, &request.options.background, &request.options.icon_sizes, &file)?;
        }
        Kind::Video | Kind::Audio => media(job, request, &dir, &file, &mut notes)?,
        Kind::Unknown => return Err(Failure::new("Darzi does not know this kind of file.")),
    }
    job.check()?;
    let path = publish(&file, &dir, &name, to)?;
    Ok(Output { files: vec![path.to_string_lossy().into_owned()], notes })
}

fn media(job: &Job, request: &ConvertRequest, dir: &Path, file: &Path, notes: &mut Vec<String>) -> Result<()> {
    let media = probe(job, &request.path)?;
    let to = request.to.as_str();
    need_space(dir, if to == "wav" { (media.duration * 192_000.0) as u64 } else { media.size })?;
    if SOUNDS.contains(&to) {
        sound(job, &media, to, file)?;
        return check_length(job, &media, file, media.audio.as_ref().map_or(0.0, |a| a.start));
    }
    let mut plan = VideoPlan::new(&media, to);
    let first = video(job, &media, to, &plan, ffmpeg::best_encoder(), file).and_then(|()| check_length(job, &media, file, 0.0));
    let Err(failure) = first else { return Ok(()) };
    if failure.cancelled {
        return Err(failure);
    }
    // A remux can fail on odd streams, and a hardware encoder on odd sizes. Both have a slower way.
    job.note(&format!("First try failed: {} {}", failure.message, failure.log));
    if plan.copy_video {
        plan.copy_video = false;
        plan.copy_audio = false;
        notes.push("The streams could not be copied as they are, so the video was re-encoded.".into());
    }
    video(job, &media, to, &plan, Encoder::Cpu, file)?;
    check_length(job, &media, file, 0.0)
}

fn check_length(job: &Job, source: &Media, file: &Path, skipped: f64) -> Result<()> {
    let made = probe(job, file)?;
    if (made.duration - (source.duration - skipped)).abs() > 1.0 + source.duration * 0.01 {
        return Err(Failure::with_log(
            "The new file has a wrong length.",
            format!("source {:.2} s, result {:.2} s", source.duration, made.duration),
        ));
    }
    Ok(())
}

fn sound(job: &Job, media: &Media, to: &str, file: &Path) -> Result<()> {
    let codec: Vec<OsString> = match to {
        "mp3" => args!["-c:a", "libmp3lame", "-q:a", "2", "-id3v2_version", "3"],
        "wav" => args!["-c:a", "pcm_s16le", "-rf64", "auto"],
        "flac" => args!["-c:a", "flac"],
        _ if media.audio.as_ref().is_some_and(|a| a.codec == "aac") => args!["-c:a", "copy"],
        _ => args!["-c:a", "aac", "-b:a", "192k"],
    };
    let mut list = args!["-y", "-i", media.path.clone(), "-map", "0:a:0", "-vn"];
    list.extend(codec);
    if to == "m4a" {
        list.extend(args!["-f", "ipod", "-movflags", "+faststart"]);
    }
    list.push(file.into());
    ffmpeg::run(job, &list, media.duration, "Converting the sound")?;
    Ok(())
}

fn video(job: &Job, media: &Media, to: &str, plan: &VideoPlan, encoder: Encoder, file: &Path) -> Result<()> {
    let source = media.video.as_ref().unwrap();
    let mut list = args!["-y", "-i", media.path.clone(), "-map", "0:V:0", "-map", "0:a?"];
    if plan.subtitles.is_some() {
        // Bitmap subtitles are skipped one by one, text ones stay.
        for (i, codec) in media.subtitles.iter().enumerate() {
            let bitmap = matches!(codec.as_str(), "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub");
            if !bitmap || plan.subtitles == Some("copy") {
                list.extend(args!["-map", format!("0:s:{i}")]);
            }
        }
        list.extend(args!["-c:s", plan.subtitles.unwrap()]);
    }
    if plan.copy_video {
        list.extend(args!["-c:v", "copy"]);
        if source.codec == "hevc" && matches!(to, "mp4" | "mov") {
            list.extend(args!["-tag:v", "hvc1"]);
        }
    } else {
        let mut filters = picture::clean(source);
        filters.push("scale=trunc(iw*sar/2)*2:trunc(ih/2)*2,setsar=1".into());
        list.extend(args!["-vf", filters.join(",")]);
        let gop = (source.fps * 2.0).max(10.0) as u32;
        match to {
            "webm" => list.extend(args![
                "-c:v", "libvpx-vp9", "-crf", "32", "-b:v", "0", "-deadline", "realtime", "-cpu-used", "6",
                "-row-mt", "1", "-pix_fmt", "yuv420p", "-g", gop.to_string()
            ]),
            // AVI has no timestamps, so B-frames and variable rates are out.
            "avi" => {
                list.extend(Encoder::Cpu.h264(21, gop));
                list.extend(args!["-bf", "0", "-fps_mode", "cfr", "-r", source.fps_ratio.clone()]);
            }
            _ => {
                list.extend(encoder.h264(21, gop));
                if source.variable_fps {
                    // Quick Sync writes broken decode times for B-frames when the rate varies.
                    list.extend(args!["-fps_mode", "vfr", "-bf", "0"]);
                }
            }
        }
    }
    if plan.copy_audio {
        list.extend(args!["-c:a", "copy"]);
    } else {
        list.extend(match to {
            "webm" => args!["-c:a", "libopus", "-b:a", "128k", "-ac", "2"],
            "avi" => args!["-c:a", "libmp3lame", "-b:a", "192k", "-ac", "2"],
            _ => args!["-c:a", "aac", "-b:a", "192k"],
        });
    }
    if matches!(to, "mp4" | "mov") {
        list.extend(args!["-movflags", "+faststart"]);
    }
    list.push(file.into());
    ffmpeg::run(job, &list, media.duration, if plan.copy_video { "Copying the streams" } else { "Converting the video" })?;
    Ok(())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CombineRequest {
    pub paths: Vec<PathBuf>,
    pub background: String,
    pub output_dir: Option<PathBuf>,
}

/// Many PDFs, or many images, into one PDF.
pub fn combine(job: &Job, request: &CombineRequest) -> Result<Output> {
    let first = request.paths.first().ok_or_else(|| Failure::new("Add some files first."))?;
    let kinds = request.paths.iter().map(|p| detect(job, p).map(|i| i.kind)).collect::<Result<Vec<_>>>()?;
    let dir = output_dir(first, request.output_dir.as_deref());
    let work = Workspace::beside(&dir)?;
    let file = work.file("result.pdf");
    let name = if kinds.iter().all(|k| *k == Kind::Pdf) {
        pdf::merge(job, &request.paths, &file)?;
        "merged"
    } else if kinds.iter().all(|k| *k == Kind::Image) {
        pdf::from_images(job, &request.paths, &request.background, &file)?;
        "images"
    } else {
        return Err(Failure::new("Choose only PDF files or only images."));
    };
    job.check()?;
    let path = publish(&file, &dir, &format!("{} {name}", stem(first)), "pdf")?;
    Ok(Output { files: vec![path.to_string_lossy().into_owned()], notes: Vec::new() })
}

fn codec_name(codec: &str) -> String {
    match codec {
        "h264" => "H.264".into(),
        "mpeg4" => "MPEG-4".into(),
        "opus" => "Opus".into(),
        other => other.to_uppercase(),
    }
}
