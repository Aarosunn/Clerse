//! Turning picked or pasted files into `turn.send` attachments (`PROTOCOL.md` "Attachments").
//! Pure apart from `read_file`: the daemon never opens a user path, so the client reads the bytes.

use base64::Engine;
use clerse_protocol::{AttachmentInput, AttachmentKind};
use clerse_theme::tokens::SENT_PICTURE;
use image::imageops::FilterType;
use std::path::Path;

/// The daemon's limits (`PROTOCOL.md`); checked here too so the chip can say why at once.
pub const MAX_ATTACHMENTS: usize = 20;
pub const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024;
pub const MAX_TEXT_BYTES: u64 = 256 * 1024;

/// Whether `path` names an image the daemon takes (by its extension).
pub fn is_image(path: &Path) -> bool {
    image_type(path).is_some()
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

/// An image the clipboard holds (`format` is its extension, "png"), as an attachment.
pub fn image_input(name: &str, media_type: &str, bytes: &[u8]) -> Result<AttachmentInput, String> {
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(format!("{name}: image over 5 MB"));
    }
    Ok(AttachmentInput {
        kind: AttachmentKind::Image,
        name: name.into(),
        media_type: Some(media_type.into()),
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

/// Read a file the user picked or dropped: an image by its extension, anything else as UTF-8 text.
pub fn read_file(path: &Path) -> Result<AttachmentInput, String> {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |f| f.to_string_lossy().into(),
    );
    let meta = std::fs::metadata(path).map_err(|e| format!("{name}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{name}: not a file"));
    }
    let limit = if image_type(path).is_some() {
        MAX_IMAGE_BYTES
    } else {
        MAX_TEXT_BYTES
    };
    if meta.len() > limit {
        return Err(format!("{name}: over {} KB", limit / 1024));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    match image_type(path) {
        Some(mt) => image_input(&name, mt, &bytes),
        None => Ok(AttachmentInput {
            kind: AttachmentKind::File,
            name: name.clone(),
            media_type: None,
            data: String::from_utf8(bytes)
                .map_err(|_| format!("{name}: not text or a known image"))?,
        }),
    }
}

/// The attachment's own size in bytes: an image's decoded bytes, not its base64 text (whose
/// length rounds every size up to a multiple of 3).
fn size(a: &AttachmentInput) -> usize {
    match a.kind {
        AttachmentKind::Image => {
            let pad = a.data.bytes().rev().take_while(|&c| c == b'=').count();
            (a.data.len() / 4 * 3).saturating_sub(pad)
        }
        _ => a.data.len(),
    }
}

/// What tells one attachment of a message from another: its name and size (artifact `addFiles`).
pub fn key(a: &AttachmentInput) -> (&str, usize) {
    (&a.name, size(a))
}

/// Side of a chip's thumbnail in pixels: its 18 design px on a 2x screen.
const THUMB_PX: u32 = 2 * clerse_theme::tokens::CHIP_THUMB as u32;

/// The picture in `data` (an image attachment's base64) as a square thumbnail, its middle filling
/// the square (CSS `object-fit: cover`) and turned as its camera says; `None` when it cannot be
/// read. Slow for a big photo: call it off the UI thread.
pub fn thumbnail(data: &str) -> Option<gpui::RenderImage> {
    let (whole, turn) = decoded(data)?;
    // Only the middle square is scaled: scaled whole, a thin picture would grow without bound.
    let (w, h) = (whole.width(), whole.height());
    let side = w.min(h);
    let small = whole
        .crop_imm((w - side) / 2, (h - side) / 2, side, side)
        .resize_exact(THUMB_PX, THUMB_PX, FilterType::Triangle);
    Some(turned(small, turn))
}

/// The picture in `data` for a message that was sent, whole, and the size it is drawn at (design
/// px): its own, or as much smaller as fits [`SENT_PICTURE`]. In pixels at most twice that, for a
/// 2x screen. `None` and slow as [`thumbnail`] is.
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

/// A `w` x `h` picture scaled down, never up, to fit [`SENT_PICTURE`]; a thin one keeps a pixel.
fn fit((w, h): (f32, f32)) -> (f32, f32) {
    let k = (SENT_PICTURE.0 / w).min(SENT_PICTURE.1 / h).min(1.);
    ((w * k).max(1.), (h * k).max(1.))
}

/// The picture in an image attachment's base64, and how its camera says to turn it.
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

/// `small` turned and ready to draw.
fn turned(mut small: image::DynamicImage, turn: image::metadata::Orientation) -> gpui::RenderImage {
    small.apply_orientation(turn);
    let mut pixels = small.into_rgba8();
    // gpui takes blue first.
    pixels.pixels_mut().for_each(|p| p.0.swap(0, 2));
    gpui::RenderImage::new(vec![image::Frame::new(pixels)])
}

/// Add `a` to `list`: `Ok(false)` when it is a copy (same [`key`]),
/// an error (for the status line) when the list is full.
pub fn push(list: &mut Vec<AttachmentInput>, a: AttachmentInput) -> Result<bool, String> {
    if list.iter().any(|b| key(b) == key(&a)) {
        return Ok(false);
    }
    if list.len() >= MAX_ATTACHMENTS {
        return Err(format!("at most {MAX_ATTACHMENTS} attachments"));
    }
    list.push(a);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(read_file(&bin).unwrap_err().contains("not text"));
        let big = dir.join("big.txt");
        std::fs::write(&big, vec![b'x'; MAX_TEXT_BYTES as usize + 1]).unwrap();
        assert!(read_file(&big).unwrap_err().contains("over 256 KB"));
        assert!(read_file(&dir).unwrap_err().contains("not a file"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_is_the_same_name_and_size_whatever_the_text() {
        let file = |n: &str, d: &str| AttachmentInput {
            kind: AttachmentKind::File,
            name: n.into(),
            media_type: None,
            data: d.into(),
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
        // R-B4: 100 and 101 bytes both encode to 136 base64 characters; the copy check compares
        // the image's own (decoded) size.
        let png = |n: usize| image_input("pasted.png", "image/png", &vec![7u8; n]).unwrap();
        assert_eq!(png(100).data.len(), png(101).data.len());
        let mut l = vec![];
        assert_eq!(push(&mut l, png(100)), Ok(true));
        assert_eq!(push(&mut l, png(101)), Ok(true), "another image");
        assert_eq!(push(&mut l, png(101)), Ok(false), "a copy");
    }

    /// A `w` x `h` PNG, red on its left quarter and blue elsewhere, as an attachment's base64.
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
        // In the third the red ends just where the square begins: none of it bleeds in. The last
        // is as thin as it gets.
        for (w, h) in [(300, 100), (12, 4), (400, 200), (1, 100_000)] {
            let t = thumbnail(&red_and_blue(w, h)).unwrap();
            let side = gpui::DevicePixels(THUMB_PX as i32);
            assert_eq!(t.size(0), gpui::size(side, side), "{w} x {h}");
            // Blue comes first; the red quarter is cut off.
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
            // A small one stays as it is; a wide and a tall one shrink to the box, sharp at 2x.
            ((64, 40), (64., 40.), device(64, 40)),
            ((880, 440), (220., 110.), device(440, 220)),
            ((200, 640), (50., 160.), device(100, 320)),
            // Between once and twice the box: no pixel is made up.
            ((352, 176), (220., 110.), device(352, 176)),
            ((1, 81_920), (1., 160.), device(1, 320)),
        ] {
            let (p, drawn) = picture(&red_and_blue(w, h)).unwrap();
            assert_eq!((drawn, p.size(0)), (size, pixels), "{w} x {h}");
        }
        // Whole: the red left quarter is there (blue comes first).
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
