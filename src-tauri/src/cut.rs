use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::convert::{sound_codec, SOUNDS};
use crate::extract::{self, Gif};
use crate::ffmpeg::{self, Encoder};
use crate::job::{need_space, publish, stem, Failure, Job, Result, Workspace};
use crate::picture;
use crate::probe::{probe, ratio, Frames, Media};
use crate::stitch::{self, Piece};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    Fast,
    Precise,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutRequest {
    pub path: PathBuf,
    pub segments: Vec<Segment>,
    pub mode: Mode,
    /// mp4, mkv, mov or gif
    pub format: String,
    #[serde(default)]
    pub gif: Gif,
    pub joined: bool,
    pub output_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Output {
    pub files: Vec<String>,
    pub notes: Vec<String>,
}

/// What an export will really do to one segment. The UI shows this before exporting.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub start: f64,
    pub end: f64,
    /// How far the start moves back in fast mode.
    pub shift: f64,
    /// Seconds of video that get re-encoded.
    pub encoded: f64,
    pub whole: bool,
    /// Why the whole segment is re-encoded.
    pub reason: Option<String>,
}

/// A segment on exact frame times: `end` is the time of the first frame that is left out.
fn on_frames(frames: &Frames, segment: Segment, frame: f64) -> Result<Segment> {
    let last = frames.times.last().map_or(0.0, |t| t + frame);
    let start = frames.snap(segment.start).ok_or_else(|| Failure::new("A segment starts after the video ends."))?;
    let end = frames.snap(segment.end).unwrap_or(last);
    if end <= start {
        return Err(Failure::new("A segment is empty. Move its start or end."));
    }
    Ok(Segment { start, end })
}

/// Why edge-only re-encoding is not possible, or None when it is.
fn whole_reason(media: &Media) -> Option<String> {
    let video = media.video.as_ref()?;
    if video.codec != "h264" {
        return Some(format!("{} cannot be cut at the edges only", video.codec.to_uppercase()));
    }
    if !matches!(video.pixel_format.as_str(), "yuv420p" | "yuvj420p") {
        return Some(format!("the pixel format {} cannot be cut at the edges only", video.pixel_format));
    }
    if video.variable_fps {
        return Some("the frame rate is variable".into());
    }
    if video.interlaced {
        return Some("the video is interlaced".into());
    }
    None
}

/// The part between the first and last keyframe inside a segment, which can be copied.
fn copyable(frames: &Frames, segment: Segment) -> Option<Segment> {
    let start = frames.key_at_or_after(segment.start)?;
    let end = frames.key_at_or_before(segment.end);
    (end > start + 1e-3).then_some(Segment { start, end })
}

pub fn plan(media: &Media, frames: &Frames, segments: &[Segment], mode: Mode) -> Vec<Plan> {
    let frame = media.video.as_ref().map_or(0.04, |v| 1.0 / v.fps.max(1.0));
    segments
        .iter()
        .map(|&wanted| {
            let exact = on_frames(frames, wanted, frame).unwrap_or(wanted);
            if mode == Mode::Fast {
                let start = frames.key_at_or_before(exact.start);
                return Plan { start, end: exact.end, shift: exact.start - start, encoded: 0.0, whole: false, reason: None };
            }
            let length = exact.end - exact.start;
            let reason = whole_reason(media);
            let middle = reason.is_none().then(|| copyable(frames, exact)).flatten();
            Plan {
                start: exact.start,
                end: exact.end,
                shift: 0.0,
                encoded: middle.map_or(length, |m| length - (m.end - m.start)),
                whole: middle.is_none(),
                reason: reason.or_else(|| middle.is_none().then(|| "a segment is too short to hold two keyframes".into())),
            }
        })
        .collect()
}

/// Every input costs memory and room on the command line. With more segments than this, the source is
/// opened once and read from the first segment to the last.
const SEPARATE_INPUTS: usize = 8;

