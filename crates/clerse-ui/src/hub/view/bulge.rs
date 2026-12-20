//! The icon sidebar's bulge (`ux-menu.css` `.cm-ext`, `ux-menu.js` `extShow`): one element for
//! every row. It slides out of the sidebar, glides to the next row while the pointer (or the
//! keyboard) moves on, and slides back in when it leaves.

use super::Tx;
use super::sidebar::{bulge_element, row_icon_h};
use crate::hub::model::SideItem;
use clerse_theme::motion::{self, Tween};
use gpui::{App, IntoElement, RenderOnce, Styled, Window};
use std::{cell::Cell, rc::Rc};

/// What the bulge shows, and where: the row, its label and count, and its top in the icon list's
/// coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct BulgeRow {
    pub item: SideItem,
    pub label: String,
    pub count: Option<u32>,
    pub alert: bool,
    pub top: f32,
}

/// One frame of the bulge.
#[derive(Debug, Clone, PartialEq)]
pub struct BulgeFrame {
    pub row: BulgeRow,
    /// It is going back: it takes no pointer.
    pub leaving: bool,
    /// How much of its width is out.
    pub reveal: f32,
    pub top: f32,
    /// The width it glides at (None: its own).
    pub width: Option<f32>,
    pub ink: f32,
    pub moving: bool,
}

#[derive(Debug, Clone)]
pub struct BulgeMotion {
    row: Option<BulgeRow>,
    open: bool,
    reveal: Tween,
    top: Tween,
    label: Tween,
    /// The width it had when it set off for another row, and when.
    glide: Option<(f32, f64)>,
}

impl Default for BulgeMotion {
    fn default() -> Self {
        Self {
            row: None,
            open: false,
            reveal: Tween::new(0.),
            top: Tween::new(0.),
            label: Tween::new(1.),
            glide: None,
        }
    }
}

impl BulgeMotion {
    fn reveal_curve(&self) -> (u64, fn(f32) -> f32) {
        if self.open {
            (motion::BULGE_OPEN_MS, motion::ease_drawer_in)
        } else {
            (motion::BULGE_CLOSE_MS, motion::ease_drawer_out)
        }
    }

    /// The row that should be open now (None: none). `natural` is the open bulge's own width.
    pub fn aim(&mut self, target: Option<BulgeRow>, natural: f32, now: f64) {
        let (ms, ease) = self.reveal_curve();
        let out = self.reveal.value(now, ms, ease);
        match target {
            Some(row) => {
                let showing = self.row.as_ref().filter(|_| out > 0.);
                match showing {
                    // Out already: it glides over.
                    Some(old) if old.item != row.item => {
                        let (ms, ease) = (motion::BULGE_GLIDE_MS, motion::ease_drawer_in);
                        let width = self.width(natural, now).unwrap_or(natural);
                        self.glide = Some((width, now));
                        self.top.retarget(row.top, now, ms, ease);
                        self.label = Tween::new(0.);
                        self.label
                            .retarget(1., now, motion::BULGE_LABEL_MS, motion::ease_hub_out);
                    }
                    // The same row, moved by a scroll or a layout: it stays on it.
                    Some(_) => {
                        if row.top != self.top.target() {
                            self.top = Tween::new(row.top);
                        }
                    }
                    None => {
                        self.top = Tween::new(row.top);
                        self.label = Tween::new(1.);
                        self.glide = None;
                    }
                }
                self.row = Some(row);
                self.open = true;
                let (ms, ease) = self.reveal_curve();
                self.reveal.retarget(1., now, ms, ease);
            }
            None if self.open => {
                self.reveal = Tween::new(out);
                self.open = false;
                let (ms, ease) = self.reveal_curve();
                self.reveal.retarget(0., now, ms, ease);
            }
            None => {}
        }
    }

    fn width(&self, natural: f32, now: f64) -> Option<f32> {
        let (from, at) = self.glide?;
        let t = ((now - at) / motion::BULGE_GLIDE_MS as f64) as f32;
        (t < 1.).then(|| from + (natural - from) * motion::ease_drawer_in(t))
    }

