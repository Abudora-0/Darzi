//! Finds the places where one shot ends and the next begins.

use std::fs;

use crate::cut::Segment;
use crate::ffmpeg;
use crate::job::{Failure, Job, Result, Workspace};
use crate::picture;
use crate::probe::Media;
use crate::words::filter_path;

/// A shot shorter than this is a flash or a wipe, not a shot.
const SHORTEST: f64 = 0.5;

/// The whole video as one segment per shot. `change` says how different two pictures must be, 0 to 100.
pub fn find(job: &Job, media: &Media, change: f64, work: &Workspace) -> Result<Vec<Segment>> {
    let video = media.video.as_ref().ok_or_else(|| Failure::new("This file has no video."))?;
    let found = work.file("scenes.txt");
    let mut steps = picture::clean(video);
    // Small pictures are enough to see a cut and far quicker to compare.
    steps.insert(0, "scale=-2:180:flags=fast_bilinear".into());
    if video.hdr {
        steps.truncate(1);
    }
    steps.push(format!("scdet=threshold={:.1}", change.clamp(1.0, 100.0)));
    steps.push(format!("metadata=mode=print:key=lavfi.scd.time:file={}", filter_path(&found)));
    let mut list = args!["-y"];
    if video.coded_height > 1200 {
        list.extend(args!["-hwaccel", "d3d11va"]);
    }
    list.extend(args!["-i", media.path.clone(), "-map", "0:V:0", "-an", "-sn", "-vf", steps.join(","), "-f", "null", "-"]);
    ffmpeg::run(job, &list, media.duration, "Looking for scene changes")?;
    let text = fs::read_to_string(&found).unwrap_or_default();
    Ok(shots(text.lines().filter_map(|l| l.strip_prefix("lavfi.scd.time=")?.trim().parse().ok()), media.duration))
}

fn shots(changes: impl Iterator<Item = f64>, duration: f64) -> Vec<Segment> {
    let mut parts = vec![Segment { start: 0.0, end: duration }];
    for at in changes {
        let last = parts.last_mut().unwrap();
        if at - last.start >= SHORTEST && duration - at >= SHORTEST {
            last.end = at;
            parts.push(Segment { start: at, end: duration });
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flashes_do_not_become_shots() {
        let parts = shots([0.1, 2.0, 2.1, 5.0, 9.8].into_iter(), 10.0);
        let times: Vec<_> = parts.iter().map(|p| (p.start, p.end)).collect();
        assert_eq!(times, [(0.0, 2.0), (2.0, 5.0), (5.0, 10.0)]);
    }
}
