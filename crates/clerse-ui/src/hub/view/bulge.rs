use super::Tx;
use super::sidebar::{bulge_element, row_icon_h};
use crate::hub::model::SideItem;
use clerse_theme::motion::{self, Tween};
use gpui::{App, IntoElement, RenderOnce, Styled, Window};
use std::{cell::Cell, rc::Rc};

#[derive(Debug, Clone, PartialEq)]
pub(super) struct BulgeRow {
    pub item: SideItem,
    pub label: String,
    pub count: Option<u32>,
    pub alert: bool,
    pub top: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct BulgeFrame {
    pub row: BulgeRow,
    pub leaving: bool,
    pub reveal: f32,
    pub top: f32,
    pub width: Option<f32>,
    pub ink: f32,
    pub moving: bool,
}

#[derive(Debug, Clone)]
pub(super) struct BulgeMotion {
    row: Option<BulgeRow>,
    open: bool,
    reveal: Tween,
    top: Tween,
    label: Tween,
    glide: Option<(f32, f64)>,
}

impl Default for BulgeMotion {
    fn default() -> Self {
        Self {
            row: None,
            open: false,
            reveal: Tween::at_rest(0.),
            top: Tween::at_rest(0.),
            label: Tween::at_rest(1.),
            glide: None,
        }
    }
}

impl BulgeMotion {
    pub(super) fn aim(&mut self, target: Option<BulgeRow>, natural: f32, now: f64) {
        let out = self.reveal.value(now);
        match target {
            Some(row) => {
                let showing = self.row.as_ref().filter(|_| out > 0.);
                match showing {
                    Some(old) if old.item != row.item => {
                        let width = self.width(natural, now).unwrap_or(natural);
                        self.glide = Some((width, now));
                        self.top.go(row.top, now, motion::BULGE_GLIDE);
                        self.label = Tween::at_rest(0.);
                        self.label.go(1., now, motion::BULGE_LABEL);
                    }
                    Some(_) => {
                        if row.top != self.top.target() {
                            self.top = Tween::at_rest(row.top);
                        }
                    }
                    None => {
                        self.top = Tween::at_rest(row.top);
                        self.label = Tween::at_rest(1.);
                        self.glide = None;
                    }
                }
                self.row = Some(row);
                self.open = true;
                self.reveal.go(1., now, motion::BULGE_OUT);
            }
            None if self.open => {
                self.open = false;
                self.reveal.go(0., now, motion::BULGE_BACK);
            }
            None => {}
        }
    }

    fn width(&self, natural: f32, now: f64) -> Option<f32> {
        let (from, at) = self.glide?;
        let e = motion::BULGE_GLIDE.at((now - at) as f32);
        (e < 1.).then_some(from + (natural - from) * e)
    }

    pub(super) fn frame(&self, natural: f32, now: f64) -> Option<BulgeFrame> {
        let row = self.row.clone()?;
        let reveal = self.reveal.value(now);
        let moving = self.reveal.running(now)
            || self.top.running(now)
            || self.label.running(now)
            || self.width(natural, now).is_some();
        if !self.open && !moving {
            return None;
        }
        Some(BulgeFrame {
            row,
            leaving: !self.open,
            reveal,
            top: self.top.value(now),
            width: self.width(natural, now),
            ink: self.label.value(now),
            moving,
        })
    }
}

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

    fn row(i: usize, top: f32) -> BulgeRow {
        BulgeRow {
            item: SideItem::Nav(i),
            label: "Recent".into(),
            count: None,
            alert: false,
            top,
        }
    }

    #[test]
    fn it_slides_out_over_240_ms_and_back_over_180() {
        if clerse_theme::motion::disabled() {
            return;
        }
        let mut m = BulgeMotion::default();
        assert_eq!(m.frame(100., 0.), None);
        m.aim(Some(row(0, 0.)), 0., 1000.);
        assert_eq!(m.frame(100., 1000.).unwrap().reveal, 0.);
        let half = m.frame(100., 1120.).unwrap();
        assert!(half.reveal > 0.5 && half.reveal < 1. && half.moving);
        let out = m.frame(100., 1240.).unwrap();
        assert_eq!((out.reveal, out.moving, out.leaving), (1., false, false));
        m.aim(None, 100., 2000.);
        let going = m.frame(100., 2090.).unwrap();
        assert!(going.leaving && going.reveal > 0.5, "{}", going.reveal);
        assert_eq!(m.frame(100., 2180.), None);
    }

    #[test]
    fn another_row_makes_it_glide_and_cross_fade_its_label() {
        if clerse_theme::motion::disabled() {
            return;
        }
        let mut m = BulgeMotion::default();
        m.aim(Some(row(0, 0.)), 0., 0.);
        m.aim(Some(row(1, 38.)), 100., 1000.);
        let start = m.frame(160., 1000.).unwrap();
        assert_eq!((start.top, start.ink, start.width), (0., 0., Some(100.)));
        let mid = m.frame(160., 1110.).unwrap();
        assert!(mid.top > 19. && mid.top < 38.);
        assert!(mid.width.unwrap() > 100. && mid.width.unwrap() < 160.);
        assert_eq!(mid.reveal, 1.);
        let end = m.frame(160., 1220.).unwrap();
        assert_eq!((end.top, end.ink, end.width), (38., 1., None));
        m.aim(Some(row(1, 20.)), 160., 2000.);
        assert_eq!(m.frame(160., 2000.).unwrap().top, 20.);
    }
}
