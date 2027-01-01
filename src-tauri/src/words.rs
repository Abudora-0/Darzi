//! Words on the picture: a title, or a subtitle file burned in. libass draws both, so Urdu and Arabic join up as they should.

use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::job::{Failure, Result};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    Top,
    Middle,
    #[default]
    Bottom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Size {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Title {
    pub text: String,
    pub place: Place,
    pub size: Size,
}

/// An ASS file that shows one title from start to end on a picture of this size.
/// `raised` keeps a text at the bottom clear of two lines of subtitles.
pub fn title_file(title: &Title, width: u32, height: u32, seconds: f64, raised: bool) -> String {
    let short = f64::from(width.min(height));
    let share = match title.size {
        Size::Small => 0.055,
        Size::Medium => 0.085,
        Size::Large => 0.14,
    };
    let (size, edge, margin) = (short * share, short * share * 0.05, short * 0.05);
    let lift = if raised && title.place == Place::Bottom { f64::from(height) * 0.04 + short * 0.15 } else { margin };
    let align = match title.place {
        Place::Bottom => 2,
        Place::Middle => 5,
        Place::Top => 8,
    };
    let end = seconds.ceil() as u64 + 1;
    // The last style field is the encoding. -1 lets libass find the reading direction from the text.
    format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {width}\nPlayResY: {height}\nWrapStyle: 0\nScaledBorderAndShadow: yes\n\n\
         [V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, \
         StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Title,Segoe UI,{size:.0},&H00FFFFFF,&H00FFFFFF,&H20000000,&H80000000,-1,0,0,0,100,100,0,0,1,{edge:.1},{edge:.1},{align},{margin:.0},{margin:.0},{lift:.0},-1\n\n\
         [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n\
         Dialogue: 0,0:00:00.00,{}:{:02}:{:02}.00,Title,,0,0,0,,{}\n",
        end / 3600,
        end / 60 % 60,
        end % 60,
        plain(title.text.trim())
    )
}

/// Keeps libass from reading braces and backslashes as commands.
fn plain(text: &str) -> String {
    text.replace('\\', "\\\u{2060}").replace('{', "\\{").replace('}', "\\}").replace("\r\n", "\n").replace('\n', "\\N")
}

pub const SUBTITLES: [&str; 4] = ["srt", "vtt", "ass", "ssa"];

/// Reads a subtitle file in the encodings found in the wild and writes it as UTF-8, which is all libass takes.
pub fn copy_subtitles(source: &Path, target: &Path) -> Result<()> {
    let data = fs::read(source).map_err(|_| Failure::new("The subtitle file is missing or cannot be read."))?;
    let text = decode(&data);
    if !text.contains("-->") && !text.contains("Dialogue:") {
        return Err(Failure::new("There are no subtitles in this file. Pick an SRT, VTT or ASS file."));
    }
    fs::write(target, text)?;
    Ok(())
}

fn decode(data: &[u8]) -> String {
    let wide = |from: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = data[2..].chunks_exact(2).map(|c| from([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    match data {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ => match std::str::from_utf8(data) {
            Ok(text) => text.trim_start_matches('\u{FEFF}').to_string(),
            // Old files without a mark are mostly Western European.
            Err(_) => data.iter().map(|&b| char::from(b)).collect(),
        },
    }
}

/// The filter that draws a subtitle file on a picture of this size.
pub fn burn(file: &Path, width: u32, height: u32) -> String {
    let filter = format!("subtitles=filename={}", filter_path(file));
    if file.extension().is_some_and(|e| e == "ass" || e == "ssa") {
        return filter;
    }
    // libass sizes plain subtitles by the height alone, which is far too large on an upright video.
    let size = 18.0 * (f64::from(width) / f64::from(height.max(1)) / (4.0 / 3.0)).clamp(0.4, 1.0);
    format!("{filter}:force_style='FontName=Segoe UI,FontSize={size:.1},Outline=1,Shadow=0'")
}

/// A path as a filter option. FFmpeg unescapes it twice: once for the graph, once for the option.
pub fn filter_path(path: &Path) -> String {
    let escape = |text: &str, special: &str| {
        text.chars().fold(String::new(), |mut out, c| {
            if special.contains(c) {
                out.push('\\');
            }
            out.push(c);
            out
        })
    };
    let option = escape(&path.to_string_lossy().replace('\\', "/"), r"\':");
    escape(&option, r"\'[],;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_survive_both_rounds() {
        assert_eq!(filter_path(Path::new(r"D:\a b\it's, [x].srt")), r"D\\:/a b/it\\\'s\, \[x\].srt");
    }

    #[test]
    fn commands_in_a_title_stay_text() {
        assert_eq!(plain("a {b}\nc\\Nd"), "a \\{b\\}\\Nc\\\u{2060}Nd");
    }

    #[test]
    fn subtitles_in_old_encodings_are_read() {
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("سلام".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(decode(&utf16), "سلام");
        assert_eq!(decode(b"\xEF\xBB\xBFhello"), "hello");
        assert_eq!(decode(b"caf\xE9"), "café");
    }
}
