use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cut::Output;
use crate::ffmpeg::{self, Encoder};
use crate::job::{need_space, publish, safe_name, Failure, Job, Result, Workspace};
use crate::picture::{self, Fit};
use crate::probe::{probe, ratio, still_input, Frames, Media};
use crate::stitch::{self, Piece};

/// What happens where two clips meet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Between {
    #[default]
    Cut,
    /// Out to black and back.
    Black,
    Dissolve,
}

/// Seconds that two clips share in a dissolve, or that each side needs to fade.
const BLEND: f64 = 0.6;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub width: u32,
    pub height: u32,
    /// A rate FFmpeg understands, such as "30" or "30000/1001".
    pub fps: String,
    pub fit: Fit,
    #[serde(default)]
    pub between: Between,
}

/// A song under the whole video. It starts over when it is too short.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Music {
    pub path: PathBuf,
    /// Percent of its own loudness.
    pub volume: f64,
    /// What is left of the sound of the clips, in percent.
    pub clips: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinRequest {
    pub paths: Vec<PathBuf>,
    /// How long a photo stays on screen.
    #[serde(default = "photo_seconds")]
    pub photo_seconds: f64,
    #[serde(default)]
    pub music: Option<Music>,
    pub target: Target,
    /// mp4, mkv or mov
    pub format: String,
    pub name: String,
    pub output_dir: Option<PathBuf>,
}

fn photo_seconds() -> f64 {
    4.0
}

/// Decision for one clip, shown in the list before the job starts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub copy: bool,
    pub differs: Vec<String>,
    /// Things handled on the way, such as silence for a clip with no sound.
    pub handled: Vec<String>,
    pub upscaled: bool,
}

pub fn judge(media: &Media, target: &Target) -> Verdict {
    let mut verdict = Verdict { copy: false, differs: Vec::new(), handled: Vec::new(), upscaled: false };
    let Some(video) = &media.video else {
        verdict.differs.push("no video".into());
        return verdict;
    };
    let differs = &mut verdict.differs;
    let (clip, wanted) = (
        f64::from(video.width) / f64::from(video.height.max(1)),
        f64::from(target.width) / f64::from(target.height.max(1)),
    );
    if media.still {
        differs.push("photo".into());
    }
    if (clip - wanted).abs() / wanted > 0.01 {
        differs.push("shape".into());
    } else if (video.width, video.height) != (target.width, target.height) {
        differs.push("size".into());
    }
    if target.between != Between::Cut {
        differs.push("transition".into());
    }
    // A photo has neither a rate nor a video codec.
    if !media.still {
        if video.variable_fps {
            differs.push("variable rate".into());
        } else if (video.fps - ratio(&target.fps)).abs() > 0.005 {
            differs.push("rate".into());
        }
        if video.codec != "h264" {
            differs.push("codec".into());
        }
        if video.hdr {
            differs.push("HDR color".into());
        } else if video.pixel_format != "yuv420p" {
            differs.push("pixel format".into());
        }
    }
    if video.sar != (1, 1) {
        differs.push("pixel shape".into());
    }
    if video.rotation != 0 {
        differs.push("rotation".into());
    }
    if video.interlaced {
        differs.push("interlaced".into());
    }
    verdict.copy = verdict.differs.is_empty();
    if media.audio.is_none() {
        verdict.handled.push("silence added".into());
    }
    if video.rotation != 0 {
        verdict.handled.push("turned upright".into());
    }
    let (w, _) = picture::scaled(video, target.width, target.height, target.fit == Fit::Crop);
    verdict.upscaled = f64::from(w) > f64::from(video.width) * 1.25;
    verdict
}

struct Clip {
    media: Media,
    copy: bool,
}

