//! Finds the parts of a video where something can be heard, so the silence between them can go.

use std::fs;

use crate::cut::Segment;
use crate::ffmpeg;
use crate::job::{need_space, Failure, Job, Result, Workspace};
use crate::probe::Media;

const RATE: usize = 8000;
/// Loudness is measured in slices of 20 ms.
const SLICE: usize = RATE / 50;
/// Room left around every sound, so words are not clipped.
const ROOM: f64 = 0.12;
/// Below this there is nothing but noise.
const NOTHING: f64 = -65.0;

/// The parts worth keeping. `below` says how many dB under the loud parts counts as silence,
/// and only a silence longer than `gap` seconds is dropped.
pub fn find(job: &Job, media: &Media, below: f64, gap: f64, work: &Workspace) -> Result<Vec<Segment>> {
    if media.audio.is_none() {
        return Err(Failure::new("This video has no sound, so there is no silence to find."));
    }
    need_space(&work.file(""), (media.duration * RATE as f64 * 2.0) as u64)?;
    let file = work.file("sound.raw");
    let list = args![
        "-y", "-vn", "-i", media.path.clone(), "-map", "0:a:0", "-af", format!("aresample={RATE}:async=1:first_pts=0"),
        "-ac", "1", "-c:a", "pcm_s16le", "-f", "s16le", file.clone()
    ];
    ffmpeg::run(job, &list, media.duration, "Listening for silence")?;
    let levels: Vec<_> = fs::read(&file)?.chunks(SLICE * 2).map(level).collect();
    let parts = sounding(&levels, below, gap, media.duration)
        .ok_or_else(|| Failure::new("This video is silent from start to end."))?;
    Ok(parts)
}

/// Loudness of 16-bit samples in dB, 0 being the loudest possible.
fn level(samples: &[u8]) -> f64 {
    let sum: f64 = samples.chunks_exact(2).map(|s| f64::from(i16::from_le_bytes([s[0], s[1]])).powi(2)).sum();
    let average = (sum / (samples.len() / 2).max(1) as f64).sqrt() / 32768.0;
    20.0 * average.max(1e-6).log10()
}

fn sounding(levels: &[f64], below: f64, gap: f64, duration: f64) -> Option<Vec<Segment>> {
    // Measured against the loud parts of this very video, because recordings differ a lot in volume.
    let mut sorted = levels.to_vec();
    sorted.sort_by(f64::total_cmp);
    let loud = *sorted.get(sorted.len() * 98 / 100)?;
    if loud < NOTHING {
        return None;
    }
    let limit = (loud - below).max(NOTHING);
    let seconds = |slices: usize| (slices * SLICE) as f64 / RATE as f64;

    let mut parts: Vec<Segment> = Vec::new();
    for (i, _) in levels.iter().enumerate().filter(|(_, level)| **level >= limit) {
        let (start, end) = (seconds(i), seconds(i + 1));
        match parts.last_mut() {
            Some(last) if start - last.end < gap => last.end = end,
            _ => parts.push(Segment { start, end }),
        }
    }
    for part in &mut parts {
        part.start = (part.start - ROOM).max(0.0);
        part.end = (part.end + ROOM).min(duration);
    }
    parts.retain(|p| p.end - p.start > 0.05);
    // A short quiet moment at either end is not worth a cut.
    if let Some(first) = parts.first_mut().filter(|p| p.start < gap) {
        first.start = 0.0;
    }
    if let Some(last) = parts.last_mut().filter(|p| duration - p.end < gap) {
        last.end = duration;
    }
    Some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levels(parts: &[(f64, usize)]) -> Vec<f64> {
        parts.iter().flat_map(|&(level, slices)| vec![level; slices]).collect()
    }

    fn times(parts: Vec<Segment>) -> Vec<(f64, f64)> {
        parts.iter().map(|p| ((p.start * 100.0).round() / 100.0, (p.end * 100.0).round() / 100.0)).collect()
    }

    #[test]
    fn long_silence_goes_and_short_pauses_stay() {
        // 2 s of talk, 0.4 s pause, 2 s of talk, 3 s of silence, 1 s of talk
        let heard = levels(&[(-20.0, 100), (-60.0, 20), (-24.0, 100), (-58.0, 150), (-20.0, 50)]);
        assert_eq!(times(sounding(&heard, 28.0, 1.0, 8.4).unwrap()), [(0.0, 4.52), (7.28, 8.4)]);
    }

    #[test]
    fn a_quiet_recording_is_measured_against_itself() {
        let heard = levels(&[(-62.0, 100), (-45.0, 100), (-64.0, 200), (-45.0, 50)]);
        assert_eq!(times(sounding(&heard, 15.0, 1.0, 9.0).unwrap()), [(1.88, 4.12), (7.88, 9.0)]);
    }

    #[test]
    fn pure_silence_is_not_a_result() {
        assert!(sounding(&levels(&[(-90.0, 500)]), 28.0, 1.0, 10.0).is_none());
    }
}
