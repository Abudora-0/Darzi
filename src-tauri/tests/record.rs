//! These record the real screen for a few seconds. Run them with `cargo test --test record -- --test-threads=1`.
mod common;

use std::sync::{Arc, Mutex, mpsc};
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::*;
use darzi_lib::capture::{self, Grab, Source};
use darzi_lib::job::Job;
use darzi_lib::probe::probe;
use darzi_lib::record::{Event, Phase, Recorder, Saved, Setup, test_speed};
use darzi_lib::settings::RecordSettings;

#[test]
fn recorded_colors_are_those_of_the_screen() {
    let dir = out("record-colors");
    let screen = Grab { filter: "color=0xC86432:s=1280x720:r=30:d=1".into(), width: 1280, height: 720 };
    // The stand-in for the screen is not on the graphics card.
    let filter = capture::filter(&screen, Some((1920, 1080)), "nv12").into_string().unwrap().replace("hwdownload,", "");
    let file = dir.join("colors.mp4");
    ffmpeg(&["-y", "-filter_complex", &filter, "-map", "[v]", "-c:v", "libx264", file.to_str().unwrap()]);
    assert_eq!(probe(&Job::quiet(), &file).unwrap().video.unwrap().color_space, "bt709");
    let (pixel, _) = ffmpeg(&["-v", "error", "-i", file.to_str().unwrap(), "-frames:v", "1", "-vf", "scale=in_color_matrix=bt709,crop=1:1,format=rgb24", "-f", "rawvideo", "-"]);
    println!("recorded {pixel:?}, screen [200, 100, 50]");
    assert!(pixel.iter().zip([200, 100, 50]).all(|(a, b)| a.abs_diff(b) < 6));
}

/// Test programs are not DPI aware by default, and would see a smaller screen than the app does.
fn real_pixels() {
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

fn setup(name: &str, source: Source, change: impl FnOnce(&mut RecordSettings)) -> Setup {
    real_pixels();
    let mut settings = RecordSettings::default();
    change(&mut settings);
    Setup { source, settings, dir: out(name) }
}

fn main_display() -> Source {
    Source::Display { id: String::new() }
}

fn recorder() -> (Arc<Recorder>, mpsc::Receiver<Saved>) {
    let (send, saved) = mpsc::channel();
    let send = Mutex::new(send);
    let recorder = Recorder::new(move |event| {
        if let Event::Saved(result) = event {
            let _ = send.lock().unwrap().send(result);
        }
    });
    (recorder, saved)
}

fn finished(saved: &mpsc::Receiver<Saved>) -> Saved {
    let result = saved.recv_timeout(Duration::from_secs(20)).expect("no result");
    if let Some(failure) = &result.failure {
        panic!("{}\n{}", failure.message, failure.log);
    }
    println!("notes: {:?}", result.notes);
    result
}

#[test]
fn records_the_screen_with_sound_and_markers() {
    let (recorder, saved) = recorder();
    let setup = setup("record", main_display(), |_| {});
    recorder.start(setup.clone());
    assert_eq!(recorder.status().phase, Phase::Recording);
    sleep(Duration::from_secs(2));
    recorder.mark();
    sleep(Duration::from_secs(3));
    recorder.stop();
    let file = finished(&saved).file.unwrap();
    let media = probe(&Job::quiet(), &file).unwrap();
    let video = media.video.unwrap();
    println!("{:.2} s, {}x{} at {} fps, sound {:?}", media.duration, video.width, video.height, video.fps, media.audio);
    assert!((media.duration - 5.0).abs() < 0.6, "{}", media.duration);
    assert_eq!((video.fps.round(), video.codec.as_str()), (30.0, "h264"));
    assert_eq!(video.color_space, "bt709");
    assert!(media.audio.is_some());
    let (_, chapters) = ffmpeg(&["-i", file.to_str().unwrap()]);
    assert!(chapters.contains("Marker 1"), "{chapters}");
    assert_eq!(names(&setup.dir).len(), 1, "{:?}", names(&setup.dir));
}

#[test]
fn replay_keeps_only_the_last_moments_and_survives_a_recording() {
    let (recorder, saved) = recorder();
    let region = Source::Region { display: String::new(), x: 100, y: 50, width: 641, height: 361 };
    let setup = setup("replay", region, |s| s.system_sound = false);
    recorder.set_replay(true, setup.clone());
    sleep(Duration::from_secs(5));
    recorder.save_replay();
    let first = probe(&Job::quiet(), &finished(&saved).file.unwrap()).unwrap();
    let video = first.video.unwrap();
    println!("replay {:.2} s, {}x{}", first.duration, video.width, video.height);
    assert!(first.duration > 3.8 && first.duration < 5.6, "{}", first.duration);
    assert_eq!((video.width, video.height), (640, 360));

    recorder.start(setup.clone());
    sleep(Duration::from_secs(3));
    recorder.save_replay();
    let during = probe(&Job::quiet(), &finished(&saved).file.unwrap()).unwrap();
    recorder.stop();
    let recording = probe(&Job::quiet(), &finished(&saved).file.unwrap()).unwrap();
    println!("replay while recording {:.2} s, recording {:.2} s", during.duration, recording.duration);
    assert!(during.duration > 1.8 && recording.duration >= during.duration);
    assert!(recorder.status().replay, "replay goes on after a recording");
    recorder.shut_down();
    let left = names(&setup.dir);
    assert!(left.len() == 3 && left.iter().all(|n| n.ends_with(".mp4")), "{left:?}");
}

#[test]
fn replay_length_can_be_chosen() {
    let (recorder, saved) = recorder();
    let region = Source::Region { display: String::new(), x: 100, y: 50, width: 320, height: 180 };
    let setup = setup("replay-length", region, |s| {
        s.system_sound = false;
        s.replay_seconds = 10;
    });
    recorder.set_replay(true, setup.clone());
    sleep(Duration::from_secs(17));
    recorder.save_replay();
    let length = probe(&Job::quiet(), &finished(&saved).file.unwrap()).unwrap().duration;
    println!("10 s replay after 17 s: {length:.2} s");
    assert!(length > 9.5 && length < 12.6, "{length}");
    recorder.shut_down();
    assert_eq!(names(&setup.dir).len(), 1, "{:?}", names(&setup.dir));
}

/// A plain window that never repaints, like a paused video or a document.
fn still_window() -> Source {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DispatchMessageW, GetMessageW, MSG, WINDOW_EX_STYLE, WS_CAPTION, WS_VISIBLE,
    };
    use windows::core::w;
    let (send, id) = mpsc::channel();
    // The window lives as long as its thread, which is until the tests end.
    std::thread::spawn(move || unsafe {
        let style = WS_CAPTION | WS_VISIBLE;
        let window = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("Darzi still window"), style, 80, 80, 640, 400, None, None, None, None);
        send.send(window.unwrap().0 as isize).unwrap();
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    });
    let id = id.recv_timeout(Duration::from_secs(5)).unwrap();
    sleep(Duration::from_secs(1));
    Source::Window { id: id as _, title: "Darzi still window".into() }
}

