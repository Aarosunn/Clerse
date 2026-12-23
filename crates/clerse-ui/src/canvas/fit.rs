//! Sizes in design px of the window.

use super::camera::MARGIN;
use crate::canvas::scene::Rect;
use clerse_theme::tokens::{FRAME_THICKNESS, FRAME_TOP, RAIL_WIDTH};

pub const DESIGN_W: f32 = 1600.;
pub const DESIGN_H: f32 = 1000.;
pub const MIN_W: f32 = 760.;
pub const MIN_H: f32 = 552.;

/// Window px.
pub fn canvas_rect(w: f32, h: f32) -> Rect {
    Rect {
        x: RAIL_WIDTH,
        y: FRAME_TOP,
        w: w - RAIL_WIDTH - FRAME_THICKNESS,
        h: h - 2. * FRAME_TOP,
    }
}

pub const FIT_MIN_ZOOM: f32 = 0.6;

/// The mockups' composition, centred in `c`.
pub fn initial_camera(c: Rect) -> ((f32, f32), f32) {
    let d = canvas_rect(DESIGN_W, DESIGN_H);
    let zoom = (c.w / d.w).min(c.h / d.h).clamp(FIT_MIN_ZOOM, 1.);
    let pan = (
        c.x + c.w / 2. - zoom * (d.x + d.w / 2.),
        c.y + c.h / 2. - zoom * (d.y + d.h / 2.),
    );
    (pan, zoom)
}

pub fn recentre(pan: (f32, f32), old: Rect, new: Rect) -> (f32, f32) {
    (
        pan.0 + (new.x + new.w / 2.) - (old.x + old.w / 2.),
        pan.1 + (new.y + new.h / 2.) - (old.y + old.h / 2.),
    )
}

