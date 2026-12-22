//! gpui builds only the picture formats it can name (`crates/vendor/gpui/Cargo.toml`), not every
//! format of the `image` crate: each of them still loads (SVG has its own renderer).

use gpui::{Image, ImageFormat};

/// One red pixel, written by the `image` crate (the formats this crate builds itself).
fn written(format: image::ImageFormat) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(1, 1, image::Rgb([255, 0, 0]))
        .write_to(&mut bytes, format)
        .unwrap();
    bytes.into_inner()
}

fn shorts(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn longs(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// One red pixel as a 24-bit bitmap.
fn bmp() -> Vec<u8> {
    [
        b"BM".to_vec(),
        longs(&[58, 0, 54]),        // file size, reserved, where the pixels start
        longs(&[40, 1, 1]),         // header size, width, height
        shorts(&[1, 24]),           // planes, bits per pixel
        longs(&[0, 4, 0, 0, 0, 0]), // not compressed, 4 bytes of pixels
        vec![0, 0, 255, 0],         // blue, green, red, padding
    ]
    .concat()
}

/// One red pixel as an uncompressed TIFF: a header, nine tags, the three depths, the pixel.
fn tiff() -> Vec<u8> {
    let short = |tag, value| [shorts(&[tag, 3]), longs(&[1, value])].concat();
    let long = |tag, value| [shorts(&[tag, 4]), longs(&[1, value])].concat();
    [
        b"II*\0".to_vec(),
        longs(&[8]), // where the tags start
        shorts(&[9]),
        short(256, 1),                                  // width
        short(257, 1),                                  // height
        [shorts(&[258, 3]), longs(&[3, 122])].concat(), // bits per sample: three, at byte 122
        short(259, 1),                                  // not compressed
        short(262, 2),                                  // RGB
        long(273, 128),                                 // the pixel, at byte 128
        short(277, 3),                                  // samples per pixel
        short(278, 1),                                  // rows per strip
        long(279, 3),                                   // bytes of pixels
        longs(&[0]),                                    // no further picture
        shorts(&[8, 8, 8]),
        vec![255, 0, 0],
    ]
    .concat()
}

#[gpui::test]
fn every_picture_format_of_gpui_loads(cx: &mut gpui::TestAppContext) {
    for (format, bytes) in [
        (ImageFormat::Png, written(image::ImageFormat::Png)),
        (ImageFormat::Jpeg, written(image::ImageFormat::Jpeg)),
        (ImageFormat::Webp, written(image::ImageFormat::WebP)),
        (ImageFormat::Gif, written(image::ImageFormat::Gif)),
        (ImageFormat::Bmp, bmp()),
        (ImageFormat::Tiff, tiff()),
    ] {
        let picture = Image::from_bytes(format, bytes)
            .to_image_data(cx.update(|cx| cx.svg_renderer()))
            .unwrap_or_else(|e| panic!("{format:?}: {e}"));
        assert_eq!(picture.size(0).width.0, 1, "{format:?}");
        // Blue, green, red, alpha; JPEG may miss the red by a little.
        let pixel = picture.as_bytes(0).unwrap();
        assert!(
            pixel.len() == 4 && pixel[0] < 4 && pixel[1] < 4 && pixel[2] > 251 && pixel[3] == 255,
            "{format:?}: {pixel:?}"
        );
    }
}
