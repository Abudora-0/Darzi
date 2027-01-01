mod common;

use std::path::{Path, PathBuf};

use common::*;
use darzi_lib::job::Job;
use darzi_lib::join::{judge, run, Between, JoinRequest, Target};
use darzi_lib::picture::Fit;
use darzi_lib::probe::{probe, ratio};

fn request(names: &[&str], dir: &Path, fps: &str, fit: Fit) -> JoinRequest {
    JoinRequest {
        paths: names.iter().map(|n| clip(n)).collect::<Vec<PathBuf>>(),
        photo_seconds: 4.0,
        music: None,
        target: Target { width: 1920, height: 1080, fps: fps.into(), fit, between: Between::Cut },
        format: "mp4".into(),
        name: "joined".into(),
        output_dir: Some(dir.into()),
    }
}

/// Every clip flashes and beeps once a second, so each one can be checked at its own place.
fn check(request: &JoinRequest, file: &Path) {
    let fps = ratio(&request.target.fps);
    let (flashes, beeps) = (flashes(file, fps), beeps(file));
    let mut offset = 0.0;
    let mut worst: f64 = 0.0;
    for path in &request.paths {
        let media = probe(&Job::quiet(), path).unwrap();
        let length = (media.duration * fps).round() / fps;
        let inside = |list: &[f64]| -> Vec<f64> {
            list.iter().map(|t| t - offset).filter(|t| (0.5..length - 0.05).contains(t)).collect()
        };
        let (seen, heard) = (inside(&flashes), inside(&beeps));
        let sync = seen.iter().zip(&heard).map(|(f, b)| (f - b).abs()).fold(0.0, f64::max);
        println!("{:<28} at {offset:7.3} s, {} flashes, {} beeps, offset {:.0} ms", media.name, seen.len(), heard.len(), sync * 1000.0);
        assert!(seen.len() >= 2, "{seen:?}");
        if media.audio.is_some() {
            assert_eq!(seen.len(), heard.len());
            assert!(sync < 0.05, "{} drifts: {seen:?} {heard:?}", media.name);
        } else {
            assert!(heard.is_empty());
        }
        worst = worst.max(sync);
        offset += length;
    }
    let made = probe(&Job::quiet(), file).unwrap();
    println!("total {:.3} s, expected {offset:.3} s, worst offset {:.0} ms", made.duration, worst * 1000.0);
    assert!((made.duration - offset).abs() < 0.05);
    let (_, complaints) = ffmpeg(&["-v", "error", "-i", file.to_str().unwrap(), "-f", "null", "-"]);
    assert!(complaints.trim().is_empty(), "{complaints}");
}

#[test]
fn every_kind_of_clip_joins_into_one_file() {
    let dir = out("join-all");
    let request = request(
        &["4k60_hevc.mkv", "1080p30_h264.mp4", "portrait_1080x1920.mp4", "rotated_phone.mp4", "720p60.mkv",
          "old_360p25.avi", "no_audio.mp4", "vfr.mp4", "hdr10.mkv"],
        &dir, "30", Fit::Blur,
    );
    let job = Job::quiet();
    let result = run(&job, &request).unwrap();
    println!("notes {:?}", result.notes);
    check(&request, Path::new(&result.files[0]));
    assert_eq!(names(&dir), ["joined.mp4"]);
}

#[test]
fn matching_clips_are_copied_and_others_normalized() {
    let dir = out("join-mixed");
    let request = request(&["1080p30_h264.mp4", "720p60.mkv", "no_audio.mp4"], &dir, "30", Fit::Bars);
    let verdicts: Vec<_> =
        request.paths.iter().map(|p| judge(&probe(&Job::quiet(), p).unwrap(), &request.target)).collect();
    assert_eq!(verdicts.iter().map(|v| v.copy).collect::<Vec<_>>(), [true, false, true]);
    assert_eq!(verdicts[1].differs, ["size", "rate"]);
    assert_eq!(verdicts[2].handled, ["silence added"]);
    let job = Job::quiet();
    let result = run(&job, &request).unwrap();
    println!("notes {:?}", result.notes);
    assert!(result.notes.is_empty(), "{}", job.log());
    check(&request, Path::new(&result.files[0]));
    // The copied clip must be the untouched source picture.
    let (a, b) = (gray_frames(Path::new(&result.files[0]), 0.0, 60), gray_frames(&request.paths[0], 0.0, 60));
    assert!(a.iter().zip(&b).all(|(a, b)| difference(a, b) < 0.01));
}

#[test]
fn fractional_rates_and_crop_work() {
    let dir = out("join-ntsc");
    let request = request(&["portrait_1080x1920.mp4", "720p60.mkv"], &dir, "30000/1001", Fit::Crop);
    let result = run(&Job::quiet(), &request).unwrap();
    check(&request, Path::new(&result.files[0]));
}
