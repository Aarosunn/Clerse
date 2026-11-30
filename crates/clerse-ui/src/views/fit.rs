//! Sizing rules that make every screen fit its window (the mockups are 1600 x 1000, where each
//! rule gives back the mockup's numbers exactly). Pure: no gpui; sizes are design px of the window.
//! Views call these and apply the result; the reader's own rules live in `crate::reader::fit`.

use crate::scene::Rect;
use clerse_theme::tokens::{FRAME_THICKNESS, RAIL_WIDTH};

/// The mockups' window.
pub const DESIGN_W: f32 = 1600.;
pub const DESIGN_H: f32 = 1000.;
/// Smallest window every screen stays usable at: the menu with an icon sidebar and no side card,
/// the Reader with the thread alone, the canvas with every popout (`main.rs` window_min_size).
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
pub const FIT_MIN_ZOOM: f32 = super::window::LOD_ZOOM;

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
pub const MAP_W: f32 = 250.;
pub const MAP_H: f32 = 148.;
/// Least clay between a popout and the canvas corner, or between two popouts.
const POPOUT_GAP: f32 = 24.;

/// Sizes of the canvas popouts for canvas `c`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Popouts {
    pub crumb_len: f32,
    pub bar_len: f32,
    /// Section and Tidy drop their labels.
    pub bar_icons: bool,
    /// The minimap is drawn (asked for, and room beside the bottom bar).
    pub minimap: bool,
}

/// Popouts shrink before they overlap: the crumb to the canvas width (its title has an
/// ellipsis), the bar to icons, and the minimap goes when it would touch the bottom bar or the
/// crumb's column.
pub fn popouts(c: Rect, focus: bool, minimap: bool) -> Popouts {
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
    let beside_bar = c.w / 2. + bar_len / 2. + POPOUT_GAP + MAP_W <= c.w;
    let tall_enough = CRUMB_DEPTH + POPOUT_GAP + MAP_H <= c.h / 2.;
    Popouts {
        crumb_len,
        bar_len,
        bar_icons,
        minimap: minimap && beside_bar && tall_enough,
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
        || (p.minimap && bottom <= MAP_H && x >= c.x + c.w - MAP_W)
}

// ---------------------------------------------------------------- menu

/// Sidebar width with labels, and as icons.
pub const SIDEBAR_W: f32 = 240.;
pub const SIDEBAR_ICONS_W: f32 = 68.;
/// Window width under which the sidebar shows icons only.
pub const SIDEBAR_BREAK: f32 = 960.;
/// The main card never gets narrower than this while a side card is shown.
pub const MAIN_MIN: f32 = 560.;
/// Side card margins (12 left, 16 right) and the right margin without one.
const SIDE_MARGINS: f32 = 28.;
const NO_SIDE_MARGIN: f32 = 16.;
/// The main card's content padding (28 each side).
pub const MAIN_PAD: f32 = 56.;

/// How the menu's columns share window width `w`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuFit {
    pub sidebar_w: f32,
    /// The sidebar shows icons only.
    pub icons: bool,
    /// The side card is drawn (one was asked for, and the main card keeps [`MAIN_MIN`]).
    pub side: bool,
    /// The side card was collapsed by the user and its 40 px strip is drawn instead.
    pub strip: bool,
    /// The window is narrow enough to force the icon sidebar (the collapse toggle does nothing).
    pub forced: bool,
    /// The main card's outer width.
    pub main_w: f32,
}

/// The collapsed side card: a 40 px strip with 8 px on each side.
pub const STRIP_W: f32 = 40.;
const STRIP_MARGINS: f32 = 16.;

/// `side_w`: the side card the screen asks for (352, or 692 for a request), if any.
pub fn menu(w: f32, side_w: Option<f32>) -> MenuFit {
    menu_with(w, side_w, false, true)
}

