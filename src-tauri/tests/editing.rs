//! Crop, words, fades and volume, sound-only cuts, shots, and transitions, photos and music in a join.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use darzi_lib::adjust::{self, Adjust, Crop, Sound};
use darzi_lib::convert::{run as convert_run, ConvertRequest, Options};
use darzi_lib::cut::{self, CutRequest, Mode, Segment};
use darzi_lib::extract::Gif;
use darzi_lib::job::{Job, Result, Workspace};
use darzi_lib::join::{self, Between, JoinRequest, Music, Target};
use darzi_lib::picture::Fit;
use darzi_lib::probe::{probe, Media};
use darzi_lib::scenes;
use darzi_lib::words::{Place, Title};

fn read(path: &Path) -> Media {
    probe(&Job::quiet(), path).unwrap()
}

fn make(dir: &Path, name: &str, args: &[&str]) -> PathBuf {
    let file = dir.join(name);
    let (_, log) = ffmpeg(&[&["-v", "error", "-y"], args, &[file.to_str().unwrap()]].concat());
    assert!(file.exists(), "{log}");
    file
}

fn adjusted(path: &Path, dir: &Path, adjust: Adjust) -> Result<PathBuf> {
    let options = Options { adjust, ..Options::default() };
    let request = ConvertRequest { path: path.into(), to: "adjust".into(), options, output_dir: Some(dir.into()) };
    let job = Job::quiet();
    convert_run(&job, &request).map(|o| o.files[0].clone().into()).inspect_err(|e| println!("{} {}\n{}", e.message, e.log, job.log()))
}

fn plays(file: &Path) {
    let (_, complaints) = ffmpeg(&["-v", "error", "-i", file.to_str().unwrap(), "-f", "null", "-"]);
    assert!(complaints.trim().is_empty(), "{complaints}");
}

/// Loudest sample between two times, 0 to 32767.
fn peak(file: &Path, from: f64, to: f64) -> u16 {
    let (data, _) = ffmpeg(&[
        "-v", "error", "-ss", &from.to_string(), "-t", &(to - from).to_string(), "-i", file.to_str().unwrap(), "-map", "0:a:0", "-ac", "1",
        "-f", "s16le", "-",
    ]);
    data.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs()).max().unwrap_or(0)
}

fn average(frame: &[u8]) -> f64 {
    frame.iter().map(|&p| f64::from(p)).sum::<f64>() / frame.len() as f64
}

#[test]
fn a_crop_keeps_the_chosen_part() {
    let dir = out("crop");
    // Left half black, right half white
    let source = make(&dir, "halves.mp4", &["-f", "lavfi", "-i", "color=black:s=1280x720:r=30:d=2,drawbox=x=640:w=640:h=720:c=white:t=fill", "-pix_fmt", "yuv420p"]);
    let right = Crop { x: 0.5, y: 0.0, width: 0.31641, height: 1.0 };
    let file = adjusted(&source, &dir, Adjust { crop: Some(right), ..Adjust::default() }).unwrap();
    let video = read(&file).video.unwrap();
    assert_eq!((video.width, video.height), (406, 720));
    assert!(average(&gray_frames(&file, 1.0, 1)[0]) > 220.0);

    let turned = adjusted(&source, &dir, Adjust { crop: Some(right), turn: 90, ..Adjust::default() }).unwrap();
    let video = read(&turned).video.unwrap();
    assert_eq!((video.width, video.height), (720, 406));

    // The crop follows the picture as it is shown, also when the file stores it on its side.
    let phone = adjusted(&clip("rotated_phone.mp4"), &dir, Adjust { crop: Some(Crop { x: 0.0, y: 0.0, width: 1.0, height: 0.5 }), ..Adjust::default() }).unwrap();
    let video = read(&phone).video.unwrap();
    assert_eq!((video.width, video.height), (1080, 960));
    plays(&phone);
}

