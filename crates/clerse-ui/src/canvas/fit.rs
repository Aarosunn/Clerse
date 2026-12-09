//! Sizing rules that make every screen fit its window (the mockups are 1600 x 1000, where each
//! rule gives back the mockup's numbers exactly). Pure: no gpui; sizes are design px of the window.
//! Views call these and apply the result.

use crate::canvas::scene::Rect;
use clerse_theme::tokens::{FRAME_THICKNESS, RAIL_WIDTH};

/// The mockups' window.
pub const DESIGN_W: f32 = 1600.;
pub const DESIGN_H: f32 = 1000.;
/// Smallest window every screen stays usable at: the menu with an icon sidebar and no side card,
/// the canvas with every popout (`main.rs` window_min_size).
pub const MIN_W: f32 = 760.;
pub const MIN_H: f32 = 520.;

// ---------------------------------------------------------------- canvas

/// The canvas rect inside the frame, in window px: rail on the left, frame elsewhere.
pub fn canvas_rect(w: f32, h: f32) -> Rect {
    Rect {
        x: RAIL_WIDTH,
        y: FRAME_THICKNESS,
        w: w - RAIL_WIDTH - FRAME_THICKNESS,
        h: h - 2. * FRAME_THICKNESS,
    }
}

/// Lowest zoom a fit goes to: the threshold where windows turn into line sketches (LOD), so
/// fitted text stays text.
pub const FIT_MIN_ZOOM: f32 = crate::chat::window::LOD_ZOOM;

/// Camera (pan, zoom) that shows the mockup's composition in canvas `c`: the 1600 x 1000 canvas
/// scaled down to fit (never below [`FIT_MIN_ZOOM`], never above 1) with its centre on `c`'s
/// centre. (0, 0) and 1 at the mockup size. For fixtures and a freshly opened project only; it
/// never runs while the user works.
pub fn initial_camera(c: Rect) -> ((f32, f32), f32) {
    let d = canvas_rect(DESIGN_W, DESIGN_H);
    let zoom = (c.w / d.w).min(c.h / d.h).clamp(FIT_MIN_ZOOM, 1.);
    let pan = (
        c.x + c.w / 2. - zoom * (d.x + d.w / 2.),
        c.y + c.h / 2. - zoom * (d.y + d.h / 2.),
    );
    (pan, zoom)
}

/// Pan after the canvas went from `old` to `new`: the world point at the canvas centre stays at
/// the canvas centre (no jump on resize).
pub fn recentre(pan: (f32, f32), old: Rect, new: Rect) -> (f32, f32) {
    (
        pan.0 + (new.x + new.w / 2.) - (old.x + old.w / 2.),
        pan.1 + (new.y + new.h / 2.) - (old.y + old.h / 2.),
    )
}

/// Measured from canvas-1 (see `clerse_theme::shapes` header).
pub const POPOUT_LEN: f32 = 500.;
/// The bottom bar (Section, Tidy, zoom): about as wide as its content, so the notch hugs it.
pub const BAR_LEN: f32 = 385.;
/// The bottom bar in the focus stage: one Focus control instead of Section and Tidy (canvas-5).
pub const FOCUS_BAR_LEN: f32 = 420.;
/// The bottom bar with Section and Tidy as bare icons.
pub const ICON_BAR_LEN: f32 = 285.;
pub const CRUMB_DEPTH: f32 = 50.;
pub const BAR_DEPTH: f32 = 54.;
/// The minimap at its widest, and its height (artifact `.pmap`, `geom().mw`).
pub const MAP_W: f32 = 250.;
pub const MAP_H: f32 = 148.;
/// Narrowest the open map is drawn; with less room it folds to its tab (artifact `mw >= 170`).
pub const MAP_MIN_W: f32 = 170.;
/// The folded map: a "Map +" tab in the corner (artifact `.pmap.mini`).
pub const MAP_TAB_W: f32 = 88.;
pub const MAP_TAB_H: f32 = 44.;
/// Least clay between a popout and the canvas corner, or between two popouts.
const POPOUT_GAP: f32 = 24.;

/// What the canvas wants of the minimap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapAsk {
    /// Open (the default).
    Open,
    /// Folded by its dash (or `m`): only its tab shows.
    Folded,
    /// Not drawn at all: a chat is in full screen (artifact `.exp-on .pmap`).
    Hidden,
}