pub const POPOUT_LEN: f32 = 500.;
pub const BAR_LEN: f32 = 300.;
pub const CRUMB_DEPTH: f32 = 40.;
pub const BAR_DEPTH: f32 = 44.;
pub const MAP_W: f32 = 250.;
pub const MAP_H: f32 = 148.;
pub const MAP_MIN_W: f32 = 170.;
pub const MAP_TAB_W: f32 = 76.;
pub const MAP_TAB_H: f32 = 44.;
const POPOUT_GAP: f32 = 24.;
const NOTICE_MIN_W: f32 = 400.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapAsk {
    Open,
    Folded,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MapFit {
    Open {
        w: f32,
    },
    /// Folded, or no room for the map.
    Tab,
    /// Full screen, or no room for the tab.
    None,
}

impl MapFit {
    pub fn size(self) -> Option<(f32, f32)> {
        match self {
            MapFit::Open { w } => Some((w, MAP_H)),
            MapFit::Tab => Some((MAP_TAB_W, MAP_TAB_H)),
            MapFit::None => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Popouts {
    pub crumb_len: f32,
    pub bar_len: f32,
    pub minimap: MapFit,
}

pub fn popouts(c: Rect, map: MapAsk) -> Popouts {
    let room = c.w - 2. * POPOUT_GAP;
    let crumb_len = POPOUT_LEN.min(room);
    let bar_len = BAR_LEN.min(room);
    let beside_bar = c.w / 2. - bar_len / 2. - POPOUT_GAP;
    let w = MAP_W.min(beside_bar);
    let tall_enough = CRUMB_DEPTH + POPOUT_GAP + MAP_H <= c.h / 2.;
    let minimap = match map {
        MapAsk::Hidden => MapFit::None,
        MapAsk::Open if w >= MAP_MIN_W && tall_enough => MapFit::Open { w },
        _ if beside_bar >= MAP_TAB_W => MapFit::Tab,
        _ => MapFit::None,
    };
    Popouts {
        crumb_len,
        bar_len,
        minimap,
    }
}

/// Where a notice of width `most` stands, at the bottom: beside the bar, where the first view leaves
/// the canvas free, or above it when that is too narrow.
pub fn notice_room(c: Rect, most: f32) -> Rect {
    let beside_bar = popout_start(c, popouts(c, MapAsk::Hidden).bar_len) - 2. * MARGIN;
    let (w, x, depth) = match beside_bar >= NOTICE_MIN_W {
        true => (most.min(beside_bar), MARGIN, 0.),
        false => {
            let w = most.min(c.w - 2. * MARGIN);
            (w, popout_start(c, w), BAR_DEPTH)
        }
    };
    Rect {
        x: c.x + x,
        y: c.y,
        w,
        h: c.h - depth - MARGIN,
    }
}

/// From the canvas's left edge.
pub fn popout_start(c: Rect, len: f32) -> f32 {
    c.w / 2. - len / 2.
}

pub fn on_popout(c: Rect, p: Popouts, x: f32, y: f32) -> bool {
    let across = |len: f32| {
        let x0 = c.x + popout_start(c, len);
        x0 <= x && x < x0 + len
    };
    let (top, bottom) = (y - c.y, c.y + c.h - y);
    (top < CRUMB_DEPTH && across(p.crumb_len))
        || (bottom <= BAR_DEPTH && across(p.bar_len))
        || p.minimap
            .size()
            .is_some_and(|(w, h)| bottom <= h && x >= c.x + c.w - w)
}

pub const SIDEBAR_W: f32 = 240.;
pub const SIDEBAR_ICONS_W: f32 = 64.;
pub const SIDEBAR_BREAK: f32 = 960.;
const RIGHT_MARGIN: f32 = 16.;
pub const MAIN_PAD: f32 = 56.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuFit {
    pub sidebar_w: f32,
    pub icons: bool,
    /// Too narrow for labels, and the user did not open the sidebar.
    pub forced: bool,
    pub main_w: f32,
}

pub fn menu(w: f32) -> MenuFit {
    menu_with(w, false, false)
}

pub fn menu_with(w: f32, collapsed: bool, wide_anyway: bool) -> MenuFit {
    let forced = w < SIDEBAR_BREAK && !wide_anyway;
    let icons = collapsed || forced;
    let sidebar_w = if icons { SIDEBAR_ICONS_W } else { SIDEBAR_W };
    MenuFit {
        sidebar_w,
        icons,
        forced,
        main_w: w - sidebar_w - RIGHT_MARGIN,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColFit {
    Fixed(f32),
    Flex,
    Hidden,
}

/// `design`: `None` is the flexible last column. `drop`: the order in which columns hide while the
/// rest do not fit at `min`. `lead`: px before the columns.
pub fn table_columns(
    w: f32,
    design: &[Option<f32>],
    min: &[f32],
    hidden: &[usize],
    drop: &[usize],
    lead: f32,
    gap: f32,
) -> Vec<ColFit> {
    let mut shown: Vec<bool> = (0..design.len()).map(|i| !hidden.contains(&i)).collect();
    let need = |shown: &[bool], at_min: bool| -> f32 {
        lead + design
            .iter()
            .zip(min)
            .zip(shown)
            .filter(|(_, s)| **s)
            .map(|((d, m), _)| gap + if at_min { *m } else { d.unwrap_or(*m) })
            .sum::<f32>()
    };
    for &i in drop {
        if need(&shown, true) <= w {
            break;
        }
        shown[i] = false;
    }
    let mut short = (need(&shown, false) - w).max(0.);
    design
        .iter()
        .zip(min)
        .zip(&shown)
        .map(|((d, m), s)| match (s, d) {
            (false, _) => ColFit::Hidden,
            (true, None) => ColFit::Flex,
            (true, Some(d)) => {
                let cut = short.min(d - m);
                short -= cut;
                ColFit::Fixed(d - cut)
            }
        })
        .collect()
}

/// Name, Collection, Chats, Last active, Status.
pub const HUB_DESIGN: [Option<f32>; 5] = [Some(236.), Some(124.), Some(78.), Some(115.), None];
pub const HUB_MIN: [f32; 5] = [140., 90., 50., 84., 128.];
pub const HUB_DROP: [usize; 4] = [2, 1, 4, 3];
pub const HUB_LEAD: f32 = 44.;
pub const HUB_GAP: f32 = 12.;

/// `collection`: its column shows.
pub fn hub_columns(w: f32, collection: bool) -> Vec<ColFit> {
    let hidden: &[usize] = if collection { &[] } else { &[1] };
    table_columns(
        w,
        &HUB_DESIGN,
        &HUB_MIN,
        hidden,
        &HUB_DROP,
        HUB_LEAD,
        HUB_GAP,
    )
}

pub const OVERLAY_MARGIN: f32 = 24.;

/// Centred, `top` px from the top; `size`: design px.
pub fn overlay(w: f32, h: f32, size: (f32, f32), top: f32) -> Rect {
    let ow = size.0.min(w - 2. * OVERLAY_MARGIN).max(0.);
    let oh = size.1.min(h - top - OVERLAY_MARGIN).max(0.);
    Rect {
        x: (w - ow) / 2.,
        y: top,
        w: ow,
        h: oh,
    }
}

/// Its top and its greatest height. `design_top`: in a window 1000 px high.
pub fn sheet_top(h: f32, design_top: f32) -> (f32, f32) {
    let top = design_top * (h / DESIGN_H).min(1.);
    (top, (h - top - OVERLAY_MARGIN).max(0.))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESIGN: Rect = Rect {
        x: 64.,
        y: 12.,
        w: 1518.,
        h: 976.,
    };

    #[test]
    fn popouts_are_chrome_not_canvas() {
        let p = popouts(DESIGN, MapAsk::Open);
        let on = |x, y| on_popout(DESIGN, p, x, y);
        assert!(on(830., 43.) && on(930., 955.) && on(1435., 905.));
        assert!(!on(400., 43.) && !on(400., 955.) && !on(1200., 905.) && !on(800., 500.));
        let p = popouts(DESIGN, MapAsk::Folded);
        assert!(!on_popout(DESIGN, p, 1435., 905.));
        assert!(on_popout(
            DESIGN,
            p,
            DESIGN.x + DESIGN.w - 40.,
            DESIGN.y + DESIGN.h - 20.
        ));
        let p = popouts(DESIGN, MapAsk::Hidden);
        assert!(!on_popout(
            DESIGN,
            p,
            DESIGN.x + DESIGN.w - 40.,
            DESIGN.y + DESIGN.h - 20.
        ));
    }

    #[test]
    fn the_canvas_fits_and_centres_the_composition() {
        assert_eq!(canvas_rect(DESIGN_W, DESIGN_H), DESIGN);
        assert_eq!(initial_camera(DESIGN), ((0., 0.), 1.));
        let big = canvas_rect(2240., 1300.);
        let ((px, py), z) = initial_camera(big);
        assert_eq!(z, 1.);
        assert_eq!(px + DESIGN.x + DESIGN.w / 2., big.x + big.w / 2.);
        assert_eq!(py + DESIGN.y + DESIGN.h / 2., big.y + big.h / 2.);
        let mid = canvas_rect(1280., 800.);
        let (_, z) = initial_camera(mid);
        assert!(
            (z - (mid.w / DESIGN.w).min(mid.h / DESIGN.h)).abs() < 1e-6,
            "{z}"
        );
        assert!(z < 1.);
        assert_eq!(initial_camera(canvas_rect(MIN_W, MIN_H)).1, FIT_MIN_ZOOM);
    }

    #[test]
    fn resizing_keeps_the_centre_point() {
        let a = canvas_rect(1600., 1000.);
        let b = canvas_rect(1000., 640.);
        let pan = recentre((10., 20.), a, b);
        let world = (a.x + a.w / 2. - 10., a.y + a.h / 2. - 20.);
        assert_eq!(
            (world.0 + pan.0, world.1 + pan.1),
            (b.x + b.w / 2., b.y + b.h / 2.)
        );
        assert_eq!(recentre((3., 4.), a, a), (3., 4.));
    }

    #[test]
    fn popouts_shrink_before_they_overlap() {
        let d = popouts(DESIGN, MapAsk::Open);
        assert_eq!(
            d,
            Popouts {
                crumb_len: 500.,
                bar_len: BAR_LEN,
                minimap: MapFit::Open { w: MAP_W }
            }
        );
        assert_eq!(
            popouts(DESIGN, MapAsk::Folded).minimap,
            MapFit::Tab,
            "m folded it"
        );
        assert_eq!(popouts(DESIGN, MapAsk::Hidden).minimap, MapFit::None);
        let c = canvas_rect(860., 640.);
        let small = popouts(c, MapAsk::Open);
        let w = c.w / 2. - BAR_LEN / 2. - POPOUT_GAP;
        assert!(w < MAP_W);
        assert_eq!(small.minimap, MapFit::Open { w });
        assert_eq!((small.crumb_len, small.bar_len), (500., BAR_LEN));
        assert_eq!(
            popouts(canvas_rect(1280., 800.), MapAsk::Open).minimap,
            MapFit::Open { w: MAP_W }
        );
        let tiny = popouts(canvas_rect(300., 400.), MapAsk::Open);
        let room = canvas_rect(300., 400.).w - 2. * POPOUT_GAP;
        assert_eq!((tiny.crumb_len, tiny.bar_len), (room, room));
        let m = canvas_rect(MIN_W, MIN_H);
        let p = popouts(m, MapAsk::Open);
        assert!(p.crumb_len <= m.w && p.bar_len <= m.w);
    }

    #[test]
    fn the_map_narrows_to_170_then_folds_to_its_tab() {
        let wide = |beside: f32| Rect {
            w: 2. * (beside + POPOUT_GAP) + BAR_LEN,
            ..DESIGN
        };
        let fit = |beside| popouts(wide(beside), MapAsk::Open).minimap;
        assert_eq!(fit(300.), MapFit::Open { w: MAP_W });
        assert_eq!(fit(200.), MapFit::Open { w: 200. });
        assert_eq!(fit(MAP_MIN_W), MapFit::Open { w: MAP_MIN_W });
        assert_eq!(fit(169.), MapFit::Tab);
        assert_eq!(fit(MAP_TAB_W), MapFit::Tab);
        assert_eq!(fit(75.), MapFit::None);
        let short = Rect {
            h: 2. * (CRUMB_DEPTH + POPOUT_GAP + MAP_H) - 1.,
            ..wide(300.)
        };
        assert_eq!(popouts(short, MapAsk::Open).minimap, MapFit::Tab);
    }

    #[test]
    fn a_narrow_window_shows_icons_unless_the_sidebar_was_opened_there() {
        assert!(menu(959.).forced && !menu(960.).forced);
        let forced = menu_with(900., false, false);
        assert_eq!(
            (forced.icons, forced.forced, forced.sidebar_w),
            (true, true, SIDEBAR_ICONS_W)
        );
        let open = menu_with(900., false, true);
        assert_eq!(
            (open.icons, open.forced, open.sidebar_w, open.main_w),
            (false, false, SIDEBAR_W, 900. - SIDEBAR_W - RIGHT_MARGIN)
        );
        assert_eq!(menu_with(1600., false, true), menu(1600.));
        assert!(menu_with(900., true, true).icons);
        assert!(menu_with(1600., true, false).icons);
    }

    #[test]
    fn the_main_card_takes_what_the_sidebar_leaves() {
        assert_eq!(menu(1600.).main_w, 1600. - 240. - 16.);
        let n = menu(MIN_W);
        assert!(n.icons);
        assert_eq!(n.main_w, MIN_W - SIDEBAR_ICONS_W - 16.);
    }

    #[test]
    fn table_columns_shrink_then_hide_in_order() {
        let design = [Some(236.), Some(124.), Some(78.), Some(115.), None];
        let min = [140., 90., 50., 80., 90.];
        let drop = [2, 1, 4, 3];
        let at = |w| table_columns(w, &design, &min, &[], &drop, 44., 12.);
        let d = at(924.);
        assert_eq!(d[0], ColFit::Fixed(236.));
        assert_eq!(d[4], ColFit::Flex);
        assert!(d.iter().all(|c| *c != ColFit::Hidden));
        let n = at(480.);
        assert_eq!(n[2], ColFit::Hidden);
        assert_eq!(n[1], ColFit::Hidden);
        assert_ne!(n[3], ColFit::Hidden);
        for w in [300., 450., 600., 760., 924., 1500.] {
            let cols = at(w);
            let used: f32 = 44.
                + cols
                    .iter()
                    .zip(&min)
                    .map(|(c, m)| match c {
                        ColFit::Fixed(x) => 12. + x,
                        ColFit::Flex => 12. + m,
                        ColFit::Hidden => 0.,
                    })
                    .sum::<f32>();
            assert!(used <= w || cols[0] == ColFit::Fixed(140.), "{w}: {used}");
            assert_ne!(cols[0], ColFit::Hidden, "the name always stays");
        }
    }

    use ColFit::{Fixed as F, Flex, Hidden as H};

    #[test]
    fn hub_columns_hide_chats_collection_status_then_last_active() {
        assert_eq!(
            hub_columns(1288., true),
            [F(236.), F(124.), F(78.), F(115.), Flex]
        );
        assert_eq!(hub_columns(596., true)[2], F(50.));
        assert_eq!(hub_columns(595., true)[2], H);
        assert_eq!(hub_columns(534., true)[1], F(90.));
        assert_eq!(hub_columns(533., true)[..3], [F(210.), H, H]);
        assert_eq!(hub_columns(448., true), [F(140.), H, H, F(100.), Flex]);
        assert_eq!(hub_columns(432., true)[4], Flex);
        assert_eq!(hub_columns(431., true), [F(236.), H, H, F(115.), H]);
        assert_eq!(hub_columns(292., true)[3], F(84.));
        assert_eq!(hub_columns(291., true), [F(235.), H, H, H, H]);
        assert_eq!(hub_columns(100., true), [F(140.), H, H, H, H]);
    }

    #[test]
    fn hub_columns_shrink_the_name_first() {
        assert_eq!(
            hub_columns(595., true),
            [F(140.), F(120.), H, F(115.), Flex]
        );
        assert_eq!(hub_columns(744., true)[..3], [F(195.), F(124.), F(78.)]);
    }

    #[test]
    fn hub_columns_in_a_collection_have_no_collection_column() {
        assert_eq!(
            hub_columns(1288., false),
            [F(236.), H, F(78.), F(115.), Flex]
        );
        assert_eq!(hub_columns(494., false)[2], F(50.));
        assert_eq!(hub_columns(493., false)[2], H);
    }

    #[test]
    fn overlays_sit_at_their_mockup_place_and_fit_smaller_windows() {
        let s = overlay(1600., 1000., (1120., 848.), 84.);
        assert_eq!((s.x, s.y, s.w, s.h), (240., 84., 1120., 848.));
        let s = overlay(1000., 640., (1120., 848.), 84.);
        assert_eq!((s.x, s.y, s.w, s.h), (24., 84., 952., 532.));
        let s = overlay(1000., 560., (1120., 848.), 84.);
        assert_eq!((s.x, s.y, s.w, s.h), (24., 84., 952., 452.));
        let s = overlay(2240., 1300., (1120., 848.), 84.);
        assert_eq!((s.x, s.y, s.w, s.h), (560., 84., 1120., 848.));
        assert_eq!(sheet_top(1000., 90.), (90., 886.));
        assert_eq!(sheet_top(500., 90.).0, 45.);
    }
}
