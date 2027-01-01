use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::adjust::{self, Adjust};
use crate::cut::{output_dir, Output, Segment};
use crate::extract::{self, Gif, GIF_LIMIT};
use crate::ffmpeg::{self, Encoder};
use crate::job::{free_name, need_space, publish, size_text, stem, Failure, Job, Result, Workspace};
use crate::probe::{probe, Media};
use crate::{fit, office, pdf, picture, still};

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
        "small" => "Small MP4".into(),
        "fit" => "Fit size".into(),
        "adjust" => "Adjust".into(),
        other => other.to_uppercase(),
    };
    Choice { id: id.into(), label, engine: engine.into(), warning: None }
}

const IMAGES: [&str; 6] = ["png", "jpg", "webp", "bmp", "tiff", "ico"];
pub const SOUNDS: [&str; 4] = ["mp3", "wav", "flac", "m4a"];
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
    if media.still {
        return Ok(info);
    }
    if let Some(video) = &media.video {
        info.kind = Kind::Video;
        let own = container_id(&media.container, &ext);
        info.real_type = if own.is_empty() { ext.to_uppercase() } else { own.to_uppercase() };
        info.detail = format!("{}x{} · {} · {size}", video.width, video.height, codec_name(&video.codec));
        for id in VIDEOS.iter().filter(|id| **id != own) {
            let plan = VideoPlan::new(&media, id);
            info.choices.push(Choice { warning: plan.warning(), ..choice(id, plan.engine()) });
        }
        info.choices.push(Choice { warning: VideoPlan::new(&media, "small").warning(), ..choice("small", "FFmpeg · H.264, up to 1080p") });
        info.choices.push(choice("fit", "FFmpeg · two passes"));
        info.choices.push(choice("adjust", "FFmpeg · crop, text, speed, sound"));
        if own != "gif" && media.duration <= GIF_LIMIT {
            info.choices.push(choice("gif", "FFmpeg · no sound"));
        }
        if media.audio.is_some() {
            info.choices.extend(SOUNDS.iter().map(|id| choice(id, "FFmpeg · sound only")));
        }
    } else if let Some(audio) = &media.audio {
        info.kind = Kind::Audio;
        let own = SOUNDS.iter().find(|id| ext == **id).copied().unwrap_or_default();
        info.detail = format!("{} · {} Hz · {size}", codec_name(&audio.codec), audio.sample_rate);
        info.choices = SOUNDS.iter().filter(|id| **id != own).map(|id| choice(id, "FFmpeg")).collect();
        info.choices.push(choice("adjust", "FFmpeg · speed, sound"));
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
        let names = zip_names(path)?;
        let has = |start: &str| names.iter().any(|name| name.starts_with(start));
        return if has("word/document") {
            Some((Kind::Word, "Word"))
        } else if has("xl/workbook") {
            Some((Kind::Excel, "Excel"))
        } else if has("ppt/presentation") {
            Some((Kind::Powerpoint, "PowerPoint"))
        } else {
            None
        };
    }
    by_ext.filter(|_| old || head.starts_with(b"{\\rtf"))
}

/// File names inside a ZIP, from the directory at its end. The contents are never read, so size does not matter.
fn zip_names(path: &Path) -> Option<Vec<String>> {
    const END: usize = 22;
    const ENTRY: usize = 46;
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut read = |from: u64, length: u64| -> Option<Vec<u8>> {
        let mut data = vec![0; length as usize];
        file.seek(SeekFrom::Start(from)).ok()?;
        file.read_exact(&mut data).ok()?;
        Some(data)
    };
    // A comment of up to 64 KB can follow the end record.
    let tail_size = size.min(65_536 + END as u64);
    let tail = read(size - tail_size, tail_size)?;
    let end = tail.windows(END).rposition(|w| w.starts_with(b"PK\x05\x06"))?;
    let long = |data: &[u8], at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let short = |data: &[u8], at: usize| usize::from(u16::from_le_bytes([data[at], data[at + 1]]));
    let (length, start) = (u64::from(long(&tail, end + 12)), u64::from(long(&tail, end + 16)));
    if start + length > size || length > 16 << 20 {
        return None;
    }
    let list = read(start, length)?;
    let mut rest = list.as_slice();
    let mut names = Vec::new();
    while rest.len() >= ENTRY && rest.starts_with(b"PK\x01\x02") {
        let name = short(rest, 28);
        names.push(String::from_utf8_lossy(rest.get(ENTRY..ENTRY + name)?).into_owned());
        rest = rest.get(ENTRY + name + short(rest, 30) + short(rest, 32)..)?;
    }
    Some(names)
}

