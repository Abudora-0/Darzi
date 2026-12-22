mod common;

use std::path::{Path, PathBuf};

use common::*;
use darzi_lib::convert::{combine, detect, run, CombineRequest, ConvertRequest, Kind, Options};
use darzi_lib::job::Job;
use darzi_lib::pdf::page_count;
use darzi_lib::probe::probe;
use image::{DynamicImage, GenericImageView, Rgba, RgbaImage};

fn convert(path: &Path, to: &str, dir: &Path, options: Options) -> darzi_lib::job::Result<(PathBuf, Vec<String>)> {
    let request = ConvertRequest { path: path.into(), to: to.into(), options, output_dir: Some(dir.into()) };
    run(&Job::quiet(), &request).map(|o| (o.files[0].clone().into(), o.notes))
}

/// A round badge on a transparent ground, wider than tall.
fn badge(dir: &Path) -> PathBuf {
    let picture = RgbaImage::from_fn(400, 300, |x, y| {
        let inside = (x as i32 - 200).pow(2) + (y as i32 - 150).pow(2) < 140 * 140;
        if inside { Rgba([55, 48, 235, 255]) } else { Rgba([0, 0, 0, 0]) }
    });
    let path = dir.join("لوگو badge.png");
    picture.save(&path).unwrap();
    path
}

#[test]
fn images_keep_transparency_or_get_the_chosen_background() {
    let dir = out("images");
    let source = badge(&dir);
    let info = detect(&Job::quiet(), &source).unwrap();
    assert_eq!((info.kind, info.transparent), (Kind::Image, true));

    for to in ["webp", "bmp", "tiff"] {
        let (file, _) = convert(&source, to, &dir, Options::default()).unwrap();
        let made = darzi_lib::still::open(&file).unwrap();
        assert_eq!(made.dimensions(), (400, 300), "{to}");
        assert_eq!(made.get_pixel(2, 2)[3], 0, "{to} lost transparency");
    }
    let options = Options { background: "#D2F04A".into(), ..Default::default() };
    let (jpg, _) = convert(&source, "jpg", &dir, options).unwrap();
    let corner = darzi_lib::still::open(&jpg).unwrap().get_pixel(2, 2);
    assert!(corner[0].abs_diff(0xD2) < 6 && corner[1].abs_diff(0xF0) < 6 && corner[2].abs_diff(0x4A) < 6, "{corner:?}");

    let options = Options { icon_sizes: vec![16, 48, 256], ..Default::default() };
    let (ico, _) = convert(&source, "ico", &dir, options).unwrap();
    let data = std::fs::read(&ico).unwrap();
    let sizes: Vec<_> = (0..data[4] as usize).map(|i| data[6 + i * 16]).collect();
    assert_eq!(sizes, [16, 48, 0], "0 stands for 256");
    let largest = darzi_lib::still::open(&ico).unwrap();
    assert_eq!((largest.dimensions(), largest.get_pixel(1, 1)[3]), ((256, 256), 0));
}

#[test]
fn a_wrong_extension_does_not_fool_detection() {
    let dir = out("detect");
    let fake = dir.join("photo.txt");
    DynamicImage::new_rgb8(20, 10).save_with_format(&fake, image::ImageFormat::Png).unwrap();
    let info = detect(&Job::quiet(), &fake).unwrap();
    assert_eq!((info.kind, info.real_type.as_str()), (Kind::Image, "PNG"));
    let text = dir.join("movie.mp4");
    std::fs::write(&text, "not a movie").unwrap();
    assert!(detect(&Job::quiet(), &text).unwrap().choices.is_empty());
}

#[test]
fn videos_remux_when_they_can() {
    let dir = out("videos");
    for (name, to, copied) in [("720p60.mkv", "mp4", true), ("1080p30_h264.mp4", "mov", true), ("old_360p25.avi", "mkv", true), ("vfr.mp4", "avi", false)] {
        let (file, notes) = convert(&clip(name), to, &dir, Options::default()).unwrap();
        let (a, b) = (probe(&Job::quiet(), &clip(name)).unwrap(), probe(&Job::quiet(), &file).unwrap());
        let (va, vb) = (a.video.unwrap(), b.video.unwrap());
        println!("{name} to {to}: {} to {}, {:.2} s to {:.2} s {notes:?}", va.codec, vb.codec, a.duration, b.duration);
        assert_eq!(copied, va.params == vb.params && va.codec == vb.codec);
        let (_, complaints) = ffmpeg(&["-v", "error", "-i", file.to_str().unwrap(), "-f", "null", "-"]);
        assert!(complaints.trim().is_empty(), "{complaints}");
    }
}

#[test]
fn webm_and_subtitles() {
    let dir = out("webm");
    std::fs::write(dir.join("s.srt"), "1\n00:00:00,500 --> 00:00:02,000\nسلام\n").unwrap();
    let with_text = dir.join("with subtitles.mkv");
    ffmpeg(&["-v", "error", "-i", clip("old_360p25.avi").to_str().unwrap(), "-i", dir.join("s.srt").to_str().unwrap(),
        "-map", "0", "-map", "1", "-t", "3", "-c", "copy", with_text.to_str().unwrap()]);
    let info = detect(&Job::quiet(), &with_text).unwrap();
    let warning = |id: &str| info.choices.iter().find(|c| c.id == id).unwrap().warning.clone();
    assert!(warning("mp4").is_none() && warning("avi").unwrap().contains("1 subtitle track cannot"));
    let (mp4, _) = convert(&with_text, "mp4", &dir, Options::default()).unwrap();
    assert_eq!(probe(&Job::quiet(), &mp4).unwrap().subtitles, ["mov_text"]);
    let (webm, _) = convert(&with_text, "webm", &dir, Options::default()).unwrap();
    let made = probe(&Job::quiet(), &webm).unwrap();
    assert_eq!((made.video.unwrap().codec.as_str(), made.audio.unwrap().codec.as_str()), ("vp9", "opus"));
}