#[test]
fn words_land_on_the_picture() {
    let dir = out("words, it's [odd]; 100%");
    let source = make(&dir, "black.mp4", &["-f", "lavfi", "-i", "color=black:s=1280x720:r=30:d=6", "-pix_fmt", "yuv420p"]);
    let title = Title { text: "درزی: {cut} 100%\nsecond line".into(), place: Place::Top, ..Title::default() };
    let file = adjusted(&source, &dir, Adjust { title: title.clone(), ..Adjust::default() }).unwrap();
    let frame = gray_frames(&file, 3.0, 1).remove(0);
    let (top, bottom) = (average(&frame[..160 * 45]), average(&frame[160 * 45..]));
    println!("title: top half {top:.1}, bottom half {bottom:.1}");
    assert!(top > bottom + 3.0);

    let fast = adjusted(&source, &dir, Adjust { title: title.clone(), speed: 4.0, ..Adjust::default() }).unwrap();
    assert!(average(&gray_frames(&fast, 1.4, 1)[0][..160 * 45]) > 3.0, "the text stays until the end at any speed");
    let slow = adjusted(&source, &dir, Adjust { title, speed: 0.5, ..Adjust::default() }).unwrap();
    assert!(average(&gray_frames(&slow, 11.8, 1)[0][..160 * 45]) > 3.0);

    let srt = dir.join("الفاظ.srt");
    fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,500\nیہ ایک جملہ ہے\n\n2\n00:00:04,000 --> 00:00:05,000\nEnglish line\n").unwrap();
    let wanted = Adjust { subtitles: Some(srt.clone()), speed: 2.0, ..Adjust::default() };
    let file = adjusted(&source, &dir, wanted.clone()).unwrap();
    // At twice the speed the first line shows from 0.5 to 1.25 s and the second from 2 to 2.5 s.
    let brightest = |frame: &[u8]| frame.iter().copied().max().unwrap();
    let light = |at: f64| brightest(&gray_frames(&file, at, 1)[0]);
    let seen: Vec<_> = [0.2, 0.8, 1.6, 2.2, 2.8].into_iter().map(light).collect();
    println!("subtitles: {seen:?}");
    assert!(seen[1] > 50 && seen[3] > 50 && seen[0].max(seen[2]).max(seen[4]) < 10);

    // The preview shows the line that belongs to its time.
    let work = Workspace::beside(&dir).unwrap();
    let look = |time: f64| {
        let data = adjust::look(&Job::quiet(), &read(&source), &wanted, time, &work).unwrap();
        brightest(&image::load_from_memory(&data).unwrap().to_luma8())
    };
    assert!(look(1.5) > 150 && look(3.0) < 30);

    // A text at the bottom leaves room for the subtitles under it.
    let title = Title { text: "گاؤں کی شام".into(), place: Place::Bottom, ..Title::default() };
    let both = adjusted(&source, &dir, Adjust { title, subtitles: Some(srt.clone()), ..Adjust::default() }).unwrap();
    let frame = gray_frames(&both, 3.0, 1).remove(0);
    assert!(brightest(&frame[160 * 60..160 * 75]) > 150 && brightest(&frame[160 * 76..]) < 20);

    fs::write(&srt, "nothing useful").unwrap();
    assert!(adjusted(&source, &dir, wanted).unwrap_err().message.contains("no subtitles"));
}

#[test]
fn fades_and_volume_change_picture_and_sound() {
    let dir = out("fades");
    let source = make(&dir, "tone.mp4", &["-f", "lavfi", "-i", "color=white:s=640x360:r=30:d=6", "-f", "lavfi", "-i", "sine=440:d=6,volume=2", "-shortest", "-pix_fmt", "yuv420p"]);
    let file = adjusted(&source, &dir, Adjust { fade_in: 1.0, fade_out: 2.0, volume: 50.0, ..Adjust::default() }).unwrap();
    let light: Vec<_> = [0.0, 3.0, 5.9].into_iter().map(|t| average(&gray_frames(&file, t, 1)[0])).collect();
    let (start, middle, end, before) = (peak(&file, 0.0, 0.08), peak(&file, 2.0, 3.0), peak(&file, 5.85, 6.0), peak(&source, 2.0, 3.0));
    println!("light {light:.0?}, sound {start} {middle} {end}, source {before}");
    assert!(light[0] < 40.0 && light[1] > 220.0 && light[2] < 60.0);
    assert!(start < middle / 4 && end < middle / 4);
    assert!((f64::from(middle) / f64::from(before) - 0.5).abs() < 0.1);

    let loud = adjusted(&source, &dir, Adjust { volume: 400.0, sound: Sound::Keep, ..Adjust::default() }).unwrap();
    assert!(read(&loud).video.unwrap().params == read(&source).video.unwrap().params, "only the sound changed, so the picture is copied");
    assert!(peak(&loud, 2.0, 3.0) > before);
    assert!(adjusted(&source, &dir, Adjust { fade_in: 4.0, fade_out: 4.0, ..Adjust::default() }).is_err());
}

