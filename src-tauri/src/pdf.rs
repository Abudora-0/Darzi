use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use lopdf::{dictionary, Document, Object, ObjectId, Stream};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};

use crate::job::{Failure, Job, Result};
use crate::still;

fn bad(message: &str) -> impl FnOnce(lopdf::Error) -> Failure + '_ {
    move |e| Failure::with_log(message, e.to_string())
}

fn load(path: &Path) -> Result<Document> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let document = Document::load(path).map_err(|e| Failure::with_log(format!("{name} could not be read as a PDF."), e.to_string()))?;
    // Opening worked without a password, so only changes are locked.
    if document.was_encrypted() {
        return Err(Failure::new(format!("{name} is protected against changes. Its pages can still be saved as images.")));
    }
    if document.is_encrypted() {
        return Err(locked(&name));
    }
    Ok(document)
}

fn locked(name: &str) -> Failure {
    Failure::new(format!("{name} is locked with a password. Unlock it first."))
}

pub fn page_count(path: &Path) -> Result<usize> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let document = Document::load(path).map_err(|e| Failure::with_log(format!("{name} could not be read as a PDF."), e.to_string()))?;
    if document.is_encrypted() && !document.was_encrypted() { Err(locked(&name)) } else { Ok(document.get_pages().len()) }
}

/// Page settings can live on a parent node. Copy them down before pages change parents.
fn own_page(document: &Document, id: ObjectId) -> Result<lopdf::Dictionary> {
    let mut page = document.get_dictionary(id).map_err(bad("A PDF page is damaged."))?.clone();
    for key in [b"Resources".as_slice(), b"MediaBox", b"CropBox", b"Rotate"] {
        let mut node = page.clone();
        while !page.has(key) {
            let Some(parent) = node.get(b"Parent").ok().and_then(|p| p.as_reference().ok()) else { break };
            let Ok(next) = document.get_dictionary(parent) else { break };
            node = next.clone();
            if let Ok(value) = node.get(key) {
                page.set(key, value.clone());
            }
        }
    }
    Ok(page)
}

/// Builds a fresh PDF from pages of other PDFs. Page numbers start at 1.
fn assemble(job: &Job, parts: Vec<(Document, Vec<u32>)>, output: &Path) -> Result<()> {
    let mut target = Document::with_version("1.7");
    let pages_id = target.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    let total = parts.len().max(1) as f64;
    for (i, (mut source, wanted)) in parts.into_iter().enumerate() {
        job.check()?;
        job.progress(i as f64 / total * 0.8, "Collecting pages");
        source.renumber_objects_with(target.max_id + 1);
        let all = source.get_pages();
        let mut own = BTreeMap::new();
        for number in &wanted {
            let id = *all.get(number).ok_or_else(|| Failure::new(format!("There is no page {number}.")))?;
            let mut page = own_page(&source, id)?;
            page.set("Parent", pages_id);
            own.insert(id, Object::Dictionary(page));
            kids.push(id.into());
        }
        target.max_id = source.max_id;
        target.objects.extend(source.objects);
        target.objects.extend(own);
    }
    let count = kids.len() as i64;
    target.objects.insert(pages_id, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into());
    let catalog = target.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    target.trailer.set("Root", catalog);
    target.prune_objects();
    target.renumber_objects();
    target.compress();
    target.save(output).map_err(|e| Failure::with_log("The PDF could not be written.", e.to_string()))?;
    if page_count(output)? as i64 != count {
        return Err(Failure::new("The new PDF has a wrong number of pages."));
    }
    job.progress(1.0, "Done");
    Ok(())
}

pub fn merge(job: &Job, sources: &[PathBuf], output: &Path) -> Result<()> {
    if sources.len() < 2 {
        return Err(Failure::new("Add at least two PDF files to merge."));
    }
    let mut parts = Vec::new();
    for source in sources {
        let document = load(source)?;
        let pages = document.get_pages().into_keys().collect();
        parts.push((document, pages));
    }
    assemble(job, parts, output)
}

/// "1-3, 5" gives [[1,2,3],[5]]. Empty text gives one group per page.
pub fn page_groups(text: &str, count: u32) -> Result<Vec<Vec<u32>>> {
    if text.trim().is_empty() {
        return Ok((1..=count).map(|n| vec![n]).collect());
    }
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut ends = part.splitn(2, '-').map(|n| n.trim().parse::<u32>().ok());
            let first = ends.next().flatten();
            let last = ends.next().unwrap_or(first);
            match (first, last) {
                (Some(a), Some(b)) if a >= 1 && a <= b && b <= count => Ok((a..=b).collect()),
                _ => Err(Failure::new(format!("\"{part}\" is not a page range in a PDF with {count} pages."))),
            }
        })
        .collect()
}

