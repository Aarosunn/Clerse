//! Picked or pasted files as `turn.send` attachments (`PROTOCOL.md` "Attachments"). The daemon
//! never opens a user path, so the client reads the bytes.

use base64::Engine;
use clerse_protocol::{
    AttachmentInput, AttachmentKind, MAX_ATTACHMENT_NAME_CHARS, MAX_ATTACHMENT_TOTAL,
    MAX_TEXT_TOTAL,
};
pub use clerse_protocol::{MAX_ATTACHMENTS, MAX_IMAGE_BYTES, MAX_TEXT_BYTES};
use clerse_theme::components::{BEFORE_COUNT, PanelText};
use clerse_theme::tokens::SENT_PICTURE;
use image::imageops::FilterType;
use std::borrow::Cow;
use std::fmt;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Folder,
    TooBig { name: String, limit: u64 },
    TooMany,
    TooMuchText,
    TooMuch,
    NotText(String),
    NotAnImage(String),
    NoImages(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Refusal::Folder => folders_line(0).fmt(f),
            Refusal::TooBig { name, limit } => match limit / 1024 {
                kb @ ..1024 => write!(f, "{name} is over {kb} KB"),
                kb => write!(f, "{name} is over {} MB", kb / 1024),
            },
            Refusal::TooMany => write!(f, "A message takes at most {MAX_ATTACHMENTS} attachments"),
            Refusal::TooMuchText => {
                let mb = MAX_TEXT_TOTAL / 1024 / 1024;
                write!(f, "A message takes at most {mb} MB of text")
            }
            Refusal::TooMuch => {
                let mb = MAX_ATTACHMENT_TOTAL / 1024 / 1024;
                write!(f, "A message takes at most {mb} MB of attachments")
            }
            Refusal::NotText(name) => write!(f, "{name} is not text or a known image"),
            Refusal::NotAnImage(name) => write!(f, "{name} is not an image"),
            Refusal::NoImages(why) => why.fmt(f),
        }
    }
}

const PICKS_A_FILE: &str = "@";