#[test]
fn a_window_that_stands_still_is_recorded_in_full() {
    real_pixels();
    let (recorder, saved) = recorder();
    recorder.start(setup("record-still", still_window(), |_| {}));
    sleep(Duration::from_secs(4));
    let stopping = Instant::now();
    recorder.stop();
    let stopping = stopping.elapsed().as_secs_f64();
    let media = probe(&Job::quiet(), &finished(&saved).file.unwrap()).unwrap();
    println!("{:.2} s, stopped in {stopping:.1} s", media.duration);
    assert!((media.duration - 4.0).abs() < 0.6, "{}", media.duration);
    assert_eq!(media.video.unwrap().fps.round(), 30.0);
    assert!(stopping < 6.0, "FFmpeg had to be killed");
}

#[test]
fn replay_works_for_a_window_that_stands_still() {
    real_pixels();
    let (recorder, saved) = recorder();
    recorder.set_replay(true, setup("replay-still", still_window(), |s| s.system_sound = false));
    sleep(Duration::from_secs(5));
    recorder.save_replay();
    let result = finished(&saved);
    recorder.shut_down();
    let length = probe(&Job::quiet(), &result.file.unwrap()).unwrap().duration;
    println!("replay {length:.2} s");
    assert!(length > 3.8 && length < 5.6, "{length}");
}

#[test]
fn wrong_sources_give_a_clear_message() {
    let (recorder, saved) = recorder();
    let gone = Source::Window { id: 1, title: "Old game".into() };
    recorder.start(setup("record-gone", gone, |_| {}));
    let failure = saved.recv_timeout(Duration::from_secs(5)).unwrap().failure.unwrap();
    assert!(failure.message.contains("Old game"), "{}", failure.message);
    assert_eq!(recorder.status().phase, Phase::Idle);
}

#[test]
fn speed_test_measures_this_pc() {
    let tested = test_speed(setup("record-speed", main_display(), |_| {})).unwrap();
    println!("60 fps test: {:.1} fps, smooth {}", tested.fps, tested.smooth);
    assert!(tested.fps > 10.0 && tested.fps < 66.0);
}
