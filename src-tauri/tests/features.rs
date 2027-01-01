//! Frames, GIFs, silence, many segments, and the "fit size" and "adjust" conversions.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use darzi_lib::adjust::{Adjust, Sound};
use darzi_lib::convert::{detect, run as convert_run, ConvertRequest, Options};
use darzi_lib::cut::{self, CutRequest, Mode, Segment};
use darzi_lib::extract::{self, FrameRequest, Gif};
use darzi_lib::job::{Job, Result, Workspace};
use darzi_lib::probe::{probe, Frames, Media};
use darzi_lib::silence;

fn read(path: &Path) -> Media {
    probe(&Job::quiet(), path).unwrap()
}

fn convert(path: &Path, to: &str, dir: &Path, options: Options) -> Result<(PathBuf, Vec<String>)> {
    let request = ConvertRequest { path: path.into(), to: to.into(), options, output_dir: Some(dir.into()) };
    convert_run(&Job::quiet(), &request).map(|o| (o.files[0].clone().into(), o.notes))
}

fn cut(path: PathBuf, dir: &Path, format: &str, segments: Vec<Segment>) -> Result<PathBuf> {
    let request = CutRequest { path, segments, mode: Mode::Precise, format: format.into(), gif: Gif { width: 320, fps: 10 }, joined: true, output_dir: Some(dir.into()) };
    let job = Job::quiet();
    cut::run(&job, &request).map(|o| o.files[0].clone().into()).inspect_err(|_| println!("{}", job.log()))
}

fn make(dir: &Path, name: &str, args: &[&str]) -> PathBuf {
    let file = dir.join(name);
    let (_, log) = ffmpeg(&[&["-v", "error", "-y"], args, &[file.to_str().unwrap()]].concat());
    assert!(file.exists(), "{log}");
    file
}

#[test]
fn a_saved_frame_is_the_one_on_screen() {
    let dir = out("frame");
    for (name, number, rate) in [("1080p30_h264.mp4", 101, 30.0), ("rotated_phone.mp4", 33, 30.0), ("اردو ویڈیو clip 01.mp4", 20, 30.0)] {
        let path = clip(name);
        let media = read(&path);
        let frames = Frames::read(&Job::quiet(), &media).unwrap();
        let at = f64::from(number) / rate;
        let request = FrameRequest { path: path.clone(), time: at + 0.3 / rate, output_dir: Some(dir.clone()) };
        let file: PathBuf = extract::frame(&Job::quiet(), &media, &frames, &request).unwrap().files[0].clone().into();
        let (saved, source) = (shown_frames(&file, 0.0, 1), shown_frames(&path, at - 1.0 / rate, 3));
        let off: Vec<_> = source.iter().map(|f| difference(&saved[0], f)).collect();
        println!("{file:?}: previous {:.2}, wanted {:.2}, next {:.2}", off[0], off[1], off[2]);
        assert!(off[1] < 1.0 && off[1] < off[0] && off[1] < off[2]);
        let (video, picture) = (media.video.unwrap(), image::image_dimensions(&file).unwrap());
        assert_eq!(picture, (video.width, video.height));
    }
    assert!(names(&dir).contains(&"1080p30_h264 frame 00-00-03.367.png".to_string()), "{:?}", names(&dir));
}

#[test]
fn hdr_and_last_frames_can_be_saved() {
    let dir = out("frame-odd");
    for name in ["hdr10.mkv", "vfr.mp4", "old_360p25.avi"] {
        let path = clip(name);
        let media = read(&path);
        let frames = Frames::read(&Job::quiet(), &media).unwrap();
        let request = FrameRequest { path, time: media.duration + 5.0, output_dir: Some(dir.clone()) };
        extract::frame(&Job::quiet(), &media, &frames, &request).unwrap();
    }
    assert_eq!(names(&dir).len(), 3);
}

