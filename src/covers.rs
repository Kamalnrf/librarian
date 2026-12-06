//! Covers: a small JPEG of an image, a PDF's first page or a frame of a video. Also the pages of
//! a PDF, drawn large enough to read.
//!
//! A cover is named by the digest of the contents it was made from, so it is made once and two
//! files with the same contents share it. The folder is derived data and safe to delete.

use std::{io::Cursor, panic::AssertUnwindSafe, process::Command};

use image::{DynamicImage, ImageDecoder, ImageReader, RgbImage, codecs::jpeg::JpegEncoder};

use crate::library::{Error, Library, Result, Version};

/// The longest side of a cover, in pixels. Cards are drawn at up to twice their size on dense screens.
const SIDE: u32 = 640;
/// How wide a PDF page is drawn for reading, in pixels: a reading column on a dense screen.
const PAGE_WIDTH: f32 = 1400.0;
/// Larger images and PDFs are stored and served, but get no cover.
const SOURCE_LIMIT: u64 = 96 << 20;

pub fn cover(lib: &Library, id: i64) -> Result<Vec<u8>> {
    let it = lib.get(id)?;
    let none = || Error::NotFound(format!("A cover for {}", it.name));
    let v = lib.version(it.head.ok_or_else(none)?)?;
    let made = lib.data.join("covers").join(format!("{}.jpg", v.digest));
    let failed = made.with_extension("none");
    if let Ok(bytes) = std::fs::read(&made) {
        return Ok(bytes);
    }
    if failed.exists() {
        return Err(none());
    }
    let bytes = if it.mime.starts_with("video/") {
        video(lib, &v, &it.name)
    } else if v.size > SOURCE_LIMIT {
        None
    } else {
        let source = lib.read_all(&v.blocks)?;
        // The decoders are written for well-formed files and can panic on others. A file that
        // cannot be drawn is still a stored file.
        std::panic::catch_unwind(AssertUnwindSafe(|| if it.mime == "application/pdf" { pdf(source) } else { picture(&source) }))
            .ok()
            .flatten()
    };
    let Some(bytes) = bytes else {
        let _ = std::fs::write(failed, b"");
        return Err(none());
    };
    let tmp = lib.data.join("tmp").join(format!("{}.cover", v.digest));
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(tmp, made)?;
    Ok(bytes)
}

fn picture(source: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = ImageReader::new(Cursor::new(source)).with_guessed_format().ok()?.into_decoder().ok()?;
    // Phone photos are stored sideways with a note saying which way is up.
    let orientation = decoder.orientation().ok()?;
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    jpeg(image)
}

fn pdf(source: Vec<u8>) -> Option<Vec<u8>> {
    jpeg(draw(source, 0, |width, height| SIDE as f32 / width.max(height))?)
}

/// Draws page `n` of a PDF, counted from 0, at the scale `scale` picks for the page's width and height.
fn draw(source: Vec<u8>, n: usize, scale: impl Fn(f32, f32) -> f32) -> Option<DynamicImage> {
    use hayro::{
        PixmapSettings, RenderCache, RenderSettings, hayro_interpret::InterpreterSettings, hayro_syntax::Pdf,
        vello_cpu::color::palette::css::WHITE,
    };
    let pdf = Pdf::new(source).ok()?;
    let page = pdf.pages().iter().nth(n)?;
    let (width, height) = page.render_dimensions();
    let scale = scale(width, height).min(4.0);
    let pixmap = hayro::render(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE },
    );
    let png = pixmap.into_png().ok()?;
    image::load_from_memory_with_format(&png, image::ImageFormat::Png).ok()
}

/// The current version of a PDF that is small enough to draw, with the file's name for messages.
fn readable_pdf(lib: &Library, id: i64) -> Result<(String, Version)> {
    let it = lib.get(id)?;
    let none = || Error::NotFound(format!("Pages of {}", it.name));
    if it.mime != "application/pdf" {
        return Err(none());
    }
    let v = lib.version(it.head.ok_or_else(none)?)?;
    if v.size > SOURCE_LIMIT {
        return Err(none());
    }
    Ok((it.name, v))
}

