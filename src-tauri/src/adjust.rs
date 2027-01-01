//! Crops, turns, speeds up, fades and puts words on a video and changes its sound, in one pass.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::convert::{codec_name, sound_codec};
use crate::ffmpeg::{self, Encoder};
use crate::job::{need_space, Failure, Job, Result, Workspace};
use crate::picture;
use crate::probe::{probe, Media, Video};
use crate::words::{self, Title};

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sound {
    #[default]
    Keep,
    /// Brings quiet and loud parts to one comfortable level.
    Even,
    Mute,
}

/// The part of the picture to keep, in shares of its width and height.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Crop {
    /// Even pixels inside a picture of this size: width, height, left and top.
    fn pixels(self, width: u32, height: u32) -> Result<(u32, u32, u32, u32)> {
        let side = |share: f64, whole: u32| ((share.clamp(0.0, 1.0) * f64::from(whole) / 2.0).round() as u32 * 2).min(whole / 2 * 2);
        let (w, h) = (side(self.width, width), side(self.height, height));
        if w < 16 || h < 16 {
            return Err(Failure::new("The crop is too small. Make the frame larger."));
        }
        let at = |share: f64, whole: u32, kept: u32| ((share.clamp(0.0, 1.0) * f64::from(whole)).round() as u32).min(whole - kept);
        Ok((w, h, at(self.x, width, w), at(self.y, height, h)))
    }

    fn is_whole(self) -> bool {
        self.width > 0.999 && self.height > 0.999
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Adjust {
    pub crop: Option<Crop>,
    /// Degrees to the right: 0, 90, 180 or 270.
    pub turn: u32,
    pub speed: f64,
    pub sound: Sound,
    /// Percent, 100 being the loudness of the source.
    pub volume: f64,
    /// Seconds from black and silence at the start, and back to them at the end.
    pub fade_in: f64,
    pub fade_out: f64,
    pub title: Title,
    pub subtitles: Option<PathBuf>,
}

impl Default for Adjust {
    fn default() -> Self {
        Self {
            crop: None,
            turn: 0,
            speed: 1.0,
            sound: Sound::Keep,
            volume: 100.0,
            fade_in: 0.0,
            fade_out: 0.0,
            title: Title::default(),
            subtitles: None,
        }
    }
}

impl Adjust {
    fn check(&self, seconds: f64) -> Result<()> {
        if !(0.5..=4.0).contains(&self.speed) || !matches!(self.turn, 0 | 90 | 180 | 270) {
            return Err(Failure::new("Darzi can turn in quarter steps and play at half to four times the speed."));
        }
        if !(0.0..=400.0).contains(&self.volume) {
            return Err(Failure::new("The volume can be 0 to 400 percent."));
        }
        if self.fade_in < 0.0 || self.fade_out < 0.0 || self.fade_in + self.fade_out > seconds {
            return Err(Failure::new("The fades are longer than the file."));
        }
        Ok(())
    }

    fn fades(&self) -> bool {
        self.fade_in > 0.0 || self.fade_out > 0.0
    }

    fn keeps_picture(&self) -> bool {
        self.turn == 0 && self.speed == 1.0 && !self.fades() && self.crop.is_none_or(Crop::is_whole) && self.title.text.trim().is_empty() && self.subtitles.is_none()
    }

    fn keeps_sound(&self) -> bool {
        self.sound == Sound::Keep && self.speed == 1.0 && self.volume == 100.0 && !self.fades()
    }

    /// The picture steps up to the speed: crop, turn and words. Times are those of the source: `length` is all of it
    /// and `from` the first picture wanted.
    fn picture(&self, video: &Video, length: f64, from: f64, work: &Workspace) -> Result<Vec<String>> {
        let mut steps = picture::clean(video);
        let (mut width, mut height) = (video.width, video.height);
        steps.push(format!("scale={width}:{height},setsar=1"));
        if let Some(crop) = self.crop.filter(|c| !c.is_whole()) {
            let (w, h, x, y) = crop.pixels(width, height)?;
            steps.push(format!("crop={w}:{h}:{x}:{y}"));
            (width, height) = (w, h);
        }
        match self.turn {
            90 => steps.push("transpose=clock".into()),
            180 => steps.push("hflip,vflip".into()),
            270 => steps.push("transpose=cclock".into()),
            _ => {}
        }
        if self.turn % 180 == 90 {
            (width, height) = (height, width);
        }
        (width, height) = ((width / 2 * 2).max(2), (height / 2 * 2).max(2));
        steps.push(format!("scale={width}:{height},setsar=1"));
        if let Some(source) = &self.subtitles {
            let kind = source.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            let kind = words::SUBTITLES.into_iter().find(|s| *s == kind).unwrap_or("srt");
            let file = work.file(&format!("subtitles.{kind}"));
            words::copy_subtitles(source, &file)?;
            if from > 0.0 {
                steps.push(format!("setpts=PTS+{from:.3}/TB"));
            }
            steps.push(words::burn(&file, width, height));
            if from > 0.0 {
                steps.push(format!("setpts=PTS-{from:.3}/TB"));
            }
        }
        if !self.title.text.trim().is_empty() {
            let file = work.file("title.ass");
            std::fs::write(&file, words::title_file(&self.title, width, height, length, self.subtitles.is_some()))?;
            steps.push(words::burn(&file, width, height));
        }
        Ok(steps)
    }

    /// `fade` for the picture or `afade` for the sound.
    fn fade(&self, filter: &str, seconds: f64) -> Vec<String> {
        let mut steps = Vec::new();
        if self.fade_in > 0.0 {
            steps.push(format!("{filter}=t=in:st=0:d={:.3}", self.fade_in));
        }
        if self.fade_out > 0.0 {
            steps.push(format!("{filter}=t=out:st={:.3}:d={:.3}", seconds - self.fade_out, self.fade_out));
        }
        steps
    }
}

/// One picture as it will look, made by the same steps as the export. Fades are left out, or the first picture would be black.
pub fn look(job: &Job, media: &Media, wanted: &Adjust, time: f64, work: &Workspace) -> Result<Vec<u8>> {
    let video = media.video.as_ref().ok_or_else(|| Failure::new("This file has no video."))?;
    let time = time.clamp(0.0, (media.duration - 0.2).max(0.0));
    let mut steps = wanted.picture(video, media.duration, time, work)?;
    steps.push(format!("scale=720:720:force_original_aspect_ratio=decrease:{}", picture::FOR_JPG));
    let list = args![
        "-v", "error", "-nostdin", "-ss", format!("{time:.3}"), "-i", media.path.clone(), "-map", "0:V:0", "-frames:v", "1",
        "-vf", steps.join(","), "-q:v", "4", "-f", "mjpeg", "-"
    ];
    ffmpeg::capture(job, "ffmpeg", &list)
}

#[allow(clippy::too_many_arguments)]
pub fn run(job: &Job, media: &Media, wanted: &Adjust, to: &str, dir: &Path, work: &Workspace, file: &Path, notes: &mut Vec<String>) -> Result<()> {
    let seconds = media.duration / wanted.speed.max(0.1);
    wanted.check(seconds)?;
    let same_picture = media.video.is_none() || wanted.keeps_picture();
    if same_picture && (wanted.keeps_sound() || media.audio.is_none()) {
        return Err(Failure::new("Nothing would change. Pick at least one change first."));
    }
    if media.video.is_none() && wanted.sound == Sound::Mute {
        return Err(Failure::new("A sound file without sound would be empty."));
    }
    need_space(dir, (media.size as f64 / wanted.speed.min(1.0)) as u64)?;
    if !media.subtitles.is_empty() {
        notes.push("The subtitle tracks inside the source were left out.".into());
    }
    let steps = match &media.video {
        Some(video) => wanted.picture(video, media.duration, 0.0, work)?,
        None => Vec::new(),
    };
    let change = Change { wanted, seconds, steps, copy_video: same_picture && fits_mp4(media) };
    let encoder = ffmpeg::best_encoder();
    match change.make(job, media, to, encoder, file) {
        Err(e) if !e.cancelled && media.video.is_some() && (change.copy_video || encoder != Encoder::Cpu) => {
            job.note(&format!("First try failed: {} {}", e.message, e.log));
            Change { copy_video: false, ..change }.make(job, media, to, Encoder::Cpu, file)
        }
        other => other,
    }
}

fn fits_mp4(media: &Media) -> bool {
    media.video.as_ref().is_some_and(|v| matches!(v.codec.as_str(), "h264" | "hevc" | "av1"))
}

struct Change<'a> {
    wanted: &'a Adjust,
    /// Length of the result.
    seconds: f64,
    /// Filters for the picture, without speed and fades.
    steps: Vec<String>,
    copy_video: bool,
}

