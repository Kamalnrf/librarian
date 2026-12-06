//! Kinds. A file is drawn by what it is, on its card and when it is opened.

use crate::{model::Item, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Folder,
    Image,
    Video,
    Audio,
    Pdf,
    Md,
    Table,
    Code,
    Text,
    Other,
}

impl Kind {
    /// How wide a cover is for its height, until its picture says.
    pub fn shape(self) -> f64 {
        match self {
            Kind::Folder | Kind::Table => 1.3,
            Kind::Image => 1.25,
            Kind::Video => 16. / 9.,
            Kind::Pdf => 0.77,
            Kind::Md | Kind::Text => 0.8,
            Kind::Code => 1.05,
            Kind::Audio | Kind::Other => 1.9,
        }
    }

    /// Whether its cover is a picture the relay drew.
    pub fn drawn(self) -> bool {
        matches!(self, Kind::Image | Kind::Video | Kind::Pdf)
    }

    /// Whether it is read as text.
    pub fn texty(self) -> bool {
        matches!(self, Kind::Md | Kind::Table | Kind::Code | Kind::Text)
    }
}

/// The few letters after the last dot, or `file`.
pub fn ext(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, ext)) => ext.chars().take(5).collect(),
        None => "file".into(),
    }
}

/// Pictures that are small enough, and of a kind a window can draw, are shown as they are when the
/// relay drew no cover for them.
fn shown_as_is(mime: &str) -> bool {
    matches!(mime, "image/svg+xml" | "image/gif" | "image/webp" | "image/avif" | "image/png" | "image/jpeg" | "image/bmp")
}

pub fn kind_of(it: &Item) -> Kind {
    if it.is_folder() {
        return Kind::Folder;
    }
    let m = it.mime.as_str();
    let e = ext(&it.name).to_lowercase();
    if m.starts_with("video/") {
        Kind::Video
    } else if m.starts_with("audio/") {
        Kind::Audio
    } else if m == "application/pdf" {
        Kind::Pdf
    } else if m.starts_with("image/") && (it.cover == "image" || (shown_as_is(m) && it.size < 4_000_000)) {
        Kind::Image
    } else if it.cover != "text" && it.peek.is_none() {
        Kind::Other
    } else if e == "md" || e == "markdown" || m == "text/markdown" {
        Kind::Md
    } else if e == "csv" || e == "tsv" || m == "text/csv" {
        Kind::Table
    } else if text::mode(&e).is_some() {
        Kind::Code
    } else {
        Kind::Text
    }
}

/// What a file is, in a word or two.
pub fn word(it: &Item) -> String {
    match kind_of(it) {
        Kind::Folder => "folder".into(),
        Kind::Image => "image".into(),
        Kind::Video => "video".into(),
        Kind::Audio => "audio".into(),
        Kind::Pdf => "PDF document".into(),
        Kind::Md => "Markdown".into(),
        Kind::Table => "table".into(),
        Kind::Code => format!("{} source", ext(&it.name)),
        Kind::Text => "text".into(),
        Kind::Other => it.mime.clone(),
    }
}

/// How wide a picture is for its height, kept within what a card can be.
pub fn ratio_of(width: u32, height: u32) -> Option<f64> {
    (width > 0 && height > 0).then(|| (f64::from(width) / f64::from(height)).clamp(0.42, 2.6))
}

/// The width and height a JPEG says it has. The relay's covers are JPEGs.
pub fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(..2) != Some(&[0xff, 0xd8]) {
        return None;
    }
    let mut at = 2;
    loop {
        let marker = *bytes.get(at + 1)?;
        if bytes[at] != 0xff {
            return None;
        }
        // Markers that stand alone have no length after them.
        if marker == 0xff {
            at += 1;
            continue;
        }
        if (0xd0..=0xd9).contains(&marker) || marker == 0x01 {
            at += 2;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([*bytes.get(at + 2)?, *bytes.get(at + 3)?]));
        // A start of frame says the size. C4, C8 and CC are tables, not frames.
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let height = u16::from_be_bytes([*bytes.get(at + 5)?, *bytes.get(at + 6)?]);
            let width = u16::from_be_bytes([*bytes.get(at + 7)?, *bytes.get(at + 8)?]);
            return Some((width.into(), height.into()));
        }
        at += 2 + len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn item(name: &str, mime: &str, cover: &str, peek: Option<&str>) -> Item {
        Item {
            id: 1,
            parent: Some(1),
            name: name.into(),
            kind: "file".into(),
            size: 1000,
            mtime: 0,
            head: Some(1),
            x: None,
            y: None,
            author: None,
            agent: false,
            mime: mime.into(),
            cover: cover.into(),
            peek: peek.map(String::from),
            count: 0,
            inside: vec![],
            path: None,
            snippet: None,
        }
    }

    #[test]
    fn a_file_is_what_its_contents_and_name_say() {
        assert_eq!(kind_of(&item("a.mov", "video/quicktime", "image", None)), Kind::Video);
        assert_eq!(kind_of(&item("a.pdf", "application/pdf", "image", None)), Kind::Pdf);
        assert_eq!(kind_of(&item("a.heic", "image/heic", "none", None)), Kind::Other);
        assert_eq!(kind_of(&item("a.svg", "image/svg+xml", "text", Some("<svg/>"))), Kind::Image);
        assert_eq!(kind_of(&item("NOTES.MD", "text/plain", "text", Some("# hi"))), Kind::Md);
        assert_eq!(kind_of(&item("a.tsv", "text/tab-separated-values", "text", Some("a\tb"))), Kind::Table);
        assert_eq!(kind_of(&item("Cargo.toml", "text/x-toml", "text", Some("[package]"))), Kind::Code);
        assert_eq!(kind_of(&item("Makefile", "text/plain", "text", Some("all:"))), Kind::Text);
        assert_eq!(kind_of(&item("backup.bin", "application/octet-stream", "none", None)), Kind::Other);
        assert_eq!(word(&item("covers.rs", "text/x-rust", "text", Some("fn"))), "rs source");
    }

    #[test]
    fn a_picture_past_four_megabytes_with_no_cover_is_not_drawn() {
        let mut big = item("a.png", "image/png", "none", None);
        assert_eq!(kind_of(&big), Kind::Image);
        big.size = 4_000_000;
        assert_eq!(kind_of(&big), Kind::Other);
    }

    #[test]
    fn a_jpeg_says_its_size_in_its_first_frame() {
        // Start of image, a 16-byte APP0, then a baseline frame 3 high and 5 wide.
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10];
        bytes.extend([0; 14]);
        bytes.extend([0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x03, 0x00, 0x05, 0x03]);
        assert_eq!(jpeg_size(&bytes), Some((5, 3)));
        assert_eq!(jpeg_size(&bytes[..22]), None);
        assert_eq!(jpeg_size(b"GIF89a"), None);
        assert_eq!(ratio_of(5, 3), Some(5. / 3.));
        assert_eq!(ratio_of(100, 10), Some(2.6));
        assert_eq!(ratio_of(0, 10), None);
    }
}