/// How the minimap fits the canvas's bottom-right corner (artifact `geom().map`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MapFit {
    /// The map, `w` wide ([`MAP_MIN_W`]..=[`MAP_W`]) and [`MAP_H`] tall.
    Open { w: f32 },
    /// The "Map +" tab, [`MAP_TAB_W`] x [`MAP_TAB_H`]: folded, or no room for the map, so the
    /// map never just vanishes.
    Tab,
    /// Nothing: full screen, or not even room for the tab.
    None,
}

impl MapFit {
    /// The corner piece's size, if any.
    pub fn size(self) -> Option<(f32, f32)> {
        match self {
            MapFit::Open { w } => Some((w, MAP_H)),
            MapFit::Tab => Some((MAP_TAB_W, MAP_TAB_H)),
            MapFit::None => None,
        }
    }
}

/// Sizes of the canvas popouts for canvas `c`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Popouts {
    pub crumb_len: f32,
    pub bar_len: f32,
    /// Section and Tidy drop their labels.
    pub bar_icons: bool,
    pub minimap: MapFit,
}

/// Popouts shrink before they overlap: the crumb to the canvas width (its title has an
/// ellipsis), the bar to icons. The minimap takes the room right of the bottom bar up to
/// [`MAP_W`]; under [`MAP_MIN_W`], or when it would reach the crumb's half, it folds to its tab
/// (artifact `geom`).
pub fn popouts(c: Rect, focus: bool, map: MapAsk) -> Popouts {
    let room = c.w - 2. * POPOUT_GAP;
    let crumb_len = POPOUT_LEN.min(room);
    let (bar_len, bar_icons) = if focus {
        (FOCUS_BAR_LEN.min(room), false)
    } else if BAR_LEN <= room {
        (BAR_LEN, false)
    } else {
        (ICON_BAR_LEN.min(room), true)
    };
    // The map sits in the bottom-right corner; the bar is centred.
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
        bar_icons,
        minimap,
    }
}

/// Popouts are centred on the canvas rect; `start` is from its left edge.
pub fn popout_start(c: Rect, len: f32) -> f32 {
    c.w / 2. - len / 2.
}

/// Whether the window point (x, y) is on a popout (crumb, bottom bar, minimap): chrome, not
/// canvas, although it lies inside the canvas rect.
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

// ---------------------------------------------------------------- menu

/// Sidebar width with labels, and as icons.
pub const SIDEBAR_W: f32 = 240.;
pub const SIDEBAR_ICONS_W: f32 = 68.;
/// Window width under which the sidebar shows icons only.
pub const SIDEBAR_BREAK: f32 = 960.;
/// The main card's right margin.
const RIGHT_MARGIN: f32 = 16.;
/// The main card's content padding (28 each side).
pub const MAIN_PAD: f32 = 56.;

/// How the menu's columns share window width `w`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuFit {
    pub sidebar_w: f32,
    /// The sidebar shows icons only.
    pub icons: bool,
    /// The window is narrow enough to force the icon sidebar, and the user did not open it there
    /// (`[` and the chevron still do).
    pub forced: bool,
    /// The main card's outer width.
    pub main_w: f32,
}

/// The menu's columns in a window `w` wide, the sidebar as wide as it goes there.
pub fn menu(w: f32) -> MenuFit {
    menu_with(w, false, false)
}

/// [`menu`] with the user's choice: icons when `collapsed`; a narrow window collapses too,
/// unless the user opened the sidebar there (`wide_anyway`, menu.js `wideAnyway`).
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

/// Rough width of `s` in a UI font of `size` px: Geist averages ~0.475 em on the menus' labels
/// (misc-6's "Waiting on you  1 of 4  Sorted by time left" is 259 px); 0.5 errs wide.
pub fn est_text(s: &str, size: f32) -> f32 {
    s.chars().count() as f32 * size * 0.5
}

/// Keycap width (`kbd`): 18 px at least, 4 px padding around mono glyphs (~6.4 px each).
pub fn est_kbd(s: &str) -> f32 {
    (8. + s.chars().count() as f32 * 6.4).max(18.)
}

/// How many of the status line's hints fit (they drop from the right): `w` is the line's width,
/// `left` the width of its left text, `hints` each hint's width. Gaps as in `menu_status_line`.
pub fn hints_that_fit(w: f32, left: f32, hints: &[f32]) -> usize {
    const PAD: f32 = 40.;
    const GAP: f32 = 22.;
    let mut used = PAD + left;
    let mut n = 0;
    for h in hints {
        used += GAP + h;
        if used > w {
            break;
        }
        n += 1;
    }
    n
}