#[test]
fn gifs_hold_the_kept_parts_in_order() {
    let dir = out("gif");
    let path = clip("1080p30_h264.mp4");
    let file = cut(path.clone(), &dir, "gif", vec![Segment { start: 1.0, end: 2.0 }, Segment { start: 5.0, end: 6.5 }]).unwrap();
    let media = read(&file);
    let video = media.video.as_ref().unwrap();
    println!("{:.2} s, {}x{} at {} fps, {} bytes", media.duration, video.width, video.height, video.fps, media.size);
    assert!((media.duration - 2.5).abs() < 0.15);
    assert_eq!((video.width, video.height, video.codec.as_str()), (320, 180, "gif"));
    let made = gray_frames(&file, 0.0, 40);
    let (first, second) = (gray_frames(&path, 1.0, 1), gray_frames(&path, 5.0, 1));
    assert!(difference(&made[0], &first[0]) < 6.0 && difference(&made[10], &second[0]) < 6.0);
    assert_eq!(names(&dir), ["1080p30_h264 cut.gif"]);

    // A GIF can come back as a video, and is not offered as a GIF again.
    let info = detect(&Job::quiet(), &file).unwrap();
    assert!(info.choices.iter().all(|c| c.id != "gif") && info.real_type == "GIF");
    let (video, _) = convert(&file, "mp4", &dir, Options::default()).unwrap();
    assert!((read(&video).duration - 2.5).abs() < 0.2);
    let (whole, _) = convert(&clip("no_audio.mp4"), "gif", &dir, Options::default()).unwrap();
    assert!(whole.ends_with("no_audio.gif"));
}

#[test]
fn many_segments_stay_exact_with_one_input() {
    for (name, step) in [("1080p30_h264.mp4", 0.6), ("vfr.mp4", 0.45)] {
        let dir = out(&format!("many-{}", &name[..3]));
        let path = clip(name);
        let frames = Frames::read(&Job::quiet(), &read(&path)).unwrap();
        let segments: Vec<_> = (0..12).map(|i| Segment { start: 0.2 + f64::from(i) * step, end: 0.5 + f64::from(i) * step }).collect();
        let expected: usize = segments.iter().map(|s| frames.count(frames.snap(s.start).unwrap(), frames.snap(s.end).unwrap())).sum();
        let file = cut(path.clone(), &dir, "mp4", segments.clone()).unwrap();
        let made = gray_frames(&file, 0.0, 400);
        let media = read(&file);
        println!("{name}: {} frames, {expected} expected, {:.2} s, sound {}", made.len(), media.duration, media.audio.is_some());
        assert_eq!(made.len(), expected);
        assert!(media.audio.is_some() && (media.duration - 3.6).abs() < 0.3);
        let last = gray_frames(&path, frames.snap(segments[11].end).unwrap(), 1);
        let (end, start) = (difference(&made[made.len() - 1], &last[0]), difference(&made[0], &last[0]));
        assert!(end < start, "the last frame is {end:.1} from the end and {start:.1} from the start");
    }
}

#[test]
fn a_long_list_fits_on_the_command_line() {
    let dir = out("many-long-names");
    let long = dir.join("a folder with a rather long name ".repeat(3).trim());
    std::fs::create_dir_all(&long).unwrap();
    let path = make(&long, "talk.mkv", &["-f", "lavfi", "-i", "testsrc2=s=320x180:r=25:d=60", "-f", "lavfi", "-i", "sine=d=60", "-c:v", "mpeg4", "-shortest"]);
    let segments: Vec<_> = (0..200).map(|i| Segment { start: f64::from(i) * 0.28, end: f64::from(i) * 0.28 + 0.2 }).collect();
    let media = read(&cut(path, &dir, "mp4", segments).unwrap());
    println!("200 segments: {:.2} s", media.duration);
    assert!((media.duration - 40.0).abs() < 0.5);
}

#[test]
fn silence_is_found_in_a_real_file() {
    let dir = out("silence");
    // Sound at 0 to 2 s, 5 to 7 s and 7.3 to 9 s of 12 s.
    let file = make(&dir, "talk.mp4", &["-f", "lavfi", "-i", "testsrc2=s=320x180:r=30:d=12", "-f", "lavfi", "-i", "sine=f=300:d=12",
        "-af", "volume='if(between(t,0,2)+between(t,5,7)+between(t,7.3,9),0.8,0.0005)':eval=frame", "-preset", "ultrafast"]);
    let job = Job::quiet();
    let find = |file: &Path, gap| silence::find(&job, &read(file), 28.0, gap, &Workspace::beside(&dir).unwrap());
    let parts = find(&file, 1.0).unwrap();
    println!("{parts:?}");
    let wanted = [(0.0, 2.12), (4.88, 9.12)];
    assert_eq!(parts.len(), 2);
    assert!(parts.iter().zip(wanted).all(|(p, (start, end))| (p.start - start).abs() < 0.08 && (p.end - end).abs() < 0.08));
    assert!(find(&clip("no_audio.mp4"), 1.0).unwrap_err().message.contains("no sound"));
    assert_eq!(names(&dir), ["talk.mp4"]);
}

