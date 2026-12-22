mod common;

use std::time::{Duration, Instant};

use common::*;
use darzi_lib::cut::{plan, run, CutRequest, Mode, Segment};
use darzi_lib::job::Job;
use darzi_lib::probe::{probe, Frames};

fn request(name: &str, dir: &std::path::Path, mode: Mode, segments: &[(f64, f64)]) -> CutRequest {
    CutRequest {
        path: clip(name),
        segments: segments.iter().map(|&(start, end)| Segment { start, end }).collect(),
        mode,
        format: "mp4".into(),
        gif: Default::default(),
        joined: false,
        output_dir: Some(dir.into()),
    }
}

#[test]
fn fast_cut_copies_from_the_previous_keyframe() {
    let dir = out("fast");
    let request = request("1080p30_h264.mp4", &dir, Mode::Fast, &[(3.5, 7.2)]);
    let media = probe(&Job::quiet(), &request.path).unwrap();
    let frames = Frames::read(&Job::quiet(), &media).unwrap();
    let planned = &plan(&media, &frames, &request.segments, Mode::Fast)[0];
    assert!((planned.start - 2.0).abs() < 0.01 && (planned.shift - 1.5).abs() < 0.01, "{planned:?}");

    let job = Job::quiet();
    let result = run(&job, &request).unwrap();
    assert!(job.log().contains("-c | copy") && !job.log().contains("libx264"));
    let file = std::path::Path::new(&result.files[0]);
    let made = probe(&Job::quiet(), file).unwrap();
    println!("fast: {:.3} s, codec params same: {}", made.duration, made.video.as_ref().unwrap().params == media.video.unwrap().params);
    assert!((made.duration - 5.2).abs() < 0.15, "{}", made.duration);
    let (a, b) = (gray_frames(file, 0.0, 1), gray_frames(&request.path, planned.start, 1));
    assert!(difference(&a[0], &b[0]) < 0.5);
    assert_eq!(names(&dir), ["1080p30_h264 cut.mp4"]);
}

#[test]
fn precise_cut_is_frame_exact_and_copies_the_middle() {
    let dir = out("precise");
    // Frame 101 up to frame 251, both off the keyframes at 60, 120, 180, 240.
    let request = request("1080p30_h264.mp4", &dir, Mode::Precise, &[(101.0 / 30.0, 251.0 / 30.0)]);
    let job = Job::quiet();
    let result = run(&job, &request).unwrap();
    assert!(result.notes.is_empty(), "fell back: {:?}\n{}", result.notes, job.log());
    let file = std::path::Path::new(&result.files[0]);
    let made = gray_frames(file, 0.0, 400);
    let source = gray_frames(&request.path, 101.0 / 30.0, 150);
    assert_eq!(made.len(), 150);
    let worst = made.iter().zip(&source).map(|(a, b)| difference(a, b)).fold(0.0, f64::max);
    let off_by_one = difference(&made[0], &source[1]);
    println!("precise: 150 frames, worst difference {worst:.2}, one frame off would be {off_by_one:.2}");
    assert!(worst < 1.5 && worst < off_by_one);
    let sync = flashes(file, 30.0).iter().zip(beeps(file)).skip(1).map(|(f, b)| (f - b).abs()).fold(0.0, f64::max);
    println!("precise: worst A/V offset {:.0} ms", sync * 1000.0);
    assert!(sync < 0.04);
}

#[test]
fn precise_joined_segments_stay_in_order() {
    let dir = out("precise-joined");
    let mut request = request("1080p30_h264.mp4", &dir, Mode::Precise, &[(0.5, 4.1), (6.3, 9.0)]);
    request.joined = true;
    let job = Job::quiet();
    let result = run(&job, &request).unwrap();
    assert!(result.notes.is_empty(), "fell back: {:?}\n{}", result.notes, job.log());
    let file = std::path::Path::new(&result.files[0]);
    let made = gray_frames(file, 0.0, 400);
    assert_eq!(made.len(), 108 + 81);
    let second = gray_frames(&request.path, 6.3, 81);
    assert!(difference(&made[108], &second[0]) < 1.5);
    assert!(difference(&made[188], &second[80]) < 1.5);
}

#[test]
fn precise_cut_of_a_rotated_clip_stays_upright() {
    let dir = out("precise-rotated");
    let request = request("rotated_phone.mp4", &dir, Mode::Precise, &[(0.7, 4.3)]);
    let job = Job::quiet();
    let result = run(&job, &request).unwrap();
    let made = probe(&job, std::path::Path::new(&result.files[0])).unwrap().video.unwrap();
    let source = probe(&job, &request.path).unwrap().video.unwrap();
    println!("rotated: {} to {}, notes {:?}", source.rotation, made.rotation, result.notes);
    assert_eq!((made.width, made.height), (1080, 1920));
    let (a, b) = (gray_frames(std::path::Path::new(&result.files[0]), 0.0, 1), gray_frames(&request.path, 0.7, 1));
    assert!(difference(&a[0], &b[0]) < 2.0);
}

#[test]
fn precise_cut_of_other_codecs_re_encodes_and_says_so() {
    for (name, start, end) in [("4k60_hevc.mkv", 1.25, 2.0), ("vfr.mp4", 2.0, 4.0), ("old_360p25.avi", 1.0, 3.0)] {
        let dir = out(&format!("precise-{}", &name[..3]));
        let request = request(name, &dir, Mode::Precise, &[(start, end)]);
        let result = run(&Job::quiet(), &request).unwrap();
        println!("{name}: {:?}", result.notes);
        assert!(result.notes[0].contains("whole segment was re-encoded"));
        let file = std::path::Path::new(&result.files[0]);
        let (a, b) = (gray_frames(file, 0.0, 1), gray_frames(&request.path, start, 1));
        assert!(difference(&a[0], &b[0]) < 3.0, "{name} {}", difference(&a[0], &b[0]));
    }
}

#[test]
fn urdu_paths_and_name_clashes_work() {
    let dir = out("اردو فولڈر 'quoted' & more");
    let request = request("اردو ویڈیو clip 01.mp4", &dir, Mode::Precise, &[(0.4, 4.0)]);
    run(&Job::quiet(), &request).unwrap();
    run(&Job::quiet(), &request).unwrap();
    assert_eq!(names(&dir), ["اردو ویڈیو clip 01 cut (2).mp4", "اردو ویڈیو clip 01 cut.mp4"]);
}

#[test]
fn cancel_kills_ffmpeg_and_leaves_nothing() {
    let dir = out("cancel");
    let request = request("4k60_hevc.mkv", &dir, Mode::Precise, &[(0.0, 4.0)]);
    let job = Job::quiet();
    let canceller = job.clone();
    let watched = dir.clone();
    std::thread::spawn(move || {
        while !job_started(&watched) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(700));
        canceller.cancel();
    });
    let started = Instant::now();
    let failure = run(&job, &request).unwrap_err();
    println!("cancel: returned after {:.1} s", started.elapsed().as_secs_f64());
    assert!(failure.cancelled);
    assert!(names(&dir).is_empty(), "{:?}", names(&dir));
}

fn job_started(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir).unwrap().flatten().any(|e| std::fs::read_dir(e.path()).is_ok_and(|mut d| d.next().is_some()))
}