pub fn split(job: &Job, source: &Path, ranges: &str, folder: &Path) -> Result<()> {
    let document = load(source)?;
    let groups = page_groups(ranges, document.get_pages().len() as u32)?;
    fs::create_dir_all(folder)?;
    let total = groups.len() as f64;
    for (i, group) in groups.into_iter().enumerate() {
        let name = match group.as_slice() {
            [one] => format!("page {one:03}.pdf"),
            [first, .., last] => format!("pages {first:03} to {last:03}.pdf"),
            [] => continue,
        };
        let step = job.part(i as f64 / total, (i + 1) as f64 / total);
        assemble(&step, vec![(document.clone(), group)], &folder.join(name))?;
    }
    Ok(())
}

/// One page per image, 96 pixels to the inch. JPG files go in untouched.
pub fn from_images(job: &Job, sources: &[PathBuf], background: &str, output: &Path) -> Result<()> {
    let mut document = Document::with_version("1.7");
    let pages_id = document.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    for (i, source) in sources.iter().enumerate() {
        job.check()?;
        job.progress(i as f64 / sources.len() as f64, "Adding images");
        let (data, (width, height), colors) = match still::plain_jpeg(source)? {
            Some(jpeg) => jpeg,
            None => {
                let picture = still::flatten(&still::open(source)?, still::color(background));
                let mut data = Vec::new();
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 92)
                    .encode_image(&picture)
                    .map_err(|e| Failure::with_log("An image could not be added.", e.to_string()))?;
                (data, picture.dimensions(), 3)
            }
        };
        let image = document.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => i64::from(width), "Height" => i64::from(height),
                "ColorSpace" => if colors == 1 { "DeviceGray" } else { "DeviceRGB" }, "BitsPerComponent" => 8, "Filter" => "DCTDecode"
            },
            data,
        ));
        // PDF viewers refuse pages longer than 200 inches.
        let scale = (14_400.0 / f64::from(width.max(height))).min(0.75);
        let (w, h) = ((f64::from(width) * scale) as f32, (f64::from(height) * scale) as f32);
        let content = document.add_object(Stream::new(dictionary! {}, format!("q {w} 0 0 {h} 0 0 cm /Im0 Do Q").into_bytes()));
        let page = document.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content,
            "MediaBox" => vec![0.into(), 0.into(), w.into(), h.into()],
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image } }
        });
        kids.push(page.into());
    }
    let count = kids.len() as i64;
    document.objects.insert(pages_id, dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into());
    let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    document.trailer.set("Root", catalog);
    document.save(output).map_err(|e| Failure::with_log("The PDF could not be written.", e.to_string()))?;
    job.progress(1.0, "Done");
    Ok(())
}

/// Renders every page to PNG with the PDF engine built into Windows.
pub fn to_images(job: &Job, source: &Path, dpi: f64, folder: &Path) -> Result<()> {
    let failed = |e: windows::core::Error| Failure::with_log("Windows could not draw this PDF. It may be locked or damaged.", e.to_string());
    let bytes = fs::read(source)?;
    fs::create_dir_all(folder)?;
    let document = (|| {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(&bytes)?;
        writer.StoreAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        PdfDocument::LoadFromStreamAsync(&stream)?.join()
    })()
    .map_err(failed)?;
    let count = document.PageCount().map_err(failed)?;
    for number in 0..count {
        job.check()?;
        job.progress(f64::from(number) / f64::from(count), &format!("Drawing page {} of {count}", number + 1));
        let png = (|| {
            let page = document.GetPage(number)?;
            let options = PdfPageRenderOptions::new()?;
            // Sizes come in units of 1/96 inch. Cap the width so a poster cannot eat all memory.
            let width = f64::from(page.Size()?.Width) * dpi / 96.0;
            options.SetDestinationWidth(width.clamp(1.0, 8000.0) as u32)?;
            let stream = InMemoryRandomAccessStream::new()?;
            page.RenderWithOptionsToStreamAsync(&stream, &options)?.join()?;
            let size = stream.Size()? as u32;
            let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
            reader.LoadAsync(size)?.join()?;
            let mut data = vec![0; size as usize];
            reader.ReadBytes(&mut data)?;
            windows::core::Result::Ok(data)
        })()
        .map_err(failed)?;
        fs::write(folder.join(format!("page {:03}.png", number + 1)), png)?;
    }
    job.progress(1.0, "Done");
    Ok(())
}