#[test]
fn fit_size_stays_under_the_limit() {
    let dir = out("fit");
    let source = make(&dir, "big.mp4", &["-f", "lavfi", "-i", "testsrc2=s=1920x1080:r=60:d=12", "-f", "lavfi", "-i", "sine=d=12", "-vf", "noise=alls=12:allf=t", "-preset", "ultrafast", "-crf", "20"]);
    for megabytes in [1.0, 3.0] {
        let (file, notes) = convert(&source, "fit", &dir, Options { megabytes, ..Options::default() }).unwrap();
        let (made, video) = (read(&file), read(&file).video.unwrap());
        println!("{} to {} bytes, {}x{} at {} {notes:?}", read(&source).size, made.size, video.width, video.height, video.fps_ratio);
        assert!(made.size as f64 <= megabytes * 1e6 && made.size as f64 > megabytes * 6e5);
        assert!((made.duration - 12.0).abs() < 0.2 && made.audio.is_some());
        assert!(file.ends_with(format!("big {megabytes} MB.mp4")));
    }
    let refused = convert(&source, "fit", &dir, Options { megabytes: 5000.0, ..Options::default() }).unwrap_err();
    assert!(refused.message.contains("already fits"), "{}", refused.message);
    assert_eq!(names(&dir), ["big 1 MB.mp4", "big 3 MB.mp4", "big.mp4"]);
}

#[test]
fn turning_and_speed_change_picture_and_sound_together() {
    let dir = out("adjust");
    let source = clip("1080p30_h264.mp4");
    let length = read(&source).duration;
    let adjust = |turn, speed, sound| Options { adjust: Adjust { turn, speed, sound, ..Adjust::default() }, ..Options::default() };

    let (turned, _) = convert(&source, "adjust", &dir, adjust(90, 1.0, Sound::Keep)).unwrap();
    let video = read(&turned).video.unwrap();
    assert_eq!((video.width, video.height, video.rotation), (1080, 1920, 0));

    let (fast, _) = convert(&source, "adjust", &dir, adjust(0, 2.0, Sound::Even)).unwrap();
    let media = read(&fast);
    let (flash, beep) = (flashes(&fast, 30.0), beeps(&fast));
    let worst = flash.iter().skip(1).map(|f| beep.iter().map(|b| (f - b).abs()).fold(f64::MAX, f64::min)).fold(0.0, f64::max);
    println!("twice as fast: {length:.2} to {:.2} s, {} Hz, worst A/V offset {:.0} ms", media.duration, media.audio.as_ref().unwrap().sample_rate, worst * 1000.0);
    assert!((media.duration - length / 2.0).abs() < 0.15 && worst < 0.06);
    assert_eq!(media.audio.unwrap().sample_rate, 48_000);

    let phone = clip("vfr.mp4");
    let (slow, _) = convert(&phone, "adjust", &dir, adjust(0, 0.5, Sound::Keep)).unwrap();
    let (before, after) = (gray_frames(&phone, 0.0, 400).len(), gray_frames(&slow, 0.0, 400).len());
    println!("half speed, varying rate: {before} to {after} frames, {:.2} s", read(&slow).duration);
    assert!(before == after && (read(&slow).duration - 12.0).abs() < 0.3);
}

#[test]
fn changing_only_the_sound_copies_the_picture() {
    let dir = out("adjust-sound");
    let source = clip("1080p30_h264.mp4");
    let adjust = |speed, sound| Options { adjust: Adjust { speed, sound, ..Adjust::default() }, ..Options::default() };
    let before = read(&source).video.unwrap();
    for sound in [Sound::Mute, Sound::Even] {
        let (file, _) = convert(&source, "adjust", &dir, adjust(1.0, sound)).unwrap();
        let media = read(&file);
        assert_eq!(media.video.unwrap().params, before.params, "the picture was re-encoded");
        assert_eq!(media.audio.is_some(), sound == Sound::Even);
    }
    let refused = convert(&source, "adjust", &dir, adjust(1.0, Sound::Keep)).unwrap_err();
    assert!(refused.message.contains("Nothing would change"));

    let (song, _) = convert(&source, "mp3", &dir, Options::default()).unwrap();
    let (slow, _) = convert(&song, "adjust", &dir, adjust(0.5, Sound::Keep)).unwrap();
    let (a, b) = (read(&song), read(&slow));
    println!("{slow:?}: {:.2} to {:.2} s", a.duration, b.duration);
    assert!((b.duration - a.duration * 2.0).abs() < 0.3 && slow.extension().unwrap() == "mp3");
}