const SOUND_OUTPUT: [&str; 6] = ["-map", "[sound]", "-c:a", "aac", "-b:a", "192k"];
const MP4_VIDEO: [&str; 6] = ["h264", "hevc", "av1", "vp9", "mpeg4", "mpeg2video"];
const MP4_AUDIO: [&str; 7] = ["aac", "mp3", "ac3", "eac3", "alac", "flac", "opus"];

pub fn run(job: &Job, request: &CutRequest) -> Result<Output> {
    if request.segments.is_empty() {
        return Err(Failure::new("Mark at least one segment first."));
    }
    let media = probe(job, &request.path)?;
    if media.video.is_none() {
        return Err(Failure::new("This file has no video to cut."));
    }
    job.progress(0.0, "Reading keyframes");
    let frames = Frames::read(job, &media)?;
    let frame = 1.0 / media.video.as_ref().unwrap().fps.max(1.0);
    let segments =
        request.segments.iter().map(|&s| on_frames(&frames, s, frame)).collect::<Result<Vec<_>>>()?;

    let dir = output_dir(&request.path, request.output_dir.as_deref());
    let seconds = segments.iter().map(|s| s.end - s.start).sum::<f64>();
    let share = seconds / media.duration.max(0.1);
    let sound_only = SOUNDS.contains(&request.format.as_str());
    let needed = if sound_only { seconds * 192_000.0 } else { media.size as f64 * share * if request.joined { 2.0 } else { 1.0 } };
    need_space(&dir, needed as u64)?;
    let work = Workspace::beside(&dir)?;
    let mut cut = Cut { media, frames, work, output: Output::default(), format: request.format.clone() };

    if request.format != "gif" && !sound_only {
        cut.note_losses(request.mode);
    }
    let name = stem(&request.path);
    let joined = request.joined && segments.len() > 1;
    let groups: Vec<Vec<Segment>> =
        if joined { vec![segments.clone()] } else { segments.iter().map(|&s| vec![s]).collect() };
    let mut finished = Vec::new();
    for (i, group) in groups.iter().enumerate() {
        let step = job.part(i as f64 / groups.len() as f64, (i + 1) as f64 / groups.len() as f64);
        let file = match request.mode {
            _ if request.format == "gif" => {
                let file = cut.work.file(&format!("picture-{i}.gif"));
                extract::gif(&step, &cut.work, &cut.media, group, &request.gif, &file)?;
                file
            }
            _ if sound_only => cut.sound(&step, i, group)?,
            Mode::Fast => cut.fast(&step, i, group)?,
            Mode::Precise => cut.precise(&step, i, group)?,
        };
        let suffix = if groups.len() == 1 { " cut".to_string() } else { format!(" cut {:02}", i + 1) };
        finished.push((file, format!("{name}{suffix}")));
    }
    job.check()?;
    // Publish only once everything is ready, so a cancel never leaves half a set behind.
    for (file, name) in finished {
        let ext = file.extension().unwrap_or_default().to_string_lossy().into_owned();
        let path = publish(&file, &dir, &name, &ext)?;
        cut.output.files.push(path.to_string_lossy().into_owned());
    }
    Ok(cut.output)
}

fn first_start(segments: &[Segment]) -> f64 {
    segments.iter().map(|s| s.start).fold(f64::MAX, f64::min)
}

pub fn output_dir(source: &Path, chosen: Option<&Path>) -> PathBuf {
    chosen.or_else(|| source.parent()).unwrap_or(Path::new(".")).to_path_buf()
}

struct Cut {
    media: Media,
    frames: Frames,
    work: Workspace,
    output: Output,
    format: String,
}

impl Cut {
    fn note(&mut self, text: String) {
        if !self.output.notes.contains(&text) {
            self.output.notes.push(text);
        }
    }

