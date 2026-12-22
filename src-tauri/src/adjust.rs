//! Turns, speeds up or slows down a file and changes its sound, in one pass.

use std::path::Path;

use serde::Deserialize;

use crate::convert::{codec_name, sound_codec};
use crate::ffmpeg::{self, Encoder};
use crate::job::{need_space, Failure, Job, Result};
use crate::picture;
use crate::probe::{probe, Media};

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sound {
    #[default]
    Keep,
    /// Brings quiet and loud parts to one comfortable level.
    Even,
    Mute,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Adjust {
    /// Degrees to the right: 0, 90, 180 or 270.
    pub turn: u32,
    pub speed: f64,
    pub sound: Sound,
}

impl Default for Adjust {
    fn default() -> Self {
        Self { turn: 0, speed: 1.0, sound: Sound::Keep }
    }
}

pub fn run(job: &Job, media: &Media, wanted: &Adjust, to: &str, dir: &Path, file: &Path, notes: &mut Vec<String>) -> Result<()> {
    if !(0.5..=4.0).contains(&wanted.speed) || !matches!(wanted.turn, 0 | 90 | 180 | 270) {
        return Err(Failure::new("Darzi can turn in quarter steps and play at half to four times the speed."));
    }
    let same_speed = wanted.speed == 1.0;
    let change = Change { wanted, same_speed, copy_video: wanted.turn == 0 && same_speed && fits_mp4(media) };
    let has_sound = media.audio.is_some();
    if wanted.turn == 0 && same_speed && (wanted.sound == Sound::Keep || !has_sound) {
        return Err(Failure::new("Nothing would change. Pick a turn, a speed or a sound option first."));
    }
    if media.video.is_none() && wanted.sound == Sound::Mute {
        return Err(Failure::new("A sound file without sound would be empty."));
    }
    need_space(dir, (media.size as f64 / wanted.speed.min(1.0)) as u64)?;
    if !media.subtitles.is_empty() {
        notes.push("Subtitles were left out.".into());
    }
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
    same_speed: bool,
    copy_video: bool,
}

impl Change<'_> {
    fn make(&self, job: &Job, media: &Media, to: &str, encoder: Encoder, file: &Path) -> Result<()> {
        let speed = self.wanted.speed;
        let seconds = media.duration / speed;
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
                let mut filters = picture::clean(video);
                filters.extend(match self.wanted.turn {
                    90 => Some("transpose=clock".into()),
                    180 => Some("hflip,vflip".into()),
                    270 => Some("transpose=cclock".into()),
                    _ => None,
                });
                // The shape is known only after the turn, so the scale works it out from the pixels it gets.
                filters.push("scale=trunc(iw*sar/2)*2:trunc(ih/2)*2,setsar=1".into());
                if !self.same_speed {
                    filters.push(format!("setpts=PTS/{speed}"));
                    if !video.variable_fps {
                        // Left to the output options, the new rate shifts the picture by two frames.
                        filters.push(format!("fps={}", video.fps_ratio));
                    }
                }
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
        if media.audio.is_some() && self.wanted.sound != Sound::Mute {
            list.extend(args!["-map", "0:a:0"]);
            let mut filters = vec!["aresample=async=1:first_pts=0".to_string()];
            if !self.same_speed {
                filters.push(format!("atempo={speed}"));
            }
            if self.wanted.sound == Sound::Even {
                // loudnorm works at 192 kHz inside and would leave it that way.
                filters.push("loudnorm=I=-16:TP=-1.5:LRA=7,aresample=48000".into());
            }
            list.extend(args!["-af", filters.join(",")]);
            list.extend(if media.video.is_some() { args!["-c:a", "aac", "-b:a", "192k"] } else { sound_codec(to) });
        }
        if !self.same_speed {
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