pub fn run(job: &Job, request: &JoinRequest) -> Result<Output> {
    if request.paths.len() < 2 {
        return Err(Failure::new("Add at least two clips to join."));
    }
    let target = &request.target;
    if target.width < 16 || target.height < 16 || target.width % 2 != 0 || target.height % 2 != 0 {
        return Err(Failure::new("The target width and height must be even numbers of at least 16."));
    }
    if !(1.0..=240.0).contains(&ratio(&target.fps)) {
        return Err(Failure::new("The target frame rate must be between 1 and 240."));
    }
    job.progress(0.0, "Reading the clips");
    let mut clips = Vec::new();
    for path in &request.paths {
        let mut media = probe(job, path)?;
        if media.video.is_none() {
            return Err(Failure::new(format!("{} has no video.", media.name)));
        }
        if media.still {
            media.duration = request.photo_seconds.clamp(0.5, 60.0);
        }
        let copy = judge(&media, target).copy;
        clips.push(Clip { media, copy });
    }
    if let Some(music) = &request.music {
        if probe(job, &music.path)?.audio.is_none() {
            return Err(Failure::new("The music file has no sound in it."));
        }
    }

    let dir = crate::cut::output_dir(&request.paths[0], request.output_dir.as_deref());
    // Pieces, PCM sound and the final file exist at the same time.
    let seconds: f64 = clips.iter().map(|c| c.media.duration).sum();
    let megabits = f64::from(target.width * target.height) * ratio(&target.fps) * 0.12 / 1e6;
    let copied: u64 = clips.iter().filter(|c| c.copy).map(|c| c.media.size).sum();
    need_space(&dir, (seconds * (megabits * 1e6 / 8.0 * 2.0 + 192_000.0 * 2.0)) as u64 + copied * 2)?;
    let work = Workspace::beside(&dir)?;
    let output = work.file(&format!("joined.{}", request.format));
    let mut notes = Vec::new();

    let mixed = clips.iter().any(|c| c.copy);
    let mut attempt = Attempt { job, work: &work, clips: &clips, target, music: request.music.as_ref(), normalize_all: false, encoder: ffmpeg::best_encoder(), notes: &mut notes };
    match attempt.make(&output) {
        Err(e) if !e.cancelled && mixed => {
            job.note(&format!("Copy join rejected: {} {}", e.message, e.log));
            attempt.notes.push("Copying some clips did not pass the check, so every clip was normalized.".into());
            attempt.normalize_all = true;
            attempt.make(&output)?;
        }
        other => other?,
    }
    job.check()?;
    let name = Some(safe_name(&request.name)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Joined video".into());
    let path = publish(&output, &dir, &name, &request.format)?;
    notes.dedup();
    Ok(Output { files: vec![path.to_string_lossy().into_owned()], notes })
}

/// A stretch of the result. Frames count from the start of the clip, at the target rate.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stretch {
    Clip { clip: usize, from: usize, count: usize },
    /// The end of one clip melting into the start of the next.
    Mix { clip: usize, from: usize, count: usize },
}

impl Stretch {
    fn count(self) -> usize {
        match self {
            Self::Clip { count, .. } | Self::Mix { count, .. } => count,
        }
    }
}

/// Divides clips of these lengths into plain stretches and dissolves of `blend` frames.
fn stretches(counts: &[usize], blend: usize) -> Vec<Stretch> {
    let last = counts.len() - 1;
    let mut list = Vec::new();
    for (clip, &count) in counts.iter().enumerate() {
        let from = if clip > 0 { blend } else { 0 };
        let end = if clip < last { count - blend } else { count };
        list.push(Stretch::Clip { clip, from, count: end - from });
        if clip < last && blend > 0 {
            list.push(Stretch::Mix { clip, from: end, count: blend });
        }
    }
    list
}

struct Attempt<'a> {
    job: &'a Job,
    work: &'a Workspace,
    clips: &'a [Clip],
    target: &'a Target,
    music: Option<&'a Music>,
    normalize_all: bool,
    encoder: Encoder,
    notes: &'a mut Vec<String>,
}