/// A table column's share of the row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColFit {
    Fixed(f32),
    Flex,
    Hidden,
}

/// A table's columns for row width `w` (menu.js `tableFit`): `design` widths (None = the
/// flexible last column), `min` widths, `hidden` = columns that never show here, and `drop` =
/// column indices in the order they hide. While the shown columns do not fit at their minimums
/// the next in `drop` hides; then the fixed ones give up what is still missing at design widths,
/// first column first, down to their minimums. Cells never overlap; text in a narrowed cell
/// ends in an ellipsis. `lead` is the row's fixed part before the columns (padding, mark) and
/// `gap` the space before each column.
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
    // Shrink the fixed columns, first one first, by what is missing at design widths.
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

/// The Hub list's columns (hub-spec 3, menu.js `tableFit`): Name, Collection, Chats, Last
/// active, Status at their design widths; Status takes the rest.
pub const HUB_DESIGN: [Option<f32>; 5] = [Some(236.), Some(124.), Some(78.), Some(115.), None];
/// The narrowest each gets before the next one hides.
pub const HUB_MIN: [f32; 5] = [140., 90., 50., 84., 128.];
/// Hide order: Chats, Collection, Status, Last active; the name always stays.
pub const HUB_DROP: [usize; 4] = [2, 1, 4, 3];
/// Row padding (14 + 14) and the agent mark (16) before the columns, and the gap before each.
pub const HUB_LEAD: f32 = 44.;
pub const HUB_GAP: f32 = 12.;

/// The Hub list's columns for a table `w` wide (the main card's inner width, `main_w -
/// MAIN_PAD`). `collection`: the Collection column shows (not inside a collection, where every
/// row has the same one).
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

// ---------------------------------------------------------------- overlays

/// Least space kept between an overlay and the window edge.
pub const OVERLAY_MARGIN: f32 = 24.;

/// Where an overlay of design `size` goes in a `w` x `h` window: `top` px from the top, centred
/// horizontally, at most the window minus margins wide and the window below `top` minus the margin
/// high (menu.css `.cm-sheet`: `top: 84px; width: min(1120px, 100% - 48px);
/// height: min(848px, 100% - 108px)`).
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