fn folders_line(files: usize) -> String {
    let and_files = match files {
        0 => String::new(),
        1 => " and 1 file".into(),
        n => format!(" and {n} files"),
    };
    format!("Folders{and_files} can't be attached. Type {PICKS_A_FILE} to pick a file.")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotAttached {
    Refused(Refusal),
    Failed(String),
}

impl From<Refusal> for NotAttached {
    fn from(why: Refusal) -> Self {
        NotAttached::Refused(why)
    }
}

impl From<NotAttached> for String {
    fn from(why: NotAttached) -> Self {
        match why {
            NotAttached::Refused(why) => why.to_string(),
            NotAttached::Failed(why) => why,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropSays {
    Failure(String),
    Refused {
        words: String,
        key: Option<&'static str>,
    },
}

impl DropSays {
    pub fn of(missed: Vec<NotAttached>) -> Option<Self> {
        let all = missed.len();
        let (mut failed, mut refused) = (vec![], vec![]);
        for file in missed {
            match file {
                NotAttached::Failed(why) => failed.push(why),
                NotAttached::Refused(why) => refused.push(why),
            }
        }
        if let Some(why) = failed.first() {
            return Some(DropSays::Failure(with_more(why, all - 1)));
        }
        let first = refused.first()?;
        let files = refused.iter().filter(|r| **r != Refusal::Folder).count();
        let (words, key) = match files < all {
            true => (folders_line(files), Some(PICKS_A_FILE)),
            false => (with_more(first, files - 1), None),
        };
        Some(DropSays::Refused { words, key })
    }
}

fn with_more(first: impl fmt::Display, more: usize) -> String {
    match more {
        0 => first.to_string(),
        _ => format!("{first} (and {more} more not attached)"),
    }
}

fn is_image(path: &Path) -> bool {
    image_type(path).is_some()
}

pub(crate) fn name_of(path: &Path) -> Cow<'_, str> {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
}

fn image_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

pub fn image_input(name: &str, media_type: &str, bytes: &[u8]) -> Result<AttachmentInput, Refusal> {
    within(name, bytes.len() as u64, MAX_IMAGE_BYTES)?;
    Ok(AttachmentInput {
        kind: AttachmentKind::Image,
        name: name.into(),
        media_type: Some(media_type.into()),
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
        upload: None,
    })
}

fn within(name: &str, size: u64, limit: u64) -> Result<(), Refusal> {
    if size > limit {
        let name = name.into();
        return Err(Refusal::TooBig { name, limit });
    }
    Ok(())
}

pub fn read_for_message(
    path: &Path,
    images_only: bool,
    no_images: Option<&str>,
) -> Result<AttachmentInput, NotAttached> {
    if path.is_dir() {
        return Err(Refusal::Folder.into());
    }
    match (is_image(path), no_images) {
        (true, Some(why)) => Err(Refusal::NoImages(why.into()).into()),
        (false, _) if images_only => Err(Refusal::NotAnImage(name_of(path).into()).into()),
        _ => read_file(path),
    }
}

pub(crate) fn io_error_words(error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::NotFound && error.get_ref().is_none() {
        return "file not found".into();
    }

    let mut words = error.to_string();
    if let Some(code) = error.raw_os_error()
        && let Some(message) = words.strip_suffix(&format!(" (os error {code})"))
    {
        words.truncate(message.len());
    }
    words
}

pub fn read_file(path: &Path) -> Result<AttachmentInput, NotAttached> {
    let name = name_of(path);
    let failed = |error| NotAttached::Failed(format!("{name}: {}", io_error_words(&error)));
    let meta = std::fs::metadata(path).map_err(failed)?;
    if !meta.is_file() {
        return Err(NotAttached::Failed(format!("{name}: not a file")));
    }
    within(&name, meta.len(), limit_of(path))?;
    let bytes = std::fs::read(path).map_err(failed)?;
    input_of(path, bytes)
}

pub(crate) fn limit_of(path: &Path) -> u64 {
    match is_image(path) {
        true => MAX_IMAGE_BYTES,
        false => MAX_TEXT_BYTES,
    }
}

pub(crate) fn too_big(name: &str, limit: u64) -> String {
    let name = name.into();
    Refusal::TooBig { name, limit }.to_string()
}

pub(crate) fn input_of(path: &Path, bytes: Vec<u8>) -> Result<AttachmentInput, NotAttached> {
    let name = name_of(path);
    if let Some(mt) = image_type(path) {
        return Ok(image_input(&name, mt, &bytes)?);
    }
    Ok(AttachmentInput {
        kind: AttachmentKind::File,
        name: name.to_string(),
        media_type: None,
        data: String::from_utf8(bytes).map_err(|_| Refusal::NotText(name.into()))?,
        upload: None,
    })
}

pub struct TerminalText {
    pub command: String,
    pub lines: usize,
    pub left_out: usize,
    pub text: String,
}

impl TerminalText {
    fn name(&self) -> String {
        let s = if self.lines == 1 { "" } else { "s" };
        let mut count = format!("{} line{s}", self.lines);
        if self.left_out > 0 {
            count += &format!(", {} left out", self.left_out);
        }
        let words = self.command.split_whitespace().collect::<Vec<_>>();
        let command = words.join(" ").replace(char::is_control, "");
        if command.is_empty() {
            return count;
        }
        let room = MAX_ATTACHMENT_NAME_CHARS - (BEFORE_COUNT.chars().count() + count.len());
        let command = match command.char_indices().nth(room) {
            None => command,
            Some(_) => command.chars().take(room - 1).chain(['\u{2026}']).collect(),
        };
        format!("{command}{BEFORE_COUNT}{count}")
    }

    pub fn into_input(self) -> Result<AttachmentInput, Refusal> {
        let name = self.name();
        within(&name, self.text.len() as u64, MAX_TEXT_BYTES)?;
        Ok(AttachmentInput {
            kind: AttachmentKind::File,
            name,
            media_type: None,
            data: self.text,
            upload: None,
        })
    }
}

pub fn panel_text(data: &str) -> PanelText {
    if data.is_empty() {
        return PanelText::Says("This file is empty".into());
    }
    let shown = crate::terminal_text::shown(data);
    PanelText::Lines(shown.lines().map(|line| line.to_string().into()).collect())
}

fn size(a: &AttachmentInput) -> usize {
    match a.kind {
        AttachmentKind::Image => {
            let pad = a.data.bytes().rev().take_while(|&c| c == b'=').count();
            (a.data.len() / 4 * 3).saturating_sub(pad)
        }
        _ => a.data.len(),
    }
}

pub fn key(a: &AttachmentInput) -> (&str, usize) {
    (&a.name, size(a))
}

const THUMB_PX: u32 = 2 * clerse_theme::tokens::CHIP_THUMB as u32;

pub fn thumbnail(data: &str) -> Option<gpui::RenderImage> {
    let (whole, turn) = decoded(data)?;
    let (w, h) = (whole.width(), whole.height());
    let side = w.min(h);
    let small = whole
        .crop_imm((w - side) / 2, (h - side) / 2, side, side)
        .resize_exact(THUMB_PX, THUMB_PX, FilterType::Triangle);
    Some(turned(small, turn))
}

pub fn picture(data: &str) -> Option<(gpui::RenderImage, (f32, f32))> {
    use image::metadata::Orientation as O;
    let (whole, turn) = decoded(data)?;
    let (w, h) = (whole.width(), whole.height());
    let on_side = matches!(
        turn,
        O::Rotate90 | O::Rotate270 | O::Rotate90FlipH | O::Rotate270FlipH
    );
    let swap = |(a, b): (f32, f32)| if on_side { (b, a) } else { (a, b) };
    let size = fit(swap((w as f32, h as f32)));
    let (sw, sh) = swap(size);
    let (pw, ph) = (
        ((2. * sw).round() as u32).min(w),
        ((2. * sh).round() as u32).min(h),
    );
    let small = match (pw, ph) == (w, h) {
        true => whole,
        false => whole.resize_exact(pw.max(1), ph.max(1), FilterType::Triangle),
    };
    Some((turned(small, turn), size))
}

fn fit((w, h): (f32, f32)) -> (f32, f32) {
    let k = (SENT_PICTURE.0 / w).min(SENT_PICTURE.1 / h).min(1.);
    ((w * k).max(1.), (h * k).max(1.))
}

fn decoded(data: &str) -> Option<(image::DynamicImage, image::metadata::Orientation)> {
    use image::ImageDecoder;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    let mut decoder = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let turn = (decoder.orientation()).unwrap_or(image::metadata::Orientation::NoTransforms);
    Some((image::DynamicImage::from_decoder(decoder).ok()?, turn))
}

fn turned(mut small: image::DynamicImage, turn: image::metadata::Orientation) -> gpui::RenderImage {
    small.apply_orientation(turn);
    let mut pixels = small.into_rgba8();
    // `gpui::RenderImage` holds BGRA.
    pixels.pixels_mut().for_each(|p| p.0.swap(0, 2));
    gpui::RenderImage::new(vec![image::Frame::new(pixels)])
}

pub fn push(list: &mut Vec<AttachmentInput>, a: AttachmentInput) -> Result<bool, String> {
    add(list, a).map_err(|why| why.to_string())
}

pub fn add(list: &mut Vec<AttachmentInput>, a: AttachmentInput) -> Result<bool, Refusal> {
    match list.iter().any(|b| key(b) == key(&a)) {
        true => Ok(false),
        false => add_new(list, a),
    }
}

pub fn add_text(list: &mut Vec<AttachmentInput>, a: AttachmentInput) -> Result<bool, Refusal> {
    match list.contains(&a) {
        true => Ok(false),
        false => add_new(list, a),
    }
}

fn add_new(list: &mut Vec<AttachmentInput>, a: AttachmentInput) -> Result<bool, Refusal> {
    if list.len() >= MAX_ATTACHMENTS {
        return Err(Refusal::TooMany);
    }
    let is_text = |a: &&AttachmentInput| a.kind != AttachmentKind::Image;
    let all = || list.iter().chain([&a]);
    if all().filter(is_text).map(size).sum::<usize>() as u64 > MAX_TEXT_TOTAL {
        return Err(Refusal::TooMuchText);
    }
    if all().map(size).sum::<usize>() as u64 > MAX_ATTACHMENT_TOTAL {
        return Err(Refusal::TooMuch);
    }
    list.push(a);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attachment_file_errors_use_plain_words() {
        let dir = tempfile::tempdir().unwrap();
        let missing = std::fs::metadata(dir.path().join("gone.txt")).unwrap_err();
        let system = std::io::Error::from_raw_os_error(rustix::io::Errno::NOTDIR.raw_os_error());
        let system_text = system.to_string();
        let (system_words, _) = system_text.rsplit_once(" (").unwrap();
        let custom_text = "custom message (os error 2)";
        let custom = std::io::Error::new(std::io::ErrorKind::NotFound, custom_text);

        assert_eq!(
            [&missing, &system, &custom].map(io_error_words),
            ["file not found", system_words, custom_text],
        );
    }

    #[test]
    fn files_become_text_or_images_and_limits_say_why() {
        let dir = std::env::temp_dir().join(format!("clerse-attach-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let txt = dir.join("a.rs");
        std::fs::write(&txt, "fn main() {}").unwrap();
        let a = read_file(&txt).unwrap();
        assert_eq!(
            (a.kind, a.name.as_str(), a.data.as_str()),
            (AttachmentKind::File, "a.rs", "fn main() {}")
        );
        let png = dir.join("p.PNG");
        std::fs::write(&png, [0x89, b'P', b'N', b'G']).unwrap();
        let i = read_file(&png).unwrap();
        assert_eq!(
            (i.kind, i.media_type.as_deref(), i.data.as_str()),
            (AttachmentKind::Image, Some("image/png"), "iVBORw==")
        );
        let bin = dir.join("b.bin");
        std::fs::write(&bin, [0xff, 0xfe, 0x00]).unwrap();
        let said = |path: &Path| String::from(read_file(path).unwrap_err());
        assert!(said(&bin).contains("not text"));
        let big = dir.join("big.txt");
        std::fs::write(&big, vec![b'x'; MAX_TEXT_BYTES as usize + 1]).unwrap();
        assert!(said(&big).contains("over 256 KB"));
        assert!(said(&dir).contains("not a file"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_message_takes_no_more_than_the_daemon_does() {
        let text = |i: usize, size: u64| AttachmentInput {
            kind: AttachmentKind::File,
            name: format!("{i}.rs"),
            media_type: None,
            data: "x".repeat(size as usize),
            upload: None,
        };
        let mut list = vec![];
        for i in 0..4 {
            assert_eq!(add(&mut list, text(i, MAX_TEXT_BYTES)), Ok(true));
        }
        for add in [add, add_text] {
            assert_eq!(add(&mut list, text(4, 1)), Err(Refusal::TooMuchText));
        }
        let picture = |i: usize, size: u64| {
            let bytes = vec![0; size as usize];
            image_input(&format!("{i}.png"), "image/png", &bytes).unwrap()
        };
        for i in 5..8 {
            assert_eq!(add(&mut list, picture(i, MAX_IMAGE_BYTES)), Ok(true));
        }
        let left = MAX_IMAGE_BYTES - MAX_TEXT_TOTAL;
        let over = add(&mut list, picture(8, left + 1)).unwrap_err();
        assert_eq!(
            over.to_string(),
            "A message takes at most 20 MB of attachments"
        );
        assert_eq!(list.len(), 7);
        assert_eq!(add(&mut list, picture(8, left)), Ok(true));
    }

    #[test]
    fn a_copy_is_the_same_name_and_size_whatever_the_text() {
        let file = |n: &str, d: &str| AttachmentInput {
            kind: AttachmentKind::File,
            name: n.into(),
            media_type: None,
            data: d.into(),
            upload: None,
        };
        let mut l = vec![];
        assert_eq!(push(&mut l, file("a.txt", "one")), Ok(true));
        assert_eq!(push(&mut l, file("a.txt", "two")), Ok(false), "same size");
        assert_eq!(push(&mut l, file("a.txt", "three")), Ok(true), "other size");
        assert_eq!(push(&mut l, file("b.txt", "one")), Ok(true), "other name");
        assert_eq!(l.len(), 3);
    }

    #[test]
    fn two_pasted_images_one_byte_apart_are_not_copies() {
        let png = |n: usize| image_input("pasted.png", "image/png", &vec![7u8; n]).unwrap();
        assert_eq!(png(100).data.len(), png(101).data.len());
        let mut l = vec![];
        assert_eq!(push(&mut l, png(100)), Ok(true));
        assert_eq!(push(&mut l, png(101)), Ok(true), "another image");
        assert_eq!(push(&mut l, png(101)), Ok(false), "a copy");
    }

    fn red_and_blue(w: u32, h: u32) -> String {
        let px = |x, _| {
            image::Rgb(if x < w / 4 {
                [255u8, 0, 0]
            } else {
                [0, 0, 255]
            })
        };
        let mut png = std::io::Cursor::new(vec![]);
        image::RgbImage::from_fn(w, h, px)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        image_input("p.png", "image/png", png.get_ref())
            .unwrap()
            .data
    }

    #[test]
    fn a_thumbnail_is_the_middle_of_the_picture_at_chip_size() {
        for (w, h) in [(300, 100), (12, 4), (400, 200), (1, 100_000)] {
            let t = thumbnail(&red_and_blue(w, h)).unwrap();
            let side = gpui::DevicePixels(THUMB_PX as i32);
            assert_eq!(t.size(0), gpui::size(side, side), "{w} x {h}");
            let first = &t.as_bytes(0).unwrap()[..4];
            assert_eq!(first, [255, 0, 0, 255], "{w} x {h}");
        }
    }

    #[test]
    fn a_broken_picture_has_no_thumbnail() {
        assert!(thumbnail("iVBORw==").is_none(), "a header only");
        assert!(thumbnail("not base64").is_none());
        assert!(picture("iVBORw==").is_none() && picture("not base64").is_none());
    }

    #[test]
    fn a_sent_picture_is_whole_no_bigger_than_it_is_and_within_its_box() {
        let device = |w: i32, h: i32| gpui::size(gpui::DevicePixels(w), gpui::DevicePixels(h));
        for ((w, h), size, pixels) in [
            ((64, 40), (64., 40.), device(64, 40)),
            ((880, 440), (220., 110.), device(440, 220)),
            ((200, 640), (50., 160.), device(100, 320)),
            ((352, 176), (220., 110.), device(352, 176)),
            ((1, 81_920), (1., 160.), device(1, 320)),
        ] {
            let (p, drawn) = picture(&red_and_blue(w, h)).unwrap();
            assert_eq!((drawn, p.size(0)), (size, pixels), "{w} x {h}");
        }
        let (p, _) = picture(&red_and_blue(400, 200)).unwrap();
        assert_eq!(p.as_bytes(0).unwrap()[..4], [0, 0, 255, 255]);
    }

    #[test]
    fn images_are_known_by_extension() {
        assert!(is_image(Path::new("/x/p.PNG")) && is_image(Path::new("a.jpeg")));
        assert!(!is_image(Path::new("notes.txt")) && !is_image(Path::new("png")));
    }

    #[test]
    fn push_skips_copies_and_stops_at_the_limit() {
        let one = |n: &str| AttachmentInput {
            kind: AttachmentKind::Note,
            name: n.into(),
            media_type: None,
            data: "x".into(),
            upload: None,
        };
        let mut l = vec![];
        push(&mut l, one("a")).unwrap();
        push(&mut l, one("a")).unwrap();
        assert_eq!(l.len(), 1);
        for i in 0..MAX_ATTACHMENTS {
            let _ = push(&mut l, one(&format!("n{i}")));
        }
        assert!(push(&mut l, one("late")).is_err());
        assert_eq!(l.len(), MAX_ATTACHMENTS);
    }
}