impl Attempt<'_> {
    fn make(&mut self, output: &Path) -> Result<()> {
        let (job, target) = (self.job, self.target);
        let rate = ratio(&target.fps);
        let copied = |clip: &Clip| clip.copy && !self.normalize_all;
        let mut counts = Vec::new();
        for clip in self.clips {
            counts.push(if copied(clip) {
                Frames::read(job, &clip.media)?.times.len()
            } else {
                ((clip.media.duration * rate).round() as usize).max(1)
            });
        }
        let shortest = counts.iter().min().copied().unwrap_or(1);
        let blend = if target.between == Between::Dissolve { ((BLEND * rate).round() as usize).min(shortest / 3) } else { 0 };
        let plan = stretches(&counts, blend);

        // Weight progress by work: decoding cost follows source pixels, copies are nearly free.
        let cost = |clip: &Clip, count: usize| {
            let v = clip.media.video.as_ref().unwrap();
            let source = if clip.media.still { 0.0 } else { f64::from(v.coded_width * v.coded_height) * v.fps };
            let made = f64::from(target.width * target.height) * rate;
            count as f64 / rate * if copied(clip) { made * 0.05 } else { source + made }
        };
        let costs: Vec<f64> = plan
            .iter()
            .map(|s| match *s {
                Stretch::Clip { clip, count, .. } => cost(&self.clips[clip], count),
                Stretch::Mix { clip, count, .. } => cost(&self.clips[clip], count) + cost(&self.clips[clip + 1], count),
            })
            .collect();
        let total: f64 = costs.iter().sum::<f64>().max(1.0);

        let (mut pieces, mut joins) = (Vec::new(), Vec::new());
        let (mut frames, mut done) = (0, 0.0);
        for (i, &stretch) in plan.iter().enumerate() {
            let step = job.part(done / total * 0.84, (done + costs[i]) / total * 0.84);
            done += costs[i];
            let piece = self.work.file(&format!("piece-{i}.ts"));
            self.stretch(&step, stretch, &counts, &piece)?;
            let (count, found) = (stretch.count(), stitch::count_frames(job, &piece)?);
            if found != count {
                let (Stretch::Clip { clip, .. } | Stretch::Mix { clip, .. }) = stretch;
                return Err(Failure::with_log(
                    format!("Clip {:02} came out with a wrong number of frames.", clip + 1),
                    format!("expected {count}, found {found}, {stretch:?}"),
                ));
            }
            if frames > 0 {
                joins.push(frames as f64 / rate);
            }
            frames += count;
            pieces.push(Piece { file: piece, frames: count });
        }
        let sound = self.sound(&job.part(0.84, 0.9), &counts, blend, frames as f64 / rate)?;
        stitch::join(&job.part(0.9, 0.95), self.work, &pieces, &target.fps, 0, Some(sound), output)?;
        stitch::validate(&job.part(0.95, 1.0), output, frames, &target.fps, &joins)
    }

    fn stretch(&mut self, job: &Job, stretch: Stretch, counts: &[usize], piece: &Path) -> Result<()> {
        if let Stretch::Clip { clip, .. } = stretch {
            if self.clips[clip].copy && !self.normalize_all {
                return copy_video(job, &self.clips[clip].media, clip, piece);
            }
        }
        let result = self.normalize(job, stretch, counts, self.encoder, true, piece);
        let Err(failure) = &result else { return Ok(()) };
        if failure.cancelled {
            return result;
        }
        let (Stretch::Clip { clip, .. } | Stretch::Mix { clip, .. }) = stretch;
        job.note(&format!("{} failed on clip {}: {}", self.encoder.label(), clip + 1, failure.log));
        if matches!(stretch, Stretch::Mix { .. }) && self.normalize(job, stretch, counts, self.encoder, false, piece).is_ok() {
            return Ok(());
        }
        if self.encoder == Encoder::Cpu {
            return result;
        }
        self.notes.push(format!("{} failed on clip {:02}, so the CPU was used.", self.encoder.label(), clip + 1));
        self.encoder = Encoder::Cpu;
        self.normalize(job, stretch, counts, Encoder::Cpu, false, piece)
    }

    /// Re-encodes one stretch to the target. `jump` seeks close to the end of a clip instead of reading all of it,
    /// which fails when the picture ends long before the sound.
    fn normalize(&self, job: &Job, stretch: Stretch, counts: &[usize], encoder: Encoder, jump: bool, piece: &Path) -> Result<()> {
        let rate = ratio(&self.target.fps);
        let format = encoder.pixel_format();
        let mut list = args!["-y"];
        let (graph, count, label) = match stretch {
            Stretch::Clip { clip, from, count } => {
                let chain = self.chain(&mut list, clip, from, count, false);
                let mut steps = vec![format!("[0:V:0]{chain}")];
                if self.target.between == Between::Black {
                    let edge = (BLEND / 2.0).min(counts[clip] as f64 / rate / 3.0);
                    if clip > 0 {
                        steps.push(format!("fade=t=in:st=0:d={edge:.3}"));
                    }
                    if clip + 1 < self.clips.len() {
                        steps.push(format!("fade=t=out:st={:.3}:d={edge:.3}", count as f64 / rate - edge));
                    }
                }
                (format!("{},format={format}[v]", steps.join(",")), count, format!("Normalizing clip {:02}", clip + 1))
            }
            Stretch::Mix { clip, from, count } => {
                let old = self.chain(&mut list, clip, from, count, jump);
                let new = self.chain(&mut list, clip + 1, 0, count, false);
                let graph = format!(
                    "[0:V:0]{old},format=yuv420p[old];[1:V:0]{new},format=yuv420p[new];\
                     [old][new]xfade=transition=fade:duration={:.6}:offset=0,format={format}[v]",
                    count as f64 / rate
                );
                (graph, count, format!("Blending clips {:02} and {:02}", clip + 1, clip + 2))
            }
        };
        list.extend(args!["-filter_complex", graph, "-map", "[v]", "-an", "-frames:v", count.to_string()]);
        list.extend(encoder.h264(21, (rate * 2.0).round() as u32));
        list.extend(args![
            "-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", "-color_range", "tv",
            "-muxdelay", "0", "-muxpreload", "0", "-f", "mpegts", piece
        ]);
        ffmpeg::run(job, &list, count as f64 / rate, &label)?;
        Ok(())
    }

    /// Adds the clip as an input and returns the filters that give exactly `count` frames of it from frame `from` on.
    fn chain(&self, list: &mut Vec<OsString>, clip: usize, from: usize, count: usize, jump: bool) -> String {
        let (media, target) = (&self.clips[clip].media, self.target);
        let video = media.video.as_ref().unwrap();
        let rate = ratio(&target.fps);
        let mut first = from;
        if jump && !media.still {
            // A second early, so the last picture is there even if it starts before the cut.
            let skip = ((from as f64 - rate) / rate).floor().max(0.0);
            first -= (skip * rate).round() as usize;
            list.extend(args!["-ss", format!("{skip:.6}")]);
        }
        list.extend(decode_hint(media));
        list.extend(still_input(Path::new(&media.path)));
        list.extend(args!["-i", media.path.clone()]);
        // Dropping frames before scaling saves work; adding them is cheapest at the end.
        let resample = format!("fps={}:start_time=0", target.fps);
        let mut picture = picture::fit(video, target.width, target.height, target.fit);
        if media.still {
            // Photos use another color matrix than HD video.
            picture.push_str(",scale=out_color_matrix=bt709:out_range=tv,format=yuv420p");
        }
        let chain = if video.fps > rate { format!("{resample},{picture}") } else { format!("{picture},{resample}") };
        format!("{chain},tpad=stop=-1:stop_mode=clone,trim=start_frame={first}:end_frame={},setpts=PTS-STARTPTS", first + count)
    }

    /// The sound of all clips as inputs and output arguments for the last step.
    /// It is joined as PCM and encoded once: joining AAC files would leave gaps at every join.
    fn sound(&self, job: &Job, counts: &[usize], blend: usize, seconds: f64) -> Result<(Vec<OsString>, Vec<OsString>)> {
        let rate = ratio(&self.target.fps);
        let mut files = Vec::new();
        for (i, clip) in self.clips.iter().enumerate() {
            let file = self.work.file(&format!("clip-{i}.w64"));
            let length = counts[i] as f64 / rate;
            let edge = if self.target.between == Between::Black { (BLEND / 2.0).min(length / 3.0) } else { 0.0 };
            let fades = (if i > 0 { edge } else { 0.0 }, if i + 1 < self.clips.len() { edge } else { 0.0 });
            let share = |n: usize| n as f64 / self.clips.len() as f64 * 0.8;
            make_sound(&job.part(share(i), share(i + 1)), &clip.media, length, fades, &file)?;
            files.push((file, length));
        }
        let mut inputs = if blend > 0 {
            let file = self.work.file("blended.w64");
            blend_sounds(&job.part(0.8, 1.0), self.work, &files, (blend as f64 / rate * 48_000.0).round() as u64, seconds, &file)?;
            args!["-i", file]
        } else {
            let list = self.work.file("sound.txt");
            let items: Vec<_> = files.iter().map(|(file, seconds)| (file.as_path(), *seconds)).collect();
            fs::write(&list, stitch::concat_list(&items))?;
            args!["-f", "concat", "-safe", "0", "-i", list]
        };
        let mut output = match self.music {
            None => args!["-map", "1:a:0"],
            Some(music) => {
                inputs.extend(args!["-stream_loop", "-1", "-i", music.path.clone()]);
                let share = |percent: f64| percent.clamp(0.0, 200.0) / 100.0;
                let ending = 2.5_f64.min(seconds / 4.0);
                args![
                    "-filter_complex",
                    format!(
                        "[1:a:0]volume={:.3}[clips];\
                         [2:a:0]aresample=48000,aformat=channel_layouts=stereo,atrim=end={seconds:.6},volume={:.3},afade=t=out:st={:.3}:d={ending:.3}[music];\
                         [clips][music]amix=inputs=2:duration=first:normalize=0,alimiter=limit=0.97:level=disabled[sound]",
                        share(music.clips),
                        share(music.volume),
                        seconds - ending
                    ),
                    "-map",
                    "[sound]"
                ]
            }
        };
        output.extend(args!["-c:a", "aac", "-b:a", "192k"]);
        Ok((inputs, output))
    }
}

