#![allow(dead_code)]
use std::path::{Path, PathBuf};
use std::process::Command;

use darzi_lib::ffmpeg::tool;

pub fn clip(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdata").join(name);
    assert!(path.exists(), "run `npm run testdata` first: {name} is missing");
    path.canonicalize().unwrap().to_string_lossy().trim_start_matches(r"\\?\").into()
}

/// A fresh output folder per test.
pub fn out(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-output").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

pub fn ffmpeg(args: &[&str]) -> (Vec<u8>, String) {
    let out = Command::new(tool("ffmpeg")).args(["-hide_banner", "-nostdin"]).args(args).output().unwrap();
    (out.stdout, String::from_utf8_lossy(&out.stderr).into_owned())
}

/// Small gray copies of frames, to compare content without caring about re-encode noise.
/// All are read as BT.709, as a player does with HD, whether the file names its color matrix or not.
pub fn gray_frames(file: &Path, from: f64, count: usize) -> Vec<Vec<u8>> {
    small_gray(file, from, count, "setparams=colorspace=bt709,")
}

/// The same for what a screen shows, which has no colors outside RGB. This also reads pictures.
pub fn shown_frames(file: &Path, from: f64, count: usize) -> Vec<Vec<u8>> {
    let picture = file.extension().is_some_and(|e| e == "png");
    small_gray(file, from, count, if picture { "" } else { "setparams=colorspace=bt709,scale=iw:ih,format=rgb24," })
}

fn small_gray(file: &Path, from: f64, count: usize, first: &str) -> Vec<Vec<u8>> {
    let filters = format!("{first}scale=160:90:out_color_matrix=bt709,format=gray");
    let (data, _) = ffmpeg(&[
        "-v", "error", "-ss", &format!("{:.6}", (from - 0.001).max(0.0)), "-i", file.to_str().unwrap(), "-map", "0:v:0",
        "-frames:v", &count.to_string(), "-vf", &filters, "-fps_mode", "passthrough", "-f", "rawvideo", "-",
    ]);
    data.chunks(160 * 90).map(<[u8]>::to_vec).collect()
}

pub fn difference(a: &[u8], b: &[u8]) -> f64 {
    a.iter().zip(b).map(|(x, y)| f64::from(x.abs_diff(*y))).sum::<f64>() / a.len() as f64
}

/// Start times of white flashes, from the average brightness of every frame.
pub fn flashes(file: &Path, fps: f64) -> Vec<f64> {
    let (data, _) = ffmpeg(&[
        "-v", "error", "-i", file.to_str().unwrap(), "-map", "0:v:0", "-vf",
        "crop=iw/5:ih/5,scale=8:8,format=gray", "-f", "rawvideo", "-",
    ]);
    starts(data.chunks(64).map(|f| f.iter().map(|&p| f64::from(p)).sum::<f64>() / 64.0 > 225.0), fps)
}

/// Start times of beeps, from 5 ms blocks of samples.
pub fn beeps(file: &Path) -> Vec<f64> {
    let (data, _) = ffmpeg(&[
        "-v", "error", "-i", file.to_str().unwrap(), "-map", "0:a:0", "-ac", "1", "-ar", "8000", "-f", "s16le", "-",
    ]);
    let blocks = data.chunks(80).map(|b| b.chunks_exact(2).any(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs() > 3000));
    starts(blocks, 200.0)
}

fn starts(states: impl Iterator<Item = bool>, per_second: f64) -> Vec<f64> {
    let mut previous = false;
    let mut found = Vec::new();
    for (i, on) in states.enumerate() {
        if on && !previous {
            found.push(i as f64 / per_second);
        }
        previous = on;
    }
    found
}