/// [`menu`] with the user's choices: icons when `collapsed`, and a narrow window collapses
/// regardless (the forced collapse always wins). `side_open` false: the side card is a strip
/// when the main card then keeps [`MAIN_MIN`], otherwise nothing is drawn (as when it does not fit).
pub fn menu_with(w: f32, side_w: Option<f32>, collapsed: bool, side_open: bool) -> MenuFit {
    let icons = collapsed || w < SIDEBAR_BREAK;
    let sidebar_w = if icons { SIDEBAR_ICONS_W } else { SIDEBAR_W };
    let with_side = side_w.map(|s| w - sidebar_w - s - SIDE_MARGINS);
    let side = side_open && with_side.is_some_and(|m| m >= MAIN_MIN);
    let strip =
        side_w.is_some() && !side_open && w - sidebar_w - STRIP_W - STRIP_MARGINS >= MAIN_MIN;
    let main_w = match with_side {
        Some(m) if side => m,
        _ if strip => w - sidebar_w - STRIP_W - STRIP_MARGINS,
        _ => w - sidebar_w - NO_SIDE_MARGIN,
    };
    MenuFit {
        sidebar_w,
        icons,
        side,
        strip,
        forced: w < SIDEBAR_BREAK,
        main_w,
    }
}

/// The top bar's right block when the side card is shown: as wide as the card plus its margins,
/// so the search bar's space is exactly the main card's. Without a side card the controls take
/// their own width and the search bar centres in what is left.
pub fn top_ctl_w(m: &MenuFit, side_w: f32) -> Option<f32> {
    m.side.then_some(side_w + SIDE_MARGINS)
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

/// How many of `n` cards fit a row of width `w` at `min` px each with `gap` between them (at
/// least one when there are any).
pub fn cards_that_fit(w: f32, n: usize, min: f32, gap: f32) -> usize {
    let fit = ((w + gap) / (min + gap)).floor().max(1.) as usize;
    fit.min(n)
}

/// A table column's share of the row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColFit {
    Fixed(f32),
    Flex,
    Hidden,
}