/// The width and height of every page of a PDF, in points, so a view can lay the pages out
/// before any of them is drawn.
pub fn pages(lib: &Library, id: i64) -> Result<Vec<(f32, f32)>> {
    use hayro::hayro_syntax::Pdf;
    let (name, v) = readable_pdf(lib, id)?;
    let source = lib.read_all(&v.blocks)?;
    std::panic::catch_unwind(AssertUnwindSafe(|| Some(Pdf::new(source).ok()?.pages().iter().map(|page| page.render_dimensions()).collect())))
        .ok()
        .flatten()
        .ok_or_else(|| Error::NotFound(format!("Pages of {name}")))
}

/// Page `n` of a PDF, counted from 0, as a JPEG wide enough to read. Made once, like a cover.
pub fn page(lib: &Library, id: i64, n: usize) -> Result<Vec<u8>> {
    let (name, v) = readable_pdf(lib, id)?;
    let made = lib.data.join("covers").join(format!("{}.p{n}.jpg", v.digest));
    if let Ok(bytes) = std::fs::read(&made) {
        return Ok(bytes);
    }
    let source = lib.read_all(&v.blocks)?;
    let bytes = std::panic::catch_unwind(AssertUnwindSafe(|| encode(draw(source, n, |width, _| PAGE_WIDTH / width)?)))
        .ok()
        .flatten()
        .ok_or_else(|| Error::NotFound(format!("Page {} of {name}", n + 1)))?;
    let tmp = lib.data.join("tmp").join(format!("{}.p{n}", v.digest));
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(tmp, made)?;
    Ok(bytes)
}

/// A representative frame from the start of a video. ffmpeg picks it when it is installed. On a
/// Mac, Quick Look, which draws Finder's previews and is always there, picks it otherwise; an app
/// opened from Finder does not see the folders ffmpeg is usually installed in.
fn video(lib: &Library, v: &Version, name: &str) -> Option<Vec<u8>> {
    let work = lib.data.join("tmp").join(format!("{}.frame", v.digest));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).ok()?;
    // Both need to seek, and the contents are in blocks, so they are joined into one file first.
    // It keeps the file's extension, which is how Quick Look knows what it is.
    let ext = std::path::Path::new(name).extension().and_then(|ext| ext.to_str()).unwrap_or("mp4");
    let source = work.join(format!("video.{ext}"));
    let joined = (|| -> std::io::Result<()> {
        let mut out = std::fs::File::create(&source)?;
        for sha in &v.blocks {
            std::io::copy(&mut std::fs::File::open(lib.block_path(sha))?, &mut out)?;
        }
        Ok(())
    })();
    let quiet = || std::process::Stdio::null();
    let ffmpeg = || {
        let frame = work.join("frame.jpg");
        let status = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-i"])
            .arg(&source)
            .args(["-vf", &format!("thumbnail=60,scale={SIDE}:-2"), "-frames:v", "1", "-q:v", "4"])
            .arg(&frame)
            .stdout(quiet())
            .stderr(quiet())
            .status()
            .ok()?;
        status.success().then(|| std::fs::read(&frame).ok()).flatten().filter(|b| !b.is_empty())
    };
    let quick_look = || {
        let status = Command::new("qlmanage").args(["-t", "-s", &SIDE.to_string(), "-o"]).arg(&work).arg(&source).stdout(quiet()).stderr(quiet()).status().ok()?;
        status.success().then(|| std::fs::read(work.join(format!("video.{ext}.png"))).ok()).flatten().and_then(|png| picture(&png))
    };
    let bytes = joined.ok().and_then(|_| ffmpeg().or_else(quick_look));
    let _ = std::fs::remove_dir_all(work);
    bytes
}

/// Shrinks an image to cover size and encodes it.
fn jpeg(image: DynamicImage) -> Option<Vec<u8>> {
    encode(image.thumbnail(SIDE, SIDE))
}

/// Encodes an image as a JPEG, with any transparency over white.
fn encode(image: DynamicImage) -> Option<Vec<u8>> {
    let image = image.to_rgba8();
    let mut flat = RgbImage::new(image.width(), image.height());
    for (x, y, pixel) in image.enumerate_pixels() {
        let alpha = u32::from(pixel[3]);
        let over_white = |c: u8| ((u32::from(c) * alpha + 255 * (255 - alpha)) / 255) as u8;
        flat.put_pixel(x, y, image::Rgb([over_white(pixel[0]), over_white(pixel[1]), over_white(pixel[2])]));
    }
    let mut out = vec![];
    JpegEncoder::new_with_quality(&mut out, 82).encode_image(&flat).ok()?;
    Some(out)
}