/// Lets every clip sound into the next one for as long as their pictures overlap.
fn blend_sounds(job: &Job, work: &Workspace, files: &[(PathBuf, f64)], samples: u64, seconds: f64, output: &Path) -> Result<()> {
    let mut list = args!["-y"];
    let mut graph = String::new();
    for (i, (file, _)) in files.iter().enumerate() {
        list.extend(args!["-i", file]);
        if i > 0 {
            let before = if i == 1 { "[0:a]".to_string() } else { format!("[mix{}]", i - 1) };
            graph.push_str(&format!("{before}[{i}:a]acrossfade=ns={samples}:c1=qsin:c2=qsin[mix{i}];"));
        }
    }
    let script = work.file("blend.txt");
    fs::write(&script, format!("{graph}[mix{}]anull[sound]", files.len() - 1))?;
    list.extend(args!["-/filter_complex", script, "-map", "[sound]", "-c:a", "pcm_s16le", "-f", "w64", output]);
    ffmpeg::run(job, &list, seconds, "Blending the sound")?;
    Ok(())
}

fn copy_video(job: &Job, media: &Media, index: usize, piece: &Path) -> Result<()> {
    let list = args![
        "-y", "-i", media.path.clone(), "-map", "0:V:0", "-an", "-sn", "-dn", "-c:v", "copy",
        "-bsf:v", "h264_mp4toannexb", "-muxdelay", "0", "-muxpreload", "0", "-f", "mpegts", piece
    ];
    ffmpeg::run(job, &list, media.duration, &format!("Copying clip {:02}", index + 1))?;
    Ok(())
}

