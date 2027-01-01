mod common;

use std::path::{Path, PathBuf};

use common::*;
use darzi_lib::adjust::{self, Adjust};
use darzi_lib::extract::{self, FrameRequest};
use darzi_lib::job::{Job, Workspace};
use darzi_lib::join::{judge, run, Between, JoinRequest, Target};
use darzi_lib::picture::Fit;
use darzi_lib::probe::{probe, ratio, Frames};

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

/// Tall clips are decoded by the graphics card, which once turned the blurred sides green.
#[test]
fn colors_stay_true_beside_a_tall_clip() {
    let dir = out("join-colors");
    let source = dir.join("tall.mp4");
    ffmpeg(&["-y", "-f", "lavfi", "-i", "color=0xC86432:s=1080x1920:r=30:d=2", "-pix_fmt", "yuv420p", source.to_str().unwrap()]);
    for (fit, between) in [(Fit::Blur, Between::Cut), (Fit::Blur, Between::Dissolve), (Fit::Crop, Between::Cut), (Fit::Bars, Between::Cut)] {
        let mut request = request(&[], &dir, "30", fit);
        request.paths = vec![source.clone(), source.clone()];
        request.target.between = between;
        let made = run(&Job::quiet(), &request).unwrap().files.remove(0);
        for at in ["0.5", "1.7", "2.5"] {
            let (frame, _) = ffmpeg(&["-v", "error", "-ss", at, "-i", &made, "-frames:v", "1", "-vf", "scale=16:9,format=rgb24", "-f", "rawvideo", "-"]);
            let pixel = |x: usize| [0, 1, 2].map(|c| i32::from(frame[(4 * 16 + x) * 3 + c]));
            println!("{fit:?} {between:?} at {at}: left {:?}, middle {:?}, right {:?}", pixel(1), pixel(8), pixel(14));
            let near = |x: usize, wanted: [i32; 3]| pixel(x).iter().zip(wanted).all(|(a, b)| (a - b).abs() < 14);
            let sides = match fit {
                Fit::Bars => [0, 0, 0],
                Fit::Blur => [180, 80, 30],
                Fit::Crop => [200, 100, 50],
            };
            assert!(near(8, [200, 100, 50]) && near(1, sides) && near(14, sides));
        }
    }
}

/// Players read HD video without color labels as BT.709, so that is what every result must be made from.
#[test]
fn unlabelled_hd_video_keeps_its_colors() {
    let dir = out("unlabelled");
    let source = dir.join("plain.mp4");
    ffmpeg(&[
        "-y", "-f", "lavfi", "-i", "color=0xC86432:s=1280x720:r=30:d=2", "-vf",
        "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,setparams=colorspace=unknown:color_primaries=unknown:color_trc=unknown",
        source.to_str().unwrap(),
    ]);
    let media = probe(&Job::quiet(), &source).unwrap();
    assert_eq!(media.video.as_ref().unwrap().color_space, "");
    let close = |what: &str, pixel: &[u8]| {
        println!("{what}: {pixel:?}");
        assert!(pixel.iter().zip([200, 100, 50]).all(|(a, b)| a.abs_diff(b) < 8), "{what} {pixel:?}");
    };

    let mut request = request(&[], &dir, "30", Fit::Blur);
    request.paths = vec![source.clone(), source.clone()];
    let made = run(&Job::quiet(), &request).unwrap().files.remove(0);
    let (pixel, _) = ffmpeg(&["-v", "error", "-i", &made, "-frames:v", "1", "-vf", "scale=in_color_matrix=bt709,crop=1:1,format=rgb24", "-f", "rawvideo", "-"]);
    close("joined", &pixel);

    let frames = Frames::read(&Job::quiet(), &media).unwrap();
    let request = FrameRequest { path: source.clone(), time: 1.0, output_dir: Some(dir.clone()) };
    let saved = extract::frame(&Job::quiet(), &media, &frames, &request).unwrap().files.remove(0);
    close("saved frame", &image::open(saved).unwrap().to_rgb8().get_pixel(600, 300).0);

    let work = Workspace::beside(&dir).unwrap();
    let look = adjust::look(&Job::quiet(), &media, &Adjust::default(), 1.0, &work).unwrap();
    close("adjust picture", &image::load_from_memory(&look).unwrap().to_rgb8().get_pixel(300, 150).0);
}
