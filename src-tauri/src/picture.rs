//! Filter chains that turn any clip into a plain SDR picture of a chosen size.

use serde::Deserialize;

use crate::cut::Segment;
use crate::probe::Video;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fit {
    Bars,
    Blur,
    Crop,
}

/// HD video that does not name its color matrix. Players read it as BT.709, FFmpeg as the older BT.601.
fn unlabelled_hd(video: &Video) -> bool {
    matches!(video.color_space.as_str(), "" | "unknown")
        && (video.coded_width >= 1280 || video.coded_height > 576)
        && video.pixel_format.starts_with("yuv")
        // These follow the JPEG rule at any size.
        && !matches!(video.codec.as_str(), "mjpeg" | "webp")
}

/// Steps that fix the source itself: missing color labels, interlacing and HDR. FFmpeg applies rotation on its own.
pub fn clean(video: &Video) -> Vec<String> {
    let mut steps = Vec::new();
    if !video.hdr && unlabelled_hd(video) {
        steps.push("setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709".into());
    }
    if video.interlaced {
        steps.push("bwdif=mode=send_frame".into());
    }
    if video.hdr {
        // Shrinking first would be faster, but zscale needs untouched colour tags to read.
        steps.push(format!(
            "zscale=tin={}:min=bt2020nc:pin=bt2020:t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,\
             tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv",
            video.transfer
        ));
    }
    steps
}

/// Takes several parts out of one input and puts them behind each other. Input times count from `from`.
/// The limits sit a millisecond before a frame, so rounding never moves one to the wrong side.
pub fn keep(input: &str, segments: &[Segment], from: f64, output: &str) -> String {
    let mut graph = format!("{input}split={}", segments.len());
    (0..segments.len()).for_each(|i| graph.push_str(&format!("[all{i}]")));
    for (i, s) in segments.iter().enumerate() {
        let (start, end) = ((s.start - from - 0.001).max(0.0), s.end - from - 0.001);
        graph.push_str(&format!(";[all{i}]trim=start={start:.6}:end={end:.6},setpts=PTS-STARTPTS[part{i}]"));
    }
    graph.push(';');
    (0..segments.len()).for_each(|i| graph.push_str(&format!("[part{i}]")));
    graph.push_str(&format!("concat=n={}:v=1:a=0{output}", segments.len()));
    graph
}

/// For the last `scale` before a JPG, which is always read as full range BT.601.
pub const FOR_JPG: &str = "out_color_matrix=bt601:out_range=pc";

fn even(value: f64) -> u32 {
    ((value / 2.0).round() as u32 * 2).max(2)
}

/// Size of the clip once scaled so that it fits inside, or covers, the target.
pub fn scaled(video: &Video, width: u32, height: u32, cover: bool) -> (u32, u32) {
    let (w, h) = (f64::from(video.width.max(1)), f64::from(video.height.max(1)));
    let (sx, sy) = (f64::from(width) / w, f64::from(height) / h);
    let scale = if cover { sx.max(sy) } else { sx.min(sy) };
    let (sw, sh) = (even(w * scale), even(h * scale));
    if cover { (sw.max(width), sh.max(height)) } else { (sw.min(width), sh.min(height)) }
}

pub fn fit(video: &Video, width: u32, height: u32, fit: Fit) -> String {
    let mut steps = clean(video);
    let (w, h) = scaled(video, width, height, fit == Fit::Crop);
    let exact = (w, h) == (width, height);
    match fit {
        _ if exact => steps.push(format!("scale={w}:{h}")),
        Fit::Crop => steps.push(format!("scale={w}:{h},crop={width}:{height}")),
        Fit::Bars => steps.push(format!("scale={w}:{h},pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:black")),
        Fit::Blur => {
            // Blur a tiny copy and scale it up: looks the same as a big blur and costs far less.
            // boxblur turns the nv12 pictures of a hardware decoder green, so they become yuv420p first.
            let (bw, bh) = (even(f64::from(width) / 8.0), even(f64::from(height) / 8.0));
            let (cw, ch) = scaled(video, bw, bh, true);
            steps.push(format!(
                "split[a][b];[a]scale={cw}:{ch},crop={bw}:{bh},format=yuv420p,boxblur=8:2,scale={width}:{height}:flags=bilinear,\
                 eq=brightness=-0.08,setsar=1[back];[b]scale={w}:{h},setsar=1[front];\
                 [back][front]overlay=(W-w)/2:(H-h)/2"
            ));
        }
    }
    steps.push("setsar=1".into());
    steps.join(",")
}