    /// Says what will be missing, because nobody checks for a second sound track until it is needed.
    fn note_losses(&mut self, mode: Mode) {
        if mode == Mode::Precise && self.media.sounds.len() > 1 {
            self.note(format!("Precise mode keeps the first of {} sound tracks. Fast mode keeps all of them.", self.media.sounds.len()));
        }
        if !self.media.subtitles.is_empty() && (mode == Mode::Precise || self.format != "mkv") {
            self.note("Subtitles were left out. Fast mode with MKV keeps them.".into());
        }
    }

    fn fps(&self) -> String {
        self.media.video.as_ref().unwrap().fps_ratio.clone()
    }

    /// MP4 and MOV cannot hold every codec. MKV can.
    fn copy_extension(&mut self) -> String {
        let codec = self.media.video.as_ref().unwrap().codec.clone();
        if self.format != "mkv" && !MP4_VIDEO.contains(&codec.as_str()) {
            self.note(format!("{} does not fit in {}, so this was saved as MKV.", codec.to_uppercase(), self.format.to_uppercase()));
            return "mkv".into();
        }
        self.format.clone()
    }

    fn copy_codecs(&self, ext: &str) -> Vec<OsString> {
        let mut list = args!["-map", "0:V:0", "-map", "0:a?"];
        if ext == "mkv" {
            list.extend(args!["-map", "0:s?"]);
        }
        list.extend(args!["-c", "copy"]);
        if ext != "mkv" {
            if self.media.sounds.iter().any(|codec| !MP4_AUDIO.contains(&codec.as_str())) {
                list.extend(args!["-c:a", "aac", "-b:a", "192k"]);
            }
            if self.media.video.as_ref().unwrap().codec == "hevc" {
                list.extend(args!["-tag:v", "hvc1"]);
            }
            list.extend(args!["-movflags", "+faststart"]);
        }
        list
    }

    fn fast(&mut self, job: &Job, index: usize, segments: &[Segment]) -> Result<PathBuf> {
        let ext = self.copy_extension();
        let mut parts = Vec::new();
        for (i, segment) in segments.iter().enumerate() {
            let start = self.frames.key_at_or_before(segment.start);
            let length = segment.end - start;
            let file = self.work.file(&format!("fast-{index}-{i}.{ext}"));
            // Aim just past the keyframe: rounding below it would land one keyframe too early.
            let mut list = args![
                "-y", "-ss", format!("{:.6}", start + 0.0005), "-i", self.media.path.clone(),
                "-t", format!("{length:.6}")
            ];
            list.extend(self.copy_codecs(&ext));
            list.push(file.clone().into());
            let share = (i as f64 / segments.len() as f64, (i + 1) as f64 / segments.len() as f64);
            ffmpeg::run(&job.part(share.0 * 0.8, share.1 * 0.8), &list, length, "Copying the stream")?;
            parts.push((file, length));
        }
        let file = if parts.len() == 1 {
            parts[0].0.clone()
        } else {
            let mut items = Vec::new();
            for (file, _) in &parts {
                items.push((file.as_path(), probe(job, file)?.duration));
            }
            let list = self.work.file(&format!("fast-{index}.txt"));
            fs::write(&list, stitch::concat_list(&items))?;
            let file = self.work.file(&format!("fast-{index}.{ext}"));
            let mut command = args!["-y", "-f", "concat", "-safe", "0", "-i", list, "-map", "0", "-c", "copy"];
            if ext != "mkv" {
                command.extend(args!["-movflags", "+faststart"]);
            }
            command.push(file.clone().into());
            ffmpeg::run(&job.part(0.8, 0.95), &command, parts.iter().map(|p| p.1).sum(), "Joining")?;
            file
        };
        let expected: f64 = parts.iter().map(|p| p.1).sum();
        let found = probe(job, &file)?.duration;
        if (found - expected).abs() > 0.6 * parts.len() as f64 {
            return Err(Failure::with_log(
                "The fast cut came out with a wrong length. Try Precise mode.",
                format!("expected {expected:.3}, found {found:.3}"),
            ));
        }
        stitch::decode_around(&job.part(0.95, 1.0), &file, &[0.0])
            .map_err(|e| if e.cancelled { e } else { Failure::with_log("The fast cut does not play cleanly. Try Precise mode.", e.log) })?;
        Ok(file)
    }

