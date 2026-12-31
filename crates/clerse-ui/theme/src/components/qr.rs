use super::*;
use gpui::{Bounds, IntoElement, Pixels, Styled, canvas, fill, point, px, size};
use qrcodegen::{QrCode, QrCodeEcc};
use std::ops::Range;
use std::rc::Rc;

const UNEVEN_IS_UNREAD: Range<f32> = 1.0..4.0;

#[derive(PartialEq, Eq)]
struct Run {
    row: i32,
    cells: Range<i32>,
}

/// Without `Debug`: whoever has the link may find the way into the chat (ADR 0051).
#[derive(PartialEq, Eq)]
pub struct Qr {
    side: i32,
    runs: Vec<Run>,
}

impl Qr {
    pub fn of(link: &str) -> Option<Self> {
        let code = QrCode::encode_text(link, QrCodeEcc::Medium).ok()?;
        let side = code.size();
        let mut runs = vec![];
        for row in 0..side {
            let mut at = 0;
            while at < side {
                let from = at;
                while code.get_module(at, row) {
                    at += 1;
                }
                if at > from {
                    runs.push(Run {
                        row,
                        cells: from..at,
                    });
                }
                at += 1;
            }
        }
        Some(Self { side, runs })
    }

    fn dark_in_whole_pixels(&self, within: Bounds<f32>) -> impl Iterator<Item = Bounds<f32>> {
        let cell = match within.size.width / self.side as f32 {
            small if UNEVEN_IS_UNREAD.contains(&small) => small.floor(),
            cell => cell,
        };
        let from = within.center() - point(cell, cell) * (self.side as f32 / 2.);
        let x = move |n: i32| (from.x + n as f32 * cell).round();
        let y = move |n: i32| (from.y + n as f32 * cell).round();
        self.runs.iter().map(move |r| {
            let at = point(x(r.cells.start), y(r.row));
            let end = point(x(r.cells.end), y(r.row + 1));
            Bounds::new(at, size(end.x - at.x, end.y - at.y))
        })
    }
}

pub(super) fn qr_code(qr: Rc<Qr>, side: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, (), window, _| {
            let scale = window.scale_factor();
            let within = b.map(|v| f32::from(v) * scale);
            for d in qr.dark_in_whole_pixels(within) {
                window.paint_quad(fill(d.map(|v| px(v / scale)), color(QR_INK)));
            }
        },
    )
    .flex_none()
    .size(u(side))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str = "https://claude.ai/code/session_01AbCdEfGhIjKlMnOpQrStUv";

    fn read_back(qr: &Qr, at: (f32, f32), side: f32) -> Option<String> {
        let plate = (side * 246. / 198.).ceil() as usize;
        let edge = (plate as f32 - side) / 2.;
        let within = Bounds::new(point(edge + at.0, edge + at.1), size(side, side));
        let dark: Vec<_> = qr.dark_in_whole_pixels(within).collect();
        let inks = |x: usize, y: usize| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            dark.iter().any(|d| {
                let (from, to) = (d.origin, d.bottom_right());
                x > from.x && x < to.x && y > from.y && y < to.y
            })
        };
        let mut seen = rqrr::PreparedImage::prepare_from_greyscale(plate, plate, |x, y| {
            if inks(x, y) { 0x16 } else { 0xF0 }
        });
        let codes = seen.detect_grids();
        let [code] = &codes[..] else {
            return None;
        };
        Some(code.decode().ok()?.1)
    }

    #[test]
    fn the_code_reads_back_as_the_link_at_every_size_and_place() {
        let qr = Qr::of(LINK).unwrap();
        for side in [67., 89., 99., 118.8, 124., 131.4, 198., 247.5, 396.] {
            for at in [(0., 0.), (0.3, 0.7), (0.5, 0.5)] {
                let read = read_back(&qr, at, side);
                assert_eq!(read.as_deref(), Some(LINK), "{side} px at {at:?}");
            }
        }
    }

    #[test]
    fn another_link_gives_another_code() {
        assert!(Qr::of(LINK) != Qr::of("https://claude.ai/code/session_02"));
    }

    #[test]
    fn a_link_too_long_for_a_code_has_none() {
        assert!(Qr::of(&"x".repeat(5000)).is_none());
    }
}