#[test]
fn sound_formats() {
    let dir = out("sound");
    let video = clip("1080p30_h264.mp4");
    for (to, codec) in [("mp3", "mp3"), ("wav", "pcm_s16le"), ("flac", "flac"), ("m4a", "aac")] {
        let (file, _) = convert(&video, to, &dir, Options::default()).unwrap();
        let made = probe(&Job::quiet(), &file).unwrap();
        assert_eq!(made.audio.unwrap().codec, codec);
        assert!(made.video.is_none() && (made.duration - 12.0).abs() < 0.1, "{to} {}", made.duration);
    }
    let silent = detect(&Job::quiet(), &clip("no_audio.mp4")).unwrap();
    assert!(!silent.choices.iter().any(|c| c.id == "mp3"));
}

#[test]
fn pdf_tools() {
    let dir = out("pdf");
    let picture = badge(&dir);
    let many = CombineRequest { paths: vec![picture.clone(); 5], background: "#FFFFFF".into(), output_dir: Some(dir.clone()) };
    let five: PathBuf = combine(&Job::quiet(), &many).unwrap().files[0].clone().into();
    let (one, _) = convert(&picture, "pdf", &dir, Options::default()).unwrap();
    assert_eq!((page_count(&five).unwrap(), page_count(&one).unwrap()), (5, 1));

    let merge = CombineRequest { paths: vec![five.clone(), one.clone(), five.clone()], background: String::new(), output_dir: Some(dir.clone()) };
    let merged: PathBuf = combine(&Job::quiet(), &merge).unwrap().files[0].clone().into();
    assert_eq!(page_count(&merged).unwrap(), 11);

    let options = Options { pages: "1-3, 5".into(), ..Default::default() };
    let (folder, _) = convert(&merged, "split", &dir, options).unwrap();
    assert_eq!(names(&folder), ["page 005.pdf", "pages 001 to 003.pdf"]);
    assert_eq!(page_count(&folder.join("pages 001 to 003.pdf")).unwrap(), 3);
    assert!(convert(&merged, "split", &dir, Options { pages: "9-40".into(), ..Default::default() }).is_err());

    let (folder, _) = convert(&merged, "images", &dir, Options { dpi: 96.0, ..Default::default() }).unwrap();
    assert_eq!(names(&folder).len(), 11);
    let page = image::open(folder.join("page 001.png")).unwrap();
    println!("page image {:?}, center {:?}", page.dimensions(), page.get_pixel(200, 150));
    assert_eq!(page.dimensions(), (400, 300));
    assert!(page.get_pixel(200, 150)[2] > 200 && page.get_pixel(2, 2)[0] > 250);
}

#[test]
fn office_files_become_pdfs() {
    let dir = out("office");
    for (name, app) in [("report.docx", "word"), ("sheet.xlsx", "excel"), ("slides.pptx", "powerpoint")] {
        let source = clip(name);
        let before = std::fs::read(&source).unwrap();
        let started = std::time::Instant::now();
        let (file, _) = convert(&source, "pdf", &dir, Options::default()).unwrap_or_else(|e| panic!("{app}: {} {}", e.message, e.log));
        println!("{app}: {} pages in {:.1} s", page_count(&file).unwrap(), started.elapsed().as_secs_f64());
        assert!(std::fs::read(&source).unwrap() == before);
    }
    assert_eq!(names(&dir), ["report.pdf", "sheet.pdf", "slides.pdf"]);

    // Excel opens almost anything as text, so a damaged file is only a fair test for Word.
    let broken = dir.join("broken.docx");
    let whole = std::fs::read(clip("report.docx")).unwrap();
    std::fs::write(&broken, &whole[..whole.len() / 2]).unwrap();
    let failure = convert(&broken, "pdf", &dir, Options::default()).unwrap_err();
    println!("damaged file: {} | {}", failure.message, failure.log);
    assert_eq!(names(&dir).len(), 4, "leftovers in {:?}", names(&dir));
}

#[test]
fn a_recording_cut_off_by_a_crash_can_still_be_used() {
    let dir = out("crash");
    let broken = dir.join("cut off.mkv");
    // Written to a pipe, so the length in the header is never filled in, and the end is missing.
    let whole = dir.join("whole.bin");
    ffmpeg(&["-v", "error", "-i", clip("1080p30_h264.mp4").to_str().unwrap(), "-c", "copy", "-live", "1", "-f", "matroska", whole.to_str().unwrap()]);
    let data = std::fs::read(&whole).unwrap();
    std::fs::write(&broken, &data[..data.len() * 2 / 3]).unwrap();
    let media = probe(&Job::quiet(), &broken).unwrap();
    println!("cut off at {:.2} s of 12", media.duration);
    assert!(media.duration > 5.0 && media.duration < 11.0);
    let (file, _) = convert(&broken, "mp4", &dir, Options::default()).unwrap();
    let made = probe(&Job::quiet(), &file).unwrap();
    assert!((made.duration - media.duration).abs() < 0.2, "{} {}", made.duration, media.duration);
}