    fn precise(&mut self, job: &Job, index: usize, segments: &[Segment]) -> Result<PathBuf> {
        let output = self.work.file(&format!("precise-{index}.{}", self.format));
        let reason = match whole_reason(&self.media) {
            Some(reason) => reason,
            None => match self.smart(&job.part(0.0, 0.6), index, segments, &output) {
                Ok(()) => return Ok(output),
                Err(e) if e.cancelled => return Err(e),
                Err(e) => {
                    job.note(&format!("Edge cut rejected: {} {}", e.message, e.log));
                    "the edge-only result did not pass the check".into()
                }
            },
        };
        self.note(format!("The whole segment was re-encoded because {reason}."));
        self.whole(&job.part(0.0, 1.0), segments, &output)?;
        Ok(output)
    }

    /// Re-encodes the edges with x264 and copies everything between the keyframes.
    fn smart(&self, job: &Job, index: usize, segments: &[Segment], output: &Path) -> Result<()> {
        let fps = self.fps();
        let rate = ratio(&fps);
        let mut pieces = Vec::new();
        let mut joins = Vec::new();
        let mut frames = 0;
        for (i, &segment) in segments.iter().enumerate() {
            let step = job.part(i as f64 / segments.len() as f64 * 0.7, (i + 1) as f64 / segments.len() as f64 * 0.7);
            let spans = match copyable(&self.frames, segment) {
                Some(middle) => vec![
                    (Segment { start: segment.start, end: middle.start }, false),
                    (middle, true),
                    (Segment { start: middle.end, end: segment.end }, false),
                ],
                None => vec![(segment, false)],
            };
            for (n, (span, copy)) in spans.into_iter().enumerate() {
                let count = self.frames.count(span.start, span.end);
                if count == 0 {
                    continue;
                }
                let file = self.work.file(&format!("piece-{index}-{i}-{n}.ts"));
                self.piece(&step.part(n as f64 / 3.0, (n + 1) as f64 / 3.0), span, count, copy, &file)?;
                let found = stitch::count_frames(job, &file)?;
                if found != count {
                    return Err(Failure::with_log("A piece has a wrong number of frames.", format!("{count} expected, {found} found, {span:?}")));
                }
                if frames > 0 {
                    joins.push(frames as f64 / rate);
                }
                frames += count;
                pieces.push(Piece { file, frames: count });
            }
        }
        let rotation = self.media.video.as_ref().unwrap().rotation;
        stitch::join(&job.part(0.7, 0.9), &self.work, &pieces, &fps, rotation, self.exact_audio(1, segments)?, output)?;
        stitch::validate(&job.part(0.9, 1.0), output, frames, &fps, &joins)
    }

    fn piece(&self, job: &Job, span: Segment, count: usize, copy: bool, file: &Path) -> Result<()> {
        let video = self.media.video.as_ref().unwrap();
        let seek = if copy { span.start + 0.0005 } else { (span.start - 0.001).max(0.0) };
        let mut list = args!["-y"];
        if !copy {
            // Rotation stays as metadata here, because the copied middle keeps it that way.
            list.extend(args!["-noautorotate"]);
        }
        list.extend(args!["-ss", format!("{seek:.6}"), "-i", self.media.path.clone(), "-map", "0:V:0", "-an", "-sn", "-dn"]);
        if copy {
            list.extend(args!["-c:v", "copy", "-bsf:v", "h264_mp4toannexb"]);
        } else {
            list.extend(args![
                "-c:v", "libx264", "-preset", "veryfast", "-crf", "16", "-pix_fmt", video.pixel_format.clone(),
                "-fps_mode", "cfr", "-r", video.fps_ratio.clone(),
                // A second parameter set id keeps the edges apart from the copied middle.
                "-x264-params", "sps-id=1:bframes=2:b-pyramid=none:open-gop=0"
            ]);
        }
        list.extend(args!["-frames:v", count.to_string(), "-muxdelay", "0", "-muxpreload", "0", "-f", "mpegts", file]);
        ffmpeg::run(job, &list, span.end - span.start, if copy { "Copying the middle" } else { "Re-encoding the edges" })?;
        Ok(())
    }