    /// What to draw at `now`; None once it has gone back in.
    pub fn frame(&self, natural: f32, now: f64) -> Option<BulgeFrame> {
        let row = self.row.clone()?;
        let (ms, ease) = self.reveal_curve();
        let reveal = self.reveal.value(now, ms, ease);
        let moving = self.reveal.running(now, ms)
            || self.top.running(now, motion::BULGE_GLIDE_MS)
            || self.label.running(now, motion::BULGE_LABEL_MS)
            || self.width(natural, now).is_some();
        if !self.open && !moving {
            return None;
        }
        Some(BulgeFrame {
            row,
            leaving: !self.open,
            reveal,
            top: self
                .top
                .value(now, motion::BULGE_GLIDE_MS, motion::ease_drawer_in),
            width: self.width(natural, now),
            ink: self
                .label
                .value(now, motion::BULGE_LABEL_MS, motion::ease_hub_out),
            moving,
        })
    }
}

/// The bulge as an element, keeping its [`BulgeMotion`] in the window. Drawn whenever the icon
/// sidebar is, so it can close after its row lets go.
#[derive(IntoElement)]
pub(super) struct Bulge {
    pub target: Option<BulgeRow>,
    pub tx: Tx,
}

impl RenderOnce for Bulge {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("menu-bulge-motion", cx, |_, _| {
            (BulgeMotion::default(), Rc::new(Cell::new(0_f32)))
        });
        let natural = state.read(cx).1.clone();
        // A sheet covers the sidebar: it is gone at once, not sliding under the dim.
        if self.tx.covered {
            state.update(cx, |(m, _), _| *m = BulgeMotion::default());
        }
        let frame = if motion::disabled() {
            self.target.map(|row| BulgeFrame {
                top: row.top,
                row,
                leaving: false,
                reveal: 1.,
                width: None,
                ink: 1.,
                moving: false,
            })
        } else {
            let now = motion::now_ms();
            state.update(cx, |(m, natural), _| {
                m.aim(self.target, natural.get(), now);
                m.frame(natural.get(), now)
            })
        };
        if frame.as_ref().is_some_and(|f| f.moving) {
            window.request_animation_frame();
        }
        match frame {
            Some(f) => bulge_element(f, natural, &self.tx),
            None => gpui::div()
                .h(row_icon_h())
                .w_0()
                .absolute()
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(i: usize, top: f32) -> Option<BulgeRow> {
        Some(BulgeRow {
            item: SideItem::Nav(i),
            label: "Recent".into(),
            count: None,
            alert: false,
            top,
        })
    }

    #[test]
    fn it_slides_out_over_240_ms_and_back_over_180() {
        let mut m = BulgeMotion::default();
        assert_eq!(m.frame(100., 0.), None);
        m.aim(row(0, 0.), 0., 1000.);
        assert_eq!(m.frame(100., 1000.).unwrap().reveal, 0.);
        let half = m.frame(100., 1120.).unwrap();
        assert!(half.reveal > 0.5 && half.reveal < 1. && half.moving);
        let out = m.frame(100., 1240.).unwrap();
        assert_eq!((out.reveal, out.moving, out.leaving), (1., false, false));
        m.aim(None, 100., 2000.);
        let going = m.frame(100., 2090.).unwrap();
        // ease-in: still mostly out halfway through.
        assert!(going.leaving && going.reveal > 0.5, "{}", going.reveal);
        assert_eq!(m.frame(100., 2180.), None);
    }

    #[test]
    fn another_row_makes_it_glide_and_cross_fade_its_label() {
        let mut m = BulgeMotion::default();
        m.aim(row(0, 0.), 0., 0.);
        m.aim(row(1, 38.), 100., 1000.);
        let start = m.frame(160., 1000.).unwrap();
        assert_eq!((start.top, start.ink, start.width), (0., 0., Some(100.)));
        let mid = m.frame(160., 1110.).unwrap();
        assert!(mid.top > 19. && mid.top < 38.);
        assert!(mid.width.unwrap() > 100. && mid.width.unwrap() < 160.);
        assert_eq!(mid.reveal, 1.);
        let end = m.frame(160., 1220.).unwrap();
        assert_eq!((end.top, end.ink, end.width), (38., 1., None));
        // A scroll under the same row does not glide.
        m.aim(row(1, 20.), 160., 2000.);
        assert_eq!(m.frame(160., 2000.).unwrap().top, 20.);
    }
}
