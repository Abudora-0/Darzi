//! Filter chains that turn any clip into a plain SDR picture of a chosen size.

use serde::Deserialize;

use crate::probe::Video;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fit {
    Bars,
    Blur,
    Crop,
}

/// Steps that fix the source itself: interlacing and HDR. FFmpeg applies rotation on its own.
pub fn clean(video: &Video) -> Vec<String> {
    let mut steps = Vec::new();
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
            let (bw, bh) = (even(f64::from(width) / 8.0), even(f64::from(height) / 8.0));
            let (cw, ch) = scaled(video, bw, bh, true);
            steps.push(format!(
                "split[a][b];[a]scale={cw}:{ch},crop={bw}:{bh},boxblur=8:2,scale={width}:{height}:flags=bilinear,\
                 eq=brightness=-0.08,setsar=1[back];[b]scale={w}:{h},setsar=1[front];\
                 [back][front]overlay=(W-w)/2:(H-h)/2"
            ));
        }
    }
    steps.push("setsar=1".into());
    steps.join(",")
}