    /// Sound cut to the exact sample and encoded once, so segments join without gaps.
    /// Returns the arguments for the inputs and for the output side.
    fn exact_audio(&self, first_input: usize, segments: &[Segment]) -> Result<Option<(Vec<OsString>, Vec<OsString>)>> {
        let Some((inputs, graph)) = self.sound_graph(first_input, segments) else { return Ok(None) };
        let mut list = self.graph_file("sound.txt", &graph)?;
        list.extend(SOUND_OUTPUT.iter().map(OsString::from));
        Ok(Some((inputs, list)))
    }

    /// The sound of the segments alone, cut to the sample.
    fn sound(&self, job: &Job, index: usize, segments: &[Segment]) -> Result<PathBuf> {
        let Some((inputs, graph)) = self.sound_graph(0, segments) else {
            return Err(Failure::new("This video has no sound to save."));
        };
        let file = self.work.file(&format!("sound-{index}.{}", self.format));
        let mut list = args!["-y"];
        list.extend(inputs);
        list.extend(self.graph_file("sound.txt", &graph)?);
        list.extend(args!["-map", "[sound]"]);
        list.extend(sound_codec(&self.format));
        list.push(file.clone().into());
        let seconds: f64 = segments.iter().map(|s| s.end - s.start).sum();
        ffmpeg::run(job, &list, seconds, "Saving the sound")?;
        let found = probe(job, &file)?.duration;
        if (found - seconds).abs() > 0.3 {
            return Err(Failure::with_log("The sound came out with a wrong length.", format!("expected {seconds:.3}, found {found:.3}")));
        }
        Ok(file)
    }

    fn sound_graph(&self, first_input: usize, segments: &[Segment]) -> Option<(Vec<OsString>, String)> {
        self.media.audio.as_ref()?;
        let mut inputs = Vec::new();
        let mut graph = String::new();
        if segments.len() > SEPARATE_INPUTS {
            let from = first_start(segments);
            inputs.extend(args!["-ss", format!("{from:.6}"), "-i", self.media.path.clone()]);
            graph.push_str(&format!("[{first_input}:a:0]aresample=48000:async=1:first_pts=0,apad,asplit={}", segments.len()));
            (0..segments.len()).for_each(|i| graph.push_str(&format!("[heard{i}]")));
            graph.push(';');
            for (i, s) in segments.iter().enumerate() {
                graph.push_str(&format!("[heard{i}]atrim=start={:.6}:end={:.6},asetpts=PTS-STARTPTS[s{i}];", s.start - from, s.end - from));
            }
        } else {
            for (i, s) in segments.iter().enumerate() {
                inputs.extend(args!["-ss", format!("{:.6}", s.start), "-t", format!("{:.6}", s.end - s.start), "-i", self.media.path.clone()]);
                graph.push_str(&format!(
                    "[{}:a:0]aresample=48000:async=1:first_pts=0,apad,atrim=end={:.6}[s{i}];",
                    first_input + i,
                    s.end - s.start
                ));
            }
        }
        (0..segments.len()).for_each(|i| graph.push_str(&format!("[s{i}]")));
        graph.push_str(&format!("concat=n={}:v=0:a=1[sound]", segments.len()));
        Some((inputs, graph))
    }