/// Hardware decoding pays off for large frames. FFmpeg falls back to software by itself.
fn decode_hint(media: &Media) -> Vec<OsString> {
    match &media.video {
        Some(v) if v.coded_height > 1200 && matches!(v.codec.as_str(), "h264" | "hevc" | "vp9") => {
            args!["-hwaccel", "d3d11va"]
        }
        _ => Vec::new(),
    }
}

/// 48 kHz stereo PCM with exactly the length of the picture, faded at the start and the end.
fn make_sound(job: &Job, media: &Media, seconds: f64, fades: (f64, f64), file: &Path) -> Result<()> {
    let samples = (seconds * 48_000.0).round() as u64;
    let mut edges = String::new();
    if fades.0 > 0.0 {
        edges.push_str(&format!(",afade=t=in:st=0:d={:.3}", fades.0));
    }
    if fades.1 > 0.0 {
        edges.push_str(&format!(",afade=t=out:st={:.3}:d={:.3}", seconds - fades.1, fades.1));
    }
    let mut list = args!["-y"];
    if media.audio.is_some() {
        list.extend(args![
            "-i", media.path.clone(), "-map", "0:a:0", "-af",
            format!("aresample=48000:async=1:first_pts=0,aformat=channel_layouts=stereo,apad,atrim=end_sample={samples}{edges}")
        ]);
    } else {
        list.extend(args!["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo", "-af", format!("atrim=end_sample={samples}")]);
    }
    list.extend(args!["-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2", "-f", "w64", file]);
    ffmpeg::run(job, &list, seconds, "Preparing the sound")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dissolves_share_frames_of_both_clips() {
        let list = stretches(&[100, 50, 80], 10);
        assert_eq!(
            list,
            [
                Stretch::Clip { clip: 0, from: 0, count: 90 },
                Stretch::Mix { clip: 0, from: 90, count: 10 },
                Stretch::Clip { clip: 1, from: 10, count: 30 },
                Stretch::Mix { clip: 1, from: 40, count: 10 },
                Stretch::Clip { clip: 2, from: 10, count: 70 },
            ]
        );
        assert_eq!(list.iter().map(|s| s.count()).sum::<usize>(), 100 + 50 + 80 - 2 * 10);
        assert_eq!(stretches(&[5, 7], 0).len(), 2);
    }
}