#[test]
fn segments_can_be_saved_as_sound() {
    let dir = out("cut-sound");
    let parts = vec![Segment { start: 1.0, end: 3.0 }, Segment { start: 6.0, end: 9.0 }];
    let request = |path: PathBuf, format: &str, joined| CutRequest {
        path,
        segments: parts.clone(),
        mode: Mode::Fast,
        format: format.into(),
        gif: Gif::default(),
        joined,
        output_dir: Some(dir.clone()),
    };
    let source = clip("1080p30_h264.mp4");
    for (format, joined) in [("mp3", true), ("wav", false), ("m4a", true), ("flac", true)] {
        let files = cut::run(&Job::quiet(), &request(source.clone(), format, joined)).unwrap().files;
        assert_eq!(files.len(), if joined { 1 } else { 2 });
        let heard = beeps(Path::new(&files[0]));
        let media = read(Path::new(&files[0]));
        println!("{format}: {:.3} s, {heard:.2?}", media.duration);
        assert!(media.video.is_none() && (media.duration - if joined { 5.0 } else { 2.0 }).abs() < 0.1);
        assert_eq!(heard.len(), if joined { 5 } else { 2 });
    }
    let silent = CutRequest { segments: vec![parts[0]], ..request(clip("no_audio.mp4"), "mp3", false) };
    assert!(cut::run(&Job::quiet(), &silent).unwrap_err().message.contains("no sound"));
}

#[test]
fn every_shot_is_found() {
    let dir = out("shots");
    let source = make(
        &dir,
        "shots.mp4",
        &[
            "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=3", "-f", "lavfi", "-i", "mandelbrot=s=640x360:r=30", "-f", "lavfi", "-i", "smptebars=s=640x360:r=30:d=2",
            "-filter_complex", "[1]trim=end=4,setpts=PTS-STARTPTS[m];[0][m][2]concat=n=3", "-pix_fmt", "yuv420p",
        ],
    );
    let work = Workspace::beside(&dir).unwrap();
    let parts = scenes::find(&Job::quiet(), &read(&source), 10.0, &work).unwrap();
    println!("{parts:?}");
    let starts: Vec<_> = parts.iter().map(|p| (p.start * 10.0).round() / 10.0).collect();
    assert_eq!(starts, [0.0, 3.0, 7.0]);
}

#[test]
fn a_photo_stored_sideways_stands_upright() {
    let dir = out("phone-photo");
    // Orientation 6: the camera was held upright, the file is stored lying down.
    let plain = make(&dir, "plain.jpg", &["-f", "lavfi", "-i", "color=white:s=1600x1200", "-frames:v", "1", "-update", "1"]);
    let exif = [
        &b"\xFF\xE1\x00\x22Exif\0\0MM\0\x2A\0\0\0\x08\0\x01"[..],
        &b"\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0"[..],
    ]
    .concat();
    let data = fs::read(plain).unwrap();
    let photo = dir.join("phone.jpg");
    fs::write(&photo, [&data[..2], &exif, &data[2..]].concat()).unwrap();
    let video = read(&photo).video.unwrap();
    assert_eq!((video.width, video.height), (1200, 1600));

    let target = Target { width: 1280, height: 720, fps: "30".into(), fit: Fit::Bars, between: Between::Cut };
    let request = JoinRequest { paths: vec![photo.clone(), photo], photo_seconds: 2.0, music: None, target, format: "mp4".into(), name: "joined".into(), output_dir: Some(dir) };
    let file = PathBuf::from(&join::run(&Job::quiet(), &request).unwrap().files[0]);
    let frame = gray_frames(&file, 1.0, 1).remove(0);
    let row = &frame[160 * 45..160 * 46];
    let white = row.iter().filter(|p| **p > 200).count();
    println!("{white} of 160 columns are photo");
    assert!((65..=70).contains(&white), "540 of 1280 columns should be the photo");
}