/// A sheet of unknown height `design_top` px from the top at 1000 px: the top shrinks with a
/// shorter window, and the sheet may use the rest down to the margin (its content scrolls).
pub fn sheet_top(h: f32, design_top: f32) -> (f32, f32) {
    let top = design_top * (h / DESIGN_H).min(1.);
    (top, (h - top - OVERLAY_MARGIN).max(0.))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESIGN: Rect = Rect {
        x: 72.,
        y: 18.,
        w: 1510.,
        h: 964.,
    };

    #[test]
    fn popouts_are_chrome_not_canvas() {
        let p = popouts(DESIGN, false, MapAsk::Open);
        let on = |x, y| on_popout(DESIGN, p, x, y);
        // The crumb, the bottom bar's zoom label and the map (canvas-1).
        assert!(on(830., 43.) && on(930., 955.) && on(1435., 905.));
        // Bare canvas beside each of them, and the middle.
        assert!(!on(400., 43.) && !on(400., 955.) && !on(1200., 905.) && !on(800., 500.));
        // The map folded: its tab is chrome, the rest of its corner is canvas again.
        let p = popouts(DESIGN, false, MapAsk::Folded);
        assert!(!on_popout(DESIGN, p, 1435., 905.));
        assert!(on_popout(
            DESIGN,
            p,
            DESIGN.x + DESIGN.w - 40.,
            DESIGN.y + DESIGN.h - 20.
        ));
        // No map drawn (full screen): the whole corner is canvas.
        let p = popouts(DESIGN, false, MapAsk::Hidden);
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
        // Design: untouched.
        assert_eq!(initial_camera(DESIGN), ((0., 0.), 1.));
        // Large: zoom 1, the composition's centre on the canvas centre.
        let big = canvas_rect(2240., 1300.);
        let ((px, py), z) = initial_camera(big);
        assert_eq!(z, 1.);
        assert_eq!(px + DESIGN.x + DESIGN.w / 2., big.x + big.w / 2.);
        assert_eq!(py + DESIGN.y + DESIGN.h / 2., big.y + big.h / 2.);
        // Small: scaled to fit, but never into line sketches.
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
        // The world point at a's centre (zoom 1) is at b's centre.
        let world = (a.x + a.w / 2. - 10., a.y + a.h / 2. - 20.);
        assert_eq!(
            (world.0 + pan.0, world.1 + pan.1),
            (b.x + b.w / 2., b.y + b.h / 2.)
        );
        assert_eq!(recentre((3., 4.), a, a), (3., 4.));
    }

    #[test]
    fn popouts_shrink_before_they_overlap() {
        let d = popouts(DESIGN, false, MapAsk::Open);
        assert_eq!(
            d,
            Popouts {
                crumb_len: 500.,
                bar_len: BAR_LEN,
                bar_icons: false,
                minimap: MapFit::Open { w: MAP_W }
            }
        );
        assert_eq!(popouts(DESIGN, true, MapAsk::Open).bar_len, FOCUS_BAR_LEN);
        assert_eq!(
            popouts(DESIGN, false, MapAsk::Folded).minimap,
            MapFit::Tab,
            "m folded it"
        );
        assert_eq!(popouts(DESIGN, false, MapAsk::Hidden).minimap, MapFit::None);
        // 1000 x 640: the map narrows to the room right of the bar; the rest keep their size.
        let c = canvas_rect(1000., 640.);
        let small = popouts(c, false, MapAsk::Open);
        let w = c.w / 2. - BAR_LEN / 2. - POPOUT_GAP;
        assert!(w < MAP_W);
        assert_eq!(small.minimap, MapFit::Open { w });
        assert_eq!((small.crumb_len, small.bar_len), (500., BAR_LEN));
        assert_eq!(
            popouts(canvas_rect(1280., 800.), false, MapAsk::Open).minimap,
            MapFit::Open { w: MAP_W }
        );
        // Narrower than any real window: the bar goes to icons, the crumb to the canvas.
        let tiny = popouts(canvas_rect(500., 400.), false, MapAsk::Open);
        assert!(tiny.bar_icons && tiny.bar_len <= ICON_BAR_LEN);
        assert_eq!(tiny.crumb_len, canvas_rect(500., 400.).w - 2. * POPOUT_GAP);
        // Nothing overlaps at the smallest window.
        let m = canvas_rect(MIN_W, MIN_H);
        let p = popouts(m, false, MapAsk::Open);
        assert!(p.crumb_len <= m.w && p.bar_len <= m.w);
    }

    /// C28 (artifact `geom`): the open map takes the room right of the bottom bar, at most 250
    /// wide; under 170 it folds to its 88 px "Map +" tab, and with no room for that either it
    /// is not drawn.
    #[test]
    fn the_map_narrows_to_170_then_folds_to_its_tab() {
        // Canvas width where the room beside the bar is `beside`.
        let wide = |beside: f32| Rect {
            w: 2. * (beside + POPOUT_GAP) + BAR_LEN,
            ..DESIGN
        };
        let fit = |beside| popouts(wide(beside), false, MapAsk::Open).minimap;
        assert_eq!(fit(300.), MapFit::Open { w: MAP_W });
        assert_eq!(fit(200.), MapFit::Open { w: 200. });
        assert_eq!(fit(MAP_MIN_W), MapFit::Open { w: MAP_MIN_W });
        assert_eq!(fit(169.), MapFit::Tab);
        assert_eq!(fit(MAP_TAB_W), MapFit::Tab);
        assert_eq!(fit(87.), MapFit::None);
        // Too short for the map (it would reach the crumb's half): the tab.
        let short = Rect {
            h: 2. * (CRUMB_DEPTH + POPOUT_GAP + MAP_H) - 1.,
            ..wide(300.)
        };
        assert_eq!(popouts(short, false, MapAsk::Open).minimap, MapFit::Tab);
    }

    /// H2b (menu.js `wideAnyway`): under the break the sidebar shows icons unless the user opened
    /// it there; then it has its full width and the main card gives way.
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
        // Wide, it changes nothing; collapsed is icons either way.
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
    fn hints_drop_from_the_right() {
        let hints = [80., 60., 70.];
        assert_eq!(hints_that_fit(1000., 300., &hints), 3);
        // 40 + 300 + (22 + 80) + (22 + 60) = 524: two fit in 530, not three.
        assert_eq!(hints_that_fit(530., 300., &hints), 2);
        assert_eq!(hints_that_fit(300., 300., &hints), 0);
    }

    #[test]
    fn table_columns_shrink_then_hide_in_order() {
        let design = [Some(236.), Some(124.), Some(78.), Some(115.), None];
        let min = [140., 90., 50., 80., 90.];
        let drop = [2, 1, 4, 3];
        let at = |w| table_columns(w, &design, &min, &[], &drop, 44., 12.);
        // Design (924): every column at its mockup width.
        let d = at(924.);
        assert_eq!(d[0], ColFit::Fixed(236.));
        assert_eq!(d[4], ColFit::Flex);
        assert!(d.iter().all(|c| *c != ColFit::Hidden));
        // Narrower: chats go first, then collection; the name shrinks before anything else hides.
        let n = at(480.);
        assert_eq!(n[2], ColFit::Hidden);
        assert_eq!(n[1], ColFit::Hidden);
        assert_ne!(n[3], ColFit::Hidden);
        // Whatever stays fits.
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

    /// hub-spec 3: while the shown columns do not fit at their minimums, Chats hides, then
    /// Collection, then Status, then Last active; the name never does. The widths are the
    /// preview's (menu.js `tableFit`, measured at 1600 and 760 with the sidebar open).
    #[test]
    fn hub_columns_hide_chats_collection_status_then_last_active() {
        // 1600 window: main 1344, table 1288; everything at its design width.
        assert_eq!(
            hub_columns(1288., true),
            [F(236.), F(124.), F(78.), F(115.), Flex]
        );
        // All five at their minimums need 596.
        assert_eq!(hub_columns(596., true)[2], F(50.));
        assert_eq!(hub_columns(595., true)[2], H);
        assert_eq!(hub_columns(534., true)[1], F(90.));
        assert_eq!(hub_columns(533., true)[..3], [F(210.), H, H]);
        // 760 window with the sidebar opened: a 448 table keeps Name, Last active and Status.
        assert_eq!(hub_columns(448., true), [F(140.), H, H, F(100.), Flex]);
        assert_eq!(hub_columns(432., true)[4], Flex);
        assert_eq!(hub_columns(431., true), [F(236.), H, H, F(115.), H]);
        assert_eq!(hub_columns(292., true)[3], F(84.));
        assert_eq!(hub_columns(291., true), [F(235.), H, H, H, H]);
        assert_eq!(hub_columns(100., true), [F(140.), H, H, H, H]);
    }

    /// What is missing at design widths comes off the name first, down to its 140, then off the
    /// next fixed column.
    #[test]
    fn hub_columns_shrink_the_name_first() {
        // 595: Chats hid; at design widths the rest need 695, 100 short.
        assert_eq!(
            hub_columns(595., true),
            [F(140.), F(120.), H, F(115.), Flex]
        );
        // Nothing hid at 744: the 41 missing come off the name alone.
        assert_eq!(hub_columns(744., true)[..3], [F(195.), F(124.), F(78.)]);
    }

    /// Inside a collection the Collection column never shows; the others fit in its room.
    #[test]
    fn hub_columns_in_a_collection_have_no_collection_column() {
        assert_eq!(
            hub_columns(1288., false),
            [F(236.), H, F(78.), F(115.), Flex]
        );
        // 494 fits all four at their minimums, 493 does not: Chats goes.
        assert_eq!(hub_columns(494., false)[2], F(50.));
        assert_eq!(hub_columns(493., false)[2], H);
    }

    #[test]
    fn overlays_sit_at_their_mockup_place_and_fit_smaller_windows() {
        // misc-7's sheet at 240,84.
        let s = overlay(1600., 1000., (1120., 848.), 84.);
        assert_eq!((s.x, s.y, s.w, s.h), (240., 84., 1120., 848.));
        // Smaller: the top stays, the sides keep their margins, the sheet is as high as is left
        // under the top less the margin (menu.css: 100% - 108px).
        let s = overlay(1000., 640., (1120., 848.), 84.);
        assert_eq!((s.x, s.y, s.w, s.h), (24., 84., 952., 532.));
        let s = overlay(1000., 560., (1120., 848.), 84.);
        assert_eq!((s.x, s.y, s.w, s.h), (24., 84., 952., 452.));
        // Larger: the same size, centred across, the same top.
        let s = overlay(2240., 1300., (1120., 848.), 84.);
        assert_eq!((s.x, s.y, s.w, s.h), (560., 84., 1120., 848.));
        assert_eq!(sheet_top(1000., 90.), (90., 886.));
        assert_eq!(sheet_top(500., 90.).0, 45.);
    }
}
