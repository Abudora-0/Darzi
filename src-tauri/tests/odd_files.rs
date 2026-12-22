//! Files that are fine for a player but broke one step or another.

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};

use common::*;
use darzi_lib::convert::{combine, detect, run, CombineRequest, ConvertRequest, Kind, Options};
use darzi_lib::cut::{self, plan, CutRequest, Mode, Segment};
use darzi_lib::job::{Job, Result};
use darzi_lib::pdf::page_count;
use darzi_lib::preview::playable;
use darzi_lib::probe::{probe, Frames};
use lopdf::{Document, EncryptionState, EncryptionVersion, Permissions};

fn convert(path: &Path, to: &str, dir: &Path) -> Result<(PathBuf, Vec<String>)> {
    let request = ConvertRequest { path: path.into(), to: to.into(), options: Options::default(), output_dir: Some(dir.into()) };
    run(&Job::quiet(), &request).map(|o| (o.files[0].clone().into(), o.notes))
}

fn make(dir: &Path, name: &str, args: &[&str]) -> PathBuf {
    let file = dir.join(name);
    let (_, log) = ffmpeg(&[&["-v", "error", "-y"], args, &[file.to_str().unwrap()]].concat());
    assert!(file.exists(), "{log}");
    file
}

const PICTURE: [&str; 4] = ["-f", "lavfi", "-i", "testsrc2=s=320x180:r=30:d=12"];

#[test]
fn sound_that_ends_early_or_starts_late_still_converts() {
    let dir = out("odd-sound");
    let tone = ["-f", "lavfi", "-i", "sine=d=4"];
    let early = make(&dir, "early.mp4", &[&PICTURE[..], &tone, &["-preset", "ultrafast"]].concat());
    let late = make(&dir, "late.mkv", &[&PICTURE[..], &["-itsoffset", "6"], &tone, &["-preset", "ultrafast"]].concat());
    for file in [&early, &late] {
        for to in ["mp3", "wav", "m4a"] {
            let made = convert(file, to, &dir).unwrap_or_else(|e| panic!("{file:?} to {to}: {} {}", e.message, e.log)).0;
            let length = probe(&Job::quiet(), &made).unwrap().duration;
            assert!((length - 4.0).abs() < 0.3, "{file:?} to {to}: {length}");
        }
    }
}

#[test]
fn a_clock_rate_is_not_a_frame_rate() {
    let dir = out("odd-rate");
    let phone = make(&dir, "phone.mp4", &[&PICTURE[..], &[
        "-vf", "settb=1/90000,setpts='N*3000+floor(random(1)*2000)'", "-fps_mode", "vfr", "-enc_time_base", "1:90000",
        "-video_track_timescale", "90000", "-preset", "ultrafast", "-bf", "0",
    ]].concat());
    let video = probe(&Job::quiet(), &phone).unwrap().video.unwrap();
    println!("{} fps as {}, variable {}", video.fps, video.fps_ratio, video.variable_fps);
    assert!(video.variable_fps && video.fps == 30.0 && video.fps_ratio == "30");
}

#[test]
fn vp8_gets_a_preview() {
    let dir = out("odd-preview");
    let clip = make(&dir, "old web.mkv", &[&PICTURE[..], &["-t", "3", "-c:v", "libvpx", "-deadline", "realtime"]].concat());
    let media = probe(&Job::quiet(), &clip).unwrap();
    for encode in [false, true] {
        let file = playable(&Job::quiet(), &dir.join("cache"), &media, encode).unwrap();
        let made = probe(&Job::quiet(), &file).unwrap();
        assert!((made.duration - 3.0).abs() < 0.2, "{}", made.duration);
        println!("encode {encode}: {}", made.video.unwrap().codec);
    }
    assert!(names(&dir.join("cache")).iter().all(|n| n.ends_with(".mp4")));
}

/// Stored entries without checksums: enough for a reader of names.
fn zip(path: &Path, entries: &[(&str, &[u8])]) {
    let (mut data, mut list) = (Vec::new(), Vec::new());
    for (name, content) in entries {
        let (at, size) = (data.len() as u32, (content.len() as u32).to_le_bytes());
        let sizes = [&[0; 4][..], &size, &size, &(name.len() as u16).to_le_bytes(), &[0, 0]].concat();
        data.write_all(&[b"PK\x03\x04", &[20, 0, 0, 0, 0, 0, 0, 0, 0, 0][..], &sizes, name.as_bytes(), content].concat()).unwrap();
        list.write_all(&[b"PK\x01\x02", &[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0][..], &sizes, &[0; 10], &at.to_le_bytes(), name.as_bytes()].concat()).unwrap();
    }
    let count = (entries.len() as u16).to_le_bytes();
    let end = [b"PK\x05\x06", &[0; 4][..], &count, &count, &(list.len() as u32).to_le_bytes(), &(data.len() as u32).to_le_bytes(), &[0, 0]].concat();
    std::fs::write(path, [data, list, end].concat()).unwrap();
}

#[test]
fn office_files_are_told_apart_by_their_own_parts() {
    let dir = out("odd-office");
    let kind = |name: &str| detect(&Job::quiet(), &dir.join(name)).unwrap().kind;
    zip(&dir.join("deck.pptx"), &[("ppt/embeddings/table.xlsx", b"PK\x03\x04 xl/workbook.xml PK\x01\x02"), ("ppt/presentation.xml", b"")]);
    zip(&dir.join("photos.zip"), &[("notes about word/document.txt", b"xl/workbook")]);
    assert_eq!((kind("deck.pptx"), kind("photos.zip")), (Kind::Powerpoint, Kind::Unknown));
    for (name, expected) in [("report.docx", Kind::Word), ("sheet.xlsx", Kind::Excel), ("slides.pptx", Kind::Powerpoint)] {
        assert_eq!(detect(&Job::quiet(), &clip(name)).unwrap().kind, expected);
    }
}