fn joined(dir: &Path, paths: Vec<PathBuf>, between: Between, music: Option<Music>) -> PathBuf {
    let target = Target { width: 1280, height: 720, fps: "30".into(), fit: Fit::Blur, between };
    let request = JoinRequest { paths, photo_seconds: 3.0, music, target, format: "mp4".into(), name: "joined".into(), output_dir: Some(dir.into()) };
    let job = Job::quiet();
    join::run(&job, &request).inspect_err(|e| println!("{} {}\n{}", e.message, e.log, job.log())).unwrap().files[0].clone().into()
}

#[test]
fn a_dissolve_overlaps_picture_and_sound() {
    let dir = out("dissolve");
    let names = ["1080p30_h264.mp4", "no_audio.mp4", "portrait_1080x1920.mp4"];
    let file = joined(&dir, names.iter().map(|n| clip(n)).collect(), Between::Dissolve, None);
    plays(&file);
    let lengths: Vec<_> = names.iter().map(|n| (read(&clip(n)).duration * 30.0).round() / 30.0).collect();
    let expected = lengths.iter().sum::<f64>() - 1.2;
    let media = read(&file);
    println!("{:.3} s, expected {expected:.3}", media.duration);
    assert!((media.duration - expected).abs() < 0.05);
    // The last clip starts 1.2 s earlier than in a plain join, with its flashes and beeps still together.
    let offset = lengths[0] + lengths[1] - 1.2;
    let inside = |list: Vec<f64>| -> Vec<f64> { list.into_iter().map(|t| t - offset).filter(|t| *t > 0.7).collect() };
    let (seen, heard) = (inside(flashes(&file, 30.0)), inside(beeps(&file)));
    println!("{seen:.3?} {heard:.3?}");
    assert!(seen.len() == 4 && heard.len() == 4);
    assert!(seen.iter().zip(&heard).zip(1..).all(|((s, h), n)| (s - f64::from(n)).abs() < 0.05 && (s - h).abs() < 0.05));
}

#[test]
fn photos_music_and_black_between_clips() {
    let dir = out("slideshow");
    let photo = make(&dir, "فوٹو 50%d.png", &["-f", "lavfi", "-i", "color=0x20A0FF:s=900x1200", "-frames:v", "1", "-update", "1"]);
    let second = make(&dir, "photo.jpg", &["-f", "lavfi", "-i", "color=white:s=1601x901", "-frames:v", "1", "-update", "1"]);
    let song = make(&dir, "song.mp3", &["-f", "lavfi", "-i", "sine=300:d=2"]);
    assert!(read(&photo).still && read(&photo).duration == 0.0 && !read(&clip("no_audio.mp4")).still);
    let music = Music { path: song, volume: 60.0, clips: 100.0 };
    let file = joined(&dir, vec![photo, clip("no_audio.mp4"), second], Between::Black, Some(music));
    plays(&file);
    let media = read(&file);
    println!("{:.2} s", media.duration);
    assert!((media.duration - 10.0).abs() < 0.05);
    let light: Vec<_> = [1.5, 3.0, 6.99, 8.5].into_iter().map(|t| average(&gray_frames(&file, t, 1)[0])).collect();
    println!("light {light:.0?}");
    assert!(light[1] < 30.0 && light[2] < 40.0 && light[3] > 220.0);
    // The song is two seconds long and has to come around again, then fade out.
    let (early, late, end) = (peak(&file, 0.5, 1.5), peak(&file, 6.0, 7.0), peak(&file, 9.9, 10.0));
    println!("music {early} {late} {end}");
    assert!(late > early / 2 && early > 500 && end < early / 4);
}