fn container_id(names: &str, ext: &str) -> &'static str {
    let has = |name: &str| names.split(',').any(|n| n == name);
    if has("matroska") {
        if ext == "webm" { "webm" } else { "mkv" }
    } else if has("mp4") {
        if ext == "mov" { "mov" } else { "mp4" }
    } else if has("avi") {
        "avi"
    } else if has("gif") {
        "gif"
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
        let (videos, sounds): (&[&str], &[&str]) = match target {
            "mkv" => (&[], &[]),
            "webm" => (&["vp8", "vp9", "av1"], &["opus", "vorbis"]),
            "avi" => (&["mpeg4", "mjpeg"], &["mp3", "ac3", "pcm_s16le"]),
            "small" => (&[], &[]),
            _ => (&["h264", "hevc", "av1", "mpeg4", "vp9"], &["aac", "mp3", "ac3", "eac3", "alac"]),
        };
        let mkv = target == "mkv";
        let is_text = |c: &String| matches!(c.as_str(), "subrip" | "ass" | "ssa" | "webvtt" | "mov_text" | "text");
        let texts = media.subtitles.iter().filter(|c| is_text(c)).count();
        let bitmaps = media.subtitles.len() - texts;
        let (subtitles, lost) = match target {
            "mkv" if media.subtitles.iter().any(|c| c == "mov_text") => (Some("srt"), bitmaps),
            "mkv" => (Some("copy"), 0),
            "mp4" | "mov" | "small" => (Some("mov_text"), bitmaps),
            "webm" => (Some("webvtt"), bitmaps),
            _ => (None, media.subtitles.len()),
        };
        Self {
            copy_video: mkv || videos.contains(&video),
            copy_audio: mkv || media.sounds.iter().all(|codec| sounds.contains(&codec.as_str())),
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
    pub gif: Gif,
    /// Size limit for the "fit" choice.
    pub megabytes: f64,
    pub adjust: Adjust,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            background: "#FFFFFF".into(),
            icon_sizes: vec![16, 24, 32, 48, 64, 128, 256],
            pages: String::new(),
            dpi: 150.0,
            gif: Gif::default(),
            megabytes: 10.0,
            adjust: Adjust::default(),
        }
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
    let mut name = stem(&request.path);
    let mut ext = to;
    match to {
        "small" => {
            name.push_str(" small");
            ext = "mp4";
        }
        "fit" => {
            name.push_str(&format!(" {} MB", request.options.megabytes));
            ext = "mp4";
        }
        "adjust" => {
            name.push_str(" adjusted");
            let own = request.path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            ext = if info.kind == Kind::Video { "mp4" } else { SOUNDS.into_iter().find(|s| *s == own).unwrap_or("m4a") };
        }
        _ => {}
    }
    let work = Workspace::beside(&dir)?;
    let mut notes: Vec<String> = picked.warning.iter().cloned().collect();
    let file = work.file(&format!("result.{ext}"));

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
        Kind::Video | Kind::Audio => media(job, request, &dir, &work, &file, &mut notes)?,
        Kind::Unknown => return Err(Failure::new("Darzi does not know this kind of file.")),
    }
    job.check()?;
    let path = publish(&file, &dir, &name, ext)?;
    Ok(Output { files: vec![path.to_string_lossy().into_owned()], notes })
}