impl Change<'_> {
    fn make(&self, job: &Job, media: &Media, to: &str, encoder: Encoder, file: &Path) -> Result<()> {
        let (wanted, seconds) = (self.wanted, self.seconds);
        let speed = wanted.speed;
        let mut list = args!["-y", "-i", media.path.clone()];
        let mut message = "Converting the sound".to_string();
        if let Some(video) = &media.video {
            list.extend(args!["-map", "0:V:0"]);
            if self.copy_video {
                message = "Copying the picture".into();
                list.extend(args!["-c:v", "copy"]);
                if video.codec == "hevc" {
                    list.extend(args!["-tag:v", "hvc1"]);
                }
            } else {
                message = format!("Re-encoding {} with {}", codec_name(&video.codec), encoder.label());
                let mut filters = self.steps.clone();
                if speed != 1.0 {
                    filters.push(format!("setpts=PTS/{speed}"));
                    if !video.variable_fps {
                        // Left to the output options, the new rate shifts the picture by two frames.
                        filters.push(format!("fps={}", video.fps_ratio));
                    }
                }
                filters.extend(wanted.fade("fade", seconds));
                list.extend(args!["-vf", filters.join(",")]);
                list.extend(encoder.h264(21, (video.fps * 2.0).max(10.0) as u32));
                if video.variable_fps {
                    // Quick Sync writes broken decode times for B-frames when the rate varies.
                    list.extend(args!["-fps_mode", "vfr", "-bf", "0"]);
                } else {
                    list.extend(args!["-fps_mode", "cfr", "-r", video.fps_ratio.clone()]);
                }
            }
            list.extend(args!["-movflags", "+faststart"]);
        }
        if media.audio.is_some() && wanted.sound != Sound::Mute {
            list.extend(args!["-map", "0:a:0"]);
            let mut filters = vec!["aresample=async=1:first_pts=0".to_string()];
            if speed != 1.0 {
                filters.push(format!("atempo={speed}"));
            }
            if wanted.sound == Sound::Even {
                // loudnorm works at 192 kHz inside and would leave it that way.
                filters.push("loudnorm=I=-16:TP=-1.5:LRA=7,aresample=48000".into());
            }
            if wanted.volume != 100.0 {
                filters.push(format!("volume={:.3}", wanted.volume / 100.0));
            }
            if wanted.volume > 100.0 {
                // Rounds off the peaks instead of cutting them, which would crackle.
                filters.push("alimiter=limit=0.97:level=disabled".into());
            }
            filters.extend(wanted.fade("afade", seconds));
            list.extend(args!["-af", filters.join(",")]);
            list.extend(if media.video.is_some() { args!["-c:a", "aac", "-b:a", "192k"] } else { sound_codec(to) });
        }
        if speed != 1.0 {
            list.extend(args!["-map_chapters", "-1"]);
        }
        list.push(file.into());
        ffmpeg::run(job, &list, seconds, &message)?;
        let found = probe(job, file)?.duration;
        if (found - seconds).abs() > 1.0 + seconds * 0.01 {
            return Err(Failure::with_log("The new file has a wrong length.", format!("expected {seconds:.2} s, result {found:.2} s")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crop_is_even_and_stays_inside() {
        let crop = Crop { x: 0.9, y: 0.0, width: 0.3336, height: 1.0 };
        assert_eq!(crop.pixels(1920, 1080).unwrap(), (640, 1080, 1280, 0));
        assert_eq!(Crop { x: 0.0, y: 0.5, width: 1.0, height: 0.5 }.pixels(641, 361).unwrap(), (640, 180, 0, 181));
        assert!(Crop { x: 0.0, y: 0.0, width: 0.001, height: 1.0 }.pixels(1920, 1080).is_err());
    }
}
