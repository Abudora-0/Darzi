//! Still images. Everything except lossy WebP is handled in process.

use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageFormat, ImageReader, Rgb, RgbImage, RgbaImage};

use crate::ffmpeg;
use crate::job::{Failure, Job, Result};

fn bad(message: &str) -> impl FnOnce(image::ImageError) -> Failure + '_ {
    move |e| Failure::with_log(message, e.to_string())
}

/// Opens an image by content, not by extension, and turns it upright.
pub fn open(path: &Path) -> Result<DynamicImage> {
    let reader = ImageReader::new(BufReader::new(File::open(path)?)).with_guessed_format()?;
    let mut decoder = reader.into_decoder().map_err(bad("This image is damaged or not supported."))?;
    let orientation = decoder.orientation().map_err(bad("This image is damaged or not supported."))?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(bad("This image is damaged or not supported."))?;
    image.apply_orientation(orientation);
    Ok(image)
}

/// The bytes, size and number of color channels of a JPG that a PDF can hold as it is.
/// None for other formats, and for a JPG that has to be turned or has print colors.
pub fn plain_jpeg(path: &Path) -> Result<Option<(Vec<u8>, (u32, u32), u8)>> {
    let data = std::fs::read(path)?;
    if !data.starts_with(&[0xFF, 0xD8]) {
        return Ok(None);
    }
    let damaged = "This image is damaged or not supported.";
    let mut decoder = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(&data)).map_err(bad(damaged))?;
    let upright = decoder.orientation().map_err(bad(damaged))? == image::metadata::Orientation::NoTransforms;
    let size = decoder.dimensions();
    // Decoding once finds a damaged file before it ends up in the PDF.
    DynamicImage::from_decoder(decoder).map_err(bad(damaged))?;
    let channels = jpeg_channels(&data).filter(|n| upright && matches!(n, 1 | 3));
    Ok(channels.map(|n| (data, size, n)))
}

/// Reads the frame header, the only place that tells print colors from screen colors.
fn jpeg_channels(data: &[u8]) -> Option<u8> {
    let mut at = 2;
    loop {
        let header = data.get(at..at + 10)?;
        match header[1] {
            0xFF => at += 1,
            0xC4 | 0xC8 | 0xCC => at += 2 + usize::from(u16::from_be_bytes([header[2], header[3]])),
            0xC0..=0xCF => return (header[4] == 8).then_some(header[9]),
            _ => at += 2 + usize::from(u16::from_be_bytes([header[2], header[3]])),
        }
    }
}

pub fn has_transparency(image: &DynamicImage) -> bool {
    image.color().has_alpha() && image.to_rgba8().pixels().any(|p| p[3] < 255)
}

/// "#RRGGBB" to a color. Anything else is white.
pub fn color(hex: &str) -> [u8; 3] {
    let value = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xFF_FFFF);
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}

pub fn flatten(image: &DynamicImage, background: [u8; 3]) -> RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let source = image.to_rgba8();
    RgbImage::from_fn(source.width(), source.height(), |x, y| {
        let p = source.get_pixel(x, y);
        let alpha = u32::from(p[3]);
        let mix = |i: usize| ((u32::from(p[i]) * alpha + u32::from(background[i]) * (255 - alpha) + 127) / 255) as u8;
        Rgb([mix(0), mix(1), mix(2)])
    })
}

pub fn convert(job: &Job, source: &Path, format: &str, background: &str, icon_sizes: &[u32], output: &Path) -> Result<()> {
    job.progress(0.1, "Reading the image");
    let image = open(source)?;
    job.check()?;
    job.progress(0.5, "Writing the image");
    let save = |image: &DynamicImage, format: ImageFormat| {
        let mut writer = BufWriter::new(File::create(output)?);
        image.write_to(&mut writer, format).map_err(bad("The image could not be written."))
    };
    match format {
        "jpg" => {
            let flat = flatten(&image, color(background));
            let writer = BufWriter::new(File::create(output)?);
            JpegEncoder::new_with_quality(writer, 92).encode_image(&flat).map_err(bad("The JPG could not be written."))?;
        }
        "ico" => icon(&image, icon_sizes, output)?,
        "webp" => {
            let plain = output.with_extension("png");
            image.save_with_format(&plain, ImageFormat::Png).map_err(bad("The image could not be written."))?;
            let list = args![
                "-v", "error", "-nostdin", "-y", "-i", plain.clone(), "-c:v", "libwebp", "-quality", "90",
                "-pix_fmt", if image.color().has_alpha() { "yuva420p" } else { "yuv420p" }, output
            ];
            ffmpeg::capture(job, "ffmpeg", &list)?;
        }
        "png" => save(&image, ImageFormat::Png)?,
        "tiff" => save(&image, ImageFormat::Tiff)?,
        "bmp" => {
            let eight_bit = if image.color().has_alpha() { image.to_rgba8().into() } else { image.to_rgb8().into() };
            save(&eight_bit, ImageFormat::Bmp)?;
        }
        other => return Err(Failure::new(format!("Images cannot be saved as {other}."))),
    }
    open(output).map_err(|e| Failure::with_log("The new image did not pass the check.", e.message))?;
    job.progress(1.0, "Done");
    Ok(())
}

fn icon(image: &DynamicImage, sizes: &[u32], output: &Path) -> Result<()> {
    let mut sizes: Vec<u32> = sizes.iter().copied().filter(|s| (1..=256).contains(s)).collect();
    sizes.sort_unstable();
    sizes.dedup();
    if sizes.is_empty() {
        return Err(Failure::new("Choose at least one icon size."));
    }
    let frames = sizes
        .iter()
        .map(|&size| {
            let small = image.resize(size, size, image::imageops::FilterType::Lanczos3).to_rgba8();
            let mut square = RgbaImage::new(size, size);
            let at = |inner: u32| i64::from((size - inner) / 2);
            image::imageops::replace(&mut square, &small, at(small.width()), at(small.height()));
            IcoFrame::as_png(&square, size, size, ExtendedColorType::Rgba8)
        })
        .collect::<image::ImageResult<Vec<_>>>()
        .map_err(bad("The icon could not be written."))?;
    IcoEncoder::new(BufWriter::new(File::create(output)?))
        .encode_images(&frames)
        .map_err(bad("The icon could not be written."))
}