fn lock(source: &Path, target: &Path, user_password: &str) {
    let mut document = Document::load(source).unwrap();
    let id = lopdf::Object::string_literal("0123456789abcdef");
    document.trailer.set("ID", vec![id.clone(), id]);
    let version = EncryptionVersion::V2 { document: &document, owner_password: "owner", user_password, key_length: 128, permissions: Permissions::PRINTABLE };
    let state = EncryptionState::try_from(version).unwrap();
    document.encrypt(&state).unwrap();
    document.save(target).unwrap();
}

#[test]
fn protected_pdfs_say_what_is_possible() {
    let dir = out("odd-pdf");
    let picture = make(&dir, "photo.jpg", &["-f", "lavfi", "-i", "testsrc2=s=300x200", "-frames:v", "1"]);
    let plain = convert(&picture, "pdf", &dir).unwrap().0;
    let (guarded, locked) = (dir.join("guarded.pdf"), dir.join("locked.pdf"));
    lock(&plain, &guarded, "");
    lock(&plain, &locked, "secret");

    assert_eq!(page_count(&guarded).unwrap(), 1);
    let folder = convert(&guarded, "images", &dir).unwrap().0;
    assert_eq!(names(&folder), ["page 001.png"]);
    let refused = convert(&guarded, "split", &dir).unwrap_err().message;
    let closed = detect(&Job::quiet(), &locked).unwrap_err().message;
    println!("{refused}\n{closed}");
    assert!(refused.contains("protected against changes") && closed.contains("password"));
}

#[test]
fn a_jpg_goes_into_a_pdf_untouched() {
    let dir = out("odd-jpg");
    let color = make(&dir, "color.jpg", &["-f", "lavfi", "-i", "testsrc2=s=300x200", "-frames:v", "1"]);
    let gray = dir.join("gray.jpg");
    image::open(&color).unwrap().to_luma8().save(&gray).unwrap();
    let request = CombineRequest { paths: vec![color.clone(), gray.clone()], background: "#FFFFFF".into(), output_dir: Some(dir.clone()) };
    let made: PathBuf = combine(&Job::quiet(), &request).unwrap().files[0].clone().into();
    let pdf = std::fs::read(&made).unwrap();
    for picture in [&color, &gray] {
        let bytes = std::fs::read(picture).unwrap();
        assert!(pdf.windows(bytes.len()).any(|w| w == bytes), "{picture:?} was changed");
    }
    let folder = convert(&made, "images", &dir).unwrap().0;
    let pages: Vec<_> = ["page 001.png", "page 002.png"].iter().map(|n| image::open(folder.join(n)).unwrap().to_rgb8()).collect();
    let colorful = |page: &image::RgbImage| page.pixels().filter(|p| p[0].abs_diff(p[2]) > 60).count();
    assert!(colorful(&pages[0]) > 1000 && colorful(&pages[1]) == 0);
}

#[test]
fn small_mp4_is_smaller_and_plays() {
    let dir = out("odd-small");
    let source = clip("4k60_hevc.mkv");
    let (file, notes) = convert(&source, "small", &dir).unwrap();
    let (a, b) = (probe(&Job::quiet(), &source).unwrap(), probe(&Job::quiet(), &file).unwrap());
    let video = b.video.unwrap();
    println!("{} to {} bytes, {}x{} {} {notes:?}", a.size, b.size, video.width, video.height, video.codec);
    assert_eq!((video.width, video.height, video.codec.as_str()), (1920, 1080, "h264"));
    assert!(notes.is_empty() == (b.size < a.size) && (a.duration - b.duration).abs() < 0.2);
    assert_eq!(names(&dir), ["4k60_hevc small.mp4"]);
}

#[test]
fn a_second_sound_track_is_never_lost_in_silence() {
    let dir = out("odd-tracks");
    let source = make(&dir, "two tracks.mkv", &[&PICTURE[..], &["-f", "lavfi", "-i", "sine=d=12", "-map", "0:v", "-map", "1:a", "-map", "1:a",
        "-c:a:0", "aac", "-c:a:1", "pcm_s16le", "-preset", "ultrafast", "-g", "60"]].concat());
    let request = |mode| CutRequest { path: source.clone(), segments: vec![Segment { start: 2.0, end: 7.0 }], mode, format: "mp4".into(), gif: Default::default(), joined: false, output_dir: Some(dir.clone()) };
    let fast = cut::run(&Job::quiet(), &request(Mode::Fast)).unwrap();
    assert_eq!(probe(&Job::quiet(), Path::new(&fast.files[0])).unwrap().sounds, ["aac", "aac"]);
    let precise = cut::run(&Job::quiet(), &request(Mode::Precise)).unwrap();
    println!("{:?}", precise.notes);
    assert!(precise.notes.iter().any(|n| n.contains("first of 2 sound tracks")));
}

#[test]
fn a_plan_gives_the_true_reason() {
    let path = clip("vfr.mp4");
    let media = probe(&Job::quiet(), &path).unwrap();
    let frames = Frames::read(&Job::quiet(), &media).unwrap();
    let planned = &plan(&media, &frames, &[Segment { start: 1.0, end: 4.0 }], Mode::Precise)[0];
    assert!(planned.whole && planned.reason.as_deref() == Some("the frame rate is variable"), "{planned:?}");
}