    /// A long graph does not fit on a Windows command line, so FFmpeg reads it from a file.
    fn graph_file(&self, name: &str, graph: &str) -> Result<Vec<OsString>> {
        let file = self.work.file(name);
        fs::write(&file, graph)?;
        Ok(args!["-/filter_complex", file])
    }

    fn whole(&mut self, job: &Job, segments: &[Segment], output: &Path) -> Result<()> {
        let encoder = ffmpeg::best_encoder();
        match self.whole_with(job, segments, output, encoder) {
            Err(e) if !e.cancelled && encoder != Encoder::Cpu => {
                job.note(&format!("{} failed: {}", encoder.label(), e.log));
                self.note(format!("{} failed on this clip, so the CPU was used.", encoder.label()));
                self.whole_with(job, segments, output, Encoder::Cpu)
            }
            other => other,
        }
    }

    fn whole_with(&self, job: &Job, segments: &[Segment], output: &Path, encoder: Encoder) -> Result<()> {
        let video = self.media.video.as_ref().unwrap();
        let mut list = args!["-y"];
        let mut graph = String::new();
        let mut filters = picture::clean(video);
        if video.sar != (1, 1) {
            filters.push(format!("scale={}:{}", video.width / 2 * 2, video.height / 2 * 2));
        }
        filters.push("scale=trunc(iw/2)*2:trunc(ih/2)*2,setsar=1".into());
        let inputs = if segments.len() > SEPARATE_INPUTS {
            let from = (first_start(segments) - 0.001).max(0.0);
            list.extend(args!["-ss", format!("{from:.6}"), "-i", self.media.path.clone()]);
            graph.push_str(&format!("[0:V:0]{}[clean];{}", filters.join(","), picture::keep("[clean]", segments, from, "[picture]")));
            1
        } else {
            for (i, s) in segments.iter().enumerate() {
                let length = s.end - s.start;
                list.extend(args!["-ss", format!("{:.6}", (s.start - 0.001).max(0.0)), "-i", self.media.path.clone()]);
                graph.push_str(&format!("[{i}:V:0]trim=end={:.6},{}[v{i}];", length, filters.join(",")));
            }
            (0..segments.len()).for_each(|i| graph.push_str(&format!("[v{i}]")));
            graph.push_str(&format!("concat=n={}:v=1:a=0[picture]", segments.len()));
            segments.len()
        };
        let sound = self.sound_graph(inputs, segments);
        if let Some((inputs, sound_graph)) = &sound {
            list.extend(inputs.iter().cloned());
            graph.push(';');
            graph.push_str(sound_graph);
        }
        list.extend(self.graph_file("whole.txt", &graph)?);
        list.extend(args!["-map", "[picture]"]);
        if sound.is_some() {
            list.extend(SOUND_OUTPUT.iter().map(OsString::from));
        }
        list.extend(encoder.h264(21, (video.fps * 2.0).max(10.0) as u32));
        if video.variable_fps {
            // Quick Sync writes broken decode times for B-frames when the rate varies.
            list.extend(args!["-fps_mode", "vfr", "-bf", "0"]);
        } else {
            list.extend(args!["-fps_mode", "cfr", "-r", video.fps_ratio.clone()]);
        }
        if output.extension().is_some_and(|e| e != "mkv") {
            list.extend(args!["-movflags", "+faststart"]);
        }
        list.push(output.into());
        let seconds: f64 = segments.iter().map(|s| s.end - s.start).sum();
        ffmpeg::run(&job.part(0.0, 0.95), &list, seconds, &format!("Re-encoding with {}", encoder.label()))?;

        let frames: usize = segments.iter().map(|s| self.frames.count(s.start, s.end)).sum();
        let found = stitch::count_frames(job, output)?;
        if found != frames {
            return Err(Failure::with_log("The result has a wrong number of frames.", format!("expected {frames}, found {found}")));
        }
        stitch::decode_around(&job.part(0.95, 1.0), output, &[0.0, seconds - 0.7])
    }
}
