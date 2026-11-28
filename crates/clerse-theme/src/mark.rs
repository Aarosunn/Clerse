//! The Clerse mark: one painter for every place it appears (rail, menu top bar, splash), and the
//! hook its launch animation drives.
//!
//! Outlines come from [`crate::mark_data`] (generated from the owner's SVG): a square box of
//! [-1, 1] about (0, 0), y down. Board rules: grey in the app, brick only on the splash.

use gpui::{
    App, Hsla, IntoElement, PathBuilder, Rems, RenderOnce, Styled, Window, canvas, point, px,
};

use crate::mark_data::{BODY, PANE};
use crate::tokens::{BRICK, CREAM, color};

pub type Pt = [f32; 2];

/// One frame of the mark: outlines that replace BODY and PANE (same units).
#[derive(Clone, Debug, PartialEq)]
pub struct MarkPose {
    pub body: Vec<Pt>,
    pub pane: Vec<Pt>,
}

impl MarkPose {
    /// The finished mark.
    pub fn rest() -> Self {
        MarkPose {
            body: BODY.to_vec(),
            pane: PANE.to_vec(),
        }
    }
}

/// How long the launch animation runs, seconds. ponytail: placeholder until the owner approves
/// the real motion; it and [`launch_pose`] are the only things to change.
pub const LAUNCH_SECS: f32 = 1.0;

/// The mark `seconds` into the launch animation. For now the finished outlines at every time.
pub fn launch_pose(_seconds: f32) -> MarkPose {
    MarkPose::rest()
}

/// The mark, `size` square. Defaults: brick body, cream pane, at rest.
#[derive(IntoElement, Clone)]
pub struct Mark {
    size: Rems,
    body: Hsla,
    pane: Hsla,
    pose: Option<MarkPose>,
}

/// The mark painted in a `size` square (the [-1, 1] box fills it). One drawing at every size.
pub fn mark(size: Rems) -> Mark {
    Mark {
        size,
        body: color(BRICK),
        pane: color(CREAM),
        pose: None,
    }
}

impl Mark {
    pub fn body(mut self, c: Hsla) -> Self {
        self.body = c;
        self
    }
    pub fn pane(mut self, c: Hsla) -> Self {
        self.pane = c;
        self
    }
    /// One colour for body and pane (the grey app mark).
    pub fn mono(self, c: Hsla) -> Self {
        self.body(c).pane(c)
    }
    /// Draw these outlines instead of the resting ones (an animation frame).
    pub fn pose(mut self, pose: Option<MarkPose>) -> Self {
        self.pose = pose;
        self
    }
}

impl RenderOnce for Mark {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let size = self.size;
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let k = f32::from(bounds.size.width.min(bounds.size.height)) / 2.;
                let c = bounds.center();
                let at = |p: &Pt| point(c.x + px(p[0] * k), c.y + px(p[1] * k));
                let fill = |outline: &[Pt], col: Hsla, window: &mut Window| {
                    let Some((first, rest)) = outline.split_first() else {
                        return;
                    };
                    let mut b = PathBuilder::fill();
                    b.move_to(at(first));
                    for p in rest {
                        b.line_to(at(p));
                    }
                    b.close();
                    if let Ok(path) = b.build() {
                        window.paint_path(path, col);
                    }
                };
                match &self.pose {
                    Some(p) => {
                        fill(&p.body, self.body, window);
                        fill(&p.pane, self.pane, window);
                    }
                    None => {
                        fill(&BODY, self.body, window);
                        fill(&PANE, self.pane, window);
                    }
                }
            },
        )
        .size(size)
        .flex_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_fit_the_box_and_launch_ends_at_rest() {
        for p in BODY.iter().chain(PANE.iter()) {
            assert!(p[0].abs() <= 1. && p[1].abs() <= 1., "{p:?}");
        }
        assert_eq!(launch_pose(LAUNCH_SECS), MarkPose::rest());
    }
}