/// The workspace table's columns for row width `w` (menu-1, menu-4): `design` widths (None =
/// the flexible last column), `min` widths, and `drop` = column indices in the order they hide.
/// Columns first shrink toward their minimums (the name first), then hide in `drop` order, so
/// cells never overlap; text in a narrowed cell ends in an ellipsis. `lead` is the row's fixed
/// part before the columns (padding, icon, checkbox) and `gap` the space before each column.
pub fn table_columns(
    w: f32,
    design: &[Option<f32>],
    min: &[f32],
    drop: &[usize],
    lead: f32,
    gap: f32,
) -> Vec<ColFit> {
    let mut shown = vec![true; design.len()];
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

/// Miller columns (menu-2): index of the first column shown, and whether the preview beside
/// them shows (it needs `preview_min`). The leftmost column drops first: to make room for the
/// preview while two columns stay, then only so the columns themselves fit (the last one always
/// stays).
pub fn miller(w: f32, widths: &[f32], preview_min: f32) -> (usize, bool) {
    let rest = |first: usize| widths[first..].iter().sum::<f32>();
    let mut first = 0;
    while first + 2 < widths.len() && rest(first) + preview_min > w {
        first += 1;
    }
    while first + 1 < widths.len() && rest(first) > w {
        first += 1;
    }
    let used: f32 = widths[first..].iter().sum();
    (first, w - used >= preview_min)
}

// ---------------------------------------------------------------- overlays

/// Least space kept between an overlay and the window edge.
pub const OVERLAY_MARGIN: f32 = 24.;

/// Where an overlay of design `size` goes in a `w` x `h` window: centred horizontally, at most
/// the window minus margins, and the free height above it in the mockup's proportion
/// (`design_top` of 1000), so it sits exactly where the mockup has it at 1600 x 1000.
pub fn overlay(w: f32, h: f32, size: (f32, f32), design_top: f32) -> Rect {
    let ow = size.0.min(w - 2. * OVERLAY_MARGIN).max(0.);
    let oh = size.1.min(h - 2. * OVERLAY_MARGIN).max(0.);
    let ratio = design_top / (DESIGN_H - size.1);
    Rect {
        x: (w - ow) / 2.,
        y: ((h - oh) * ratio).max(OVERLAY_MARGIN.min((h - oh) / 2.)),
        w: ow,
        h: oh,
    }
}

/// Where the palette drops from the top bar over a menu screen (preview `palPos`): 56 px down,
/// its left edge under the search bar's, as wide as the bar or 640 (never wider than the main
/// card, and kept inside it), at most 584 high and 80 px short of the window's foot.
pub fn palette_drop(h: f32, m: &MenuFit) -> Rect {
    let bar = m.main_w.min(560.);
    let w = bar.max(640.).min(m.main_w);
    let left = (m.sidebar_w + (m.main_w - bar) / 2.).min(m.sidebar_w + m.main_w - w);
    Rect {
        x: left,
        y: 56.,
        w,
        h: (h - 80.).clamp(0., 584.),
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
        let p = popouts(DESIGN, false, true);
        let on = |x, y| on_popout(DESIGN, p, x, y);
        // The crumb, the bottom bar's zoom label and the map (canvas-1).
        assert!(on(830., 43.) && on(930., 955.) && on(1435., 905.));
        // Bare canvas beside each of them, and the middle.
        assert!(!on(400., 43.) && !on(400., 955.) && !on(1200., 905.) && !on(800., 500.));
        // No map drawn: its corner is canvas again.
        let p = popouts(DESIGN, false, false);
        assert!(!on_popout(DESIGN, p, 1435., 905.));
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
        let d = popouts(DESIGN, false, true);
        assert_eq!(
            d,
            Popouts {
                crumb_len: 500.,
                bar_len: BAR_LEN,
                bar_icons: false,
                minimap: true
            }
        );
        assert_eq!(popouts(DESIGN, true, true).bar_len, FOCUS_BAR_LEN);
        assert!(!popouts(DESIGN, false, false).minimap, "m hid it");
        // 1000 x 640: the map would touch the bottom bar, so it goes; the rest keep their size.
        let small = popouts(canvas_rect(1000., 640.), false, true);
        assert!(!small.minimap);
        assert_eq!((small.crumb_len, small.bar_len), (500., BAR_LEN));
        assert!(popouts(canvas_rect(1280., 800.), false, true).minimap);
        // Narrower than any real window: the bar goes to icons, the crumb to the canvas.
        let tiny = popouts(canvas_rect(500., 400.), false, true);
        assert!(tiny.bar_icons && tiny.bar_len <= ICON_BAR_LEN);
        assert_eq!(tiny.crumb_len, canvas_rect(500., 400.).w - 2. * POPOUT_GAP);
        // Nothing overlaps at the smallest window.
        let m = canvas_rect(MIN_W, MIN_H);
        let p = popouts(m, false, true);
        assert!(p.crumb_len <= m.w && p.bar_len <= m.w);
    }

    #[test]
    fn the_top_bars_right_block_is_exactly_the_side_card_and_its_margins() {
        for (w, collapsed) in [
            (2240., false),
            (1600., false),
            (1280., true),
            (1000., false),
        ] {
            let m = menu_with(w, Some(352.), collapsed, true);
            match top_ctl_w(&m, 352.) {
                // Sidebar + main card + this block fill the window: the search bar's space
                // (between brand and block) is the main card.
                Some(c) => assert_eq!(m.sidebar_w + m.main_w + c, w, "{w}"),
                None => assert!(!m.side, "{w}"),
            }
        }
        assert!(menu(959., None).forced && !menu(960., None).forced);
    }

    #[test]
    fn a_collapsed_side_card_leaves_a_strip_while_the_main_card_keeps_its_minimum() {
        // 1600: the strip is 40 + 16, the main card takes the rest.
        let m = menu_with(1600., Some(352.), false, false);
        assert!(m.strip && !m.side);
        assert_eq!(m.main_w, 1600. - 240. - STRIP_W - 16.);
        // The top bar's block is then the controls' own width.
        assert_eq!(top_ctl_w(&m, 352.), None);
        // The smallest window still has room for it (icon sidebar).
        let n = menu_with(MIN_W, Some(352.), false, false);
        assert!(n.strip && !n.side);
        assert_eq!(n.main_w, MIN_W - SIDEBAR_ICONS_W - STRIP_W - 16.);
        // No side card asked for: no strip either; a request pane never collapses (the caller
        // passes side_open = true for it).
        assert!(!menu_with(1600., None, false, false).strip);
    }

    #[test]
    fn the_palette_drops_under_the_search_bar() {
        // 1600 x 1000 with a side card: main card 240..1220, bar 560 centred, palette 640 wide
        // starting at the bar's left edge, at most 584 high.
        let m = menu(1600., Some(352.));
        let r = palette_drop(1000., &m);
        assert_eq!(
            (r.x, r.y, r.w, r.h),
            (240. + (980. - 560.) / 2., 56., 640., 584.)
        );
        // Never out of the main card, however narrow.
        for w in [MIN_W, 900., 1280., 2240.] {
            let m = menu(w, Some(352.));
            let r = palette_drop(MIN_H, &m);
            assert!(
                r.x >= m.sidebar_w && r.x + r.w <= m.sidebar_w + m.main_w,
                "{w}"
            );
            assert_eq!(r.h, MIN_H - 80.);
        }
    }

    #[test]
    fn menu_columns_give_way_in_order() {
        // Design: full sidebar, side card, the mockup's main card (1600 - 240 - 352 - 28).
        let d = menu(1600., Some(352.));
        assert_eq!(
            (d.sidebar_w, d.icons, d.side, d.main_w),
            (240., false, true, 980.)
        );
        // misc-6's request pane at design.
        assert_eq!(menu(1600., Some(692.)).main_w, 640.);
        // 1280: the details card stays, the request pane would squeeze the list: it hides.
        assert!(menu(1280., Some(352.)).side);
        let r = menu(1280., Some(692.));
        assert!(!r.side);
        assert_eq!(r.main_w, 1280. - 240. - 16.);
        // 1000: the side card hides before the sidebar narrows.
        let s = menu(1000., Some(352.));
        assert!(!s.side && !s.icons);
        // Narrow: icons.
        let n = menu(MIN_W, Some(352.));
        assert!(n.icons && !n.side);
        assert_eq!(n.main_w, MIN_W - SIDEBAR_ICONS_W - 16.);
        // Large: everything shown, the main card takes the rest.
        assert_eq!(menu(2240., Some(352.)).main_w, 2240. - 240. - 352. - 28.);
        assert_eq!(menu(1600., None).main_w, 1600. - 240. - 16.);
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
    fn cards_drop_before_they_squash() {
        // menu-1's three pick-up cards at design (924 inner), and fewer when narrower.
        assert_eq!(cards_that_fit(924., 3, 240., 12.), 3);
        assert_eq!(cards_that_fit(604., 3, 240., 12.), 2);
        assert_eq!(cards_that_fit(200., 3, 240., 12.), 1);
        assert_eq!(cards_that_fit(5000., 3, 240., 12.), 3);
        assert_eq!(cards_that_fit(500., 0, 240., 12.), 0);
    }

    #[test]
    fn table_columns_shrink_then_hide_in_order() {
        let design = [Some(236.), Some(124.), Some(78.), Some(115.), None];
        let min = [140., 90., 50., 80., 90.];
        let drop = [2, 1, 4, 3];
        let at = |w| table_columns(w, &design, &min, &drop, 44., 12.);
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

    #[test]
    fn miller_drops_the_leftmost() {
        let w = [230., 230., 380.];
        // Design (1344 wide): all three and the preview.
        assert_eq!(miller(1344., &w, 280.), (0, true));
        // 1024: the leftmost goes so the preview gets 414.
        assert_eq!(miller(1024., &w, 280.), (1, true));
        // 744: two columns fit, the preview (134) does not.
        assert_eq!(miller(744., &w, 280.), (1, false));
        // Tiny: the last column always stays.
        assert_eq!(miller(200., &w, 280.), (2, false));
    }

    #[test]
    fn overlays_sit_at_their_mockup_place_and_fit_smaller_windows() {
        // misc-5 palette at 360,132 and misc-7 sheet at 240,84.
        let p = overlay(1600., 1000., (880., 584.), 132.);
        assert_eq!((p.x, p.y, p.w, p.h), (360., 132., 880., 584.));
        let s = overlay(1600., 1000., (1120., 848.), 84.);
        assert_eq!((s.x, s.y, s.w, s.h), (240., 84., 1120., 848.));
        // Smaller: inside the margins, centred horizontally.
        let s = overlay(1000., 640., (1120., 848.), 84.);
        assert_eq!((s.x, s.w, s.h), (24., 952., 592.));
        assert!((s.y - (640. - 592.) * 84. / 152.).abs() < 1e-3);
        // Free height under the margins: it never goes above the margin-less centre.
        let s = overlay(1000., 560., (1120., 848.), 84.);
        assert!(s.y >= 0. && s.y + s.h <= 560.);
        // Larger: the same size, centred.
        let p = overlay(2240., 1300., (880., 584.), 132.);
        assert_eq!((p.x, p.w, p.h), (680., 880., 584.));
        assert!(p.y > 132. && p.y + p.h < 1300.);
        assert_eq!(sheet_top(1000., 90.), (90., 886.));
        assert_eq!(sheet_top(500., 90.).0, 45.);
    }
}