fn media(job: &Job, request: &ConvertRequest, dir: &Path, work: &Workspace, file: &Path, notes: &mut Vec<String>) -> Result<()> {
    let media = probe(job, &request.path)?;
    let to = request.to.as_str();
    match to {
        "fit" => return fit::run(job, &media, request.options.megabytes, dir, work, file, notes),
        "adjust" => {
            let ext = file.extension().unwrap_or_default().to_string_lossy();
            return adjust::run(job, &media, &request.options.adjust, &ext, dir, work, file, notes);
        }
        "gif" => return extract::gif(job, work, &media, &[Segment { start: 0.0, end: media.duration }], &request.options.gif, file),
        _ => {}
    }
    need_space(dir, if to == "wav" { (media.duration * 192_000.0) as u64 } else { media.size })?;
    if SOUNDS.contains(&to) {
        sound(job, &media, to, file)?;
        return check_sound(job, &media, file);
    }
    let mut plan = VideoPlan::new(&media, to);
    let first = video(job, &media, to, &plan, ffmpeg::best_encoder(), file).and_then(|()| check_length(job, &media, file));
    let Err(failure) = first else {
        let made = fs::metadata(file)?.len();
        if to == "small" && made >= media.size {
            notes.push(format!("This video was already well packed. The new file is {}, the source is {}.", size_text(made), size_text(media.size)));
        }
        return Ok(());
    };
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
    check_length(job, &media, file)
}

fn wrong_length(expected: f64, found: f64) -> Failure {
    Failure::with_log("The new file has a wrong length.", format!("expected {expected:.2} s, result {found:.2} s"))
}

fn check_length(job: &Job, source: &Media, file: &Path) -> Result<()> {
    let found = probe(job, file)?.duration;
    let allowed = 1.0 + source.duration * 0.01;
    if (found - source.duration).abs() > allowed { Err(wrong_length(source.duration, found)) } else { Ok(()) }
}

/// The sound of a video can start late or end early, so the length of the file says little.
fn check_sound(job: &Job, source: &Media, file: &Path) -> Result<()> {
    let found = probe(job, file)?.duration;
    let allowed = 1.0 + source.duration * 0.01;
    let right = match source.audio.as_ref().and_then(|a| a.length) {
        Some(length) => (found - length).abs() <= allowed,
        None => found > 0.0 && found <= source.duration + allowed,
    };
    if right { Ok(()) } else { Err(wrong_length(source.audio.as_ref().and_then(|a| a.length).unwrap_or(source.duration), found)) }
}

/// Even size with the short side at 1080 or less.
fn small_size(width: u32, height: u32) -> (u32, u32) {
    let scale = (1080.0 / f64::from(width.min(height).max(1))).min(1.0);
    let even = |side: u32| ((f64::from(side) * scale / 2.0).round() as u32 * 2).max(2);
    (even(width), even(height))
}

pub fn sound_codec(to: &str) -> Vec<OsString> {
    match to {
        "mp3" => args!["-c:a", "libmp3lame", "-q:a", "2", "-id3v2_version", "3"],
        "wav" => args!["-c:a", "pcm_s16le", "-rf64", "auto"],
        "flac" => args!["-c:a", "flac"],
        _ => args!["-c:a", "aac", "-b:a", "192k", "-f", "ipod", "-movflags", "+faststart"],
    }
}

fn sound(job: &Job, media: &Media, to: &str, file: &Path) -> Result<()> {
    let mut list = args!["-y", "-i", media.path.clone(), "-map", "0:a:0", "-vn"];
    list.extend(sound_codec(to));
    if to == "m4a" && media.audio.as_ref().is_some_and(|a| a.codec == "aac") {
        list.extend(args!["-c:a", "copy"]);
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
        if to == "small" {
            let (width, height) = small_size(source.width, source.height);
            filters.push(format!("scale={width}:{height},setsar=1"));
        } else {
            filters.push("scale=trunc(iw*sar/2)*2:trunc(ih/2)*2,setsar=1".into());
        }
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
                list.extend(encoder.h264(if to == "small" { 28 } else { 21 }, gop));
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
            "small" => args!["-c:a", "aac", "-b:a", "128k", "-ac", "2"],
            _ => args!["-c:a", "aac", "-b:a", "192k"],
        });
    }
    if matches!(to, "mp4" | "mov" | "small") {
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

pub fn codec_name(codec: &str) -> String {
    match codec {
        "h264" => "H.264".into(),
        "mpeg4" => "MPEG-4".into(),
        "opus" => "Opus".into(),
        other => other.to_uppercase(),
    }
}
