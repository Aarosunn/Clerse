use super::*;
use crate::motion::{desktop_asks, force_on, hold_clock};
use gpui::{
    Context, Entity, Modifiers, Render, TestAppContext, VisualTestContext, div, point, px, size,
};
use std::time::Duration;

const ZOOMS: [f32; 3] = [0.5, 1., 2.];
const SCALE: f32 = 2.;

struct Page {
    lines: Vec<TerminalLine>,
    cursor: Option<TerminalCursor>,
    height: f32,
    renders: usize,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let screen = terminal_screen("t", self.lines.clone(), self.cursor);
        (div().w_full().h(u(self.height)).overflow_hidden()).child(screen)
    }
}

fn line(pieces: Vec<TerminalPiece>) -> TerminalLine {
    TerminalLine {
        row: pieces.into(),
        selected: 0..0,
    }
}

fn words(text: &str) -> TerminalLine {
    line(vec![TerminalPiece::new(0, text.len(), text.to_string())])
}

fn show(
    lines: Vec<TerminalLine>,
    cursor: Option<TerminalCursor>,
    cx: &mut TestAppContext,
) -> (Entity<Page>, &mut VisualTestContext) {
    cx.use_text_system(gpui_platform::headless().text_system());
    cx.update(crate::fonts::register);
    hold_clock(0.);
    let page = Page {
        lines,
        cursor,
        height: 600.,
        renders: 0,
    };
    let (page, cx) = cx.add_window_view(|_, _| page);
    cx.simulate_resize(size(px(4000.), px(1400.)));
    cx.run_until_parked();
    (page, cx)
}

fn change(page: &Entity<Page>, cx: &mut VisualTestContext, f: impl FnOnce(&mut Page)) {
    page.update(cx, |page, cx| {
        f(page);
        cx.notify();
    });
    cx.run_until_parked();
}

fn zoom(cx: &mut VisualTestContext, zoom: f32) {
    cx.update(|window, _| {
        window.set_rem_size(px(16. * zoom));
        window.refresh();
    });
    cx.run_until_parked();
}

fn boxes(cx: &mut VisualTestContext, fill: gpui::Hsla) -> Vec<[f32; 4]> {
    let fill = format!("{:?}", gpui::Background::from(fill));
    let mut boxes: Vec<_> = (cx.scene().iter())
        .filter(|line| line.contains(&fill))
        .map(|line| {
            let place = line.split_once(" seen").expect("a place").0;
            let n: Vec<f32> = (place.split([' ', 'x']).map(|n| n.parse().unwrap())).collect();
            [n[0], n[1], n[2], n[3]].map(|n| n / SCALE)
        })
        .collect();
    boxes.sort_by(|a: &[f32; 4], b| a[1].total_cmp(&b[1]));
    boxes
}

fn near(got: [f32; 4], want: [f32; 4]) -> bool {
    got.iter()
        .zip(want)
        .all(|(got, want)| (got - want).abs() <= 0.5)
}

fn cell_box(column: f32, row: f32, columns: f32) -> [f32; 4] {
    [14. + column * 7.8, 10. + row * 20., columns * 7.8, 20.]
}

fn letters_at(cx: &mut VisualTestContext) -> Vec<f32> {
    let mut at: Vec<f32> = cx.glyphs().iter().map(|g| g.at.x / SCALE).collect();
    at.sort_by(f32::total_cmp);
    at
}

fn cursor(column: usize, row: usize, shape: CursorShape, keys: bool) -> TerminalCursor {
    let at = TerminalCell { column, row };
    TerminalCursor { at, shape, keys }
}

#[test]
fn a_terminal_has_the_columns_and_rows_that_fit_at_every_zoom() {
    let rooms = [
        ((652., 500.), (80, 24)),
        ((651.9, 499.9), (79, 23)),
        ((1588., 1220.), (200, 60)),
        ((40., 30.), (8, 2)),
        ((0., 0.), (8, 2)),
    ];
    for zoom in ZOOMS {
        for ((w, h), (columns, rows)) in rooms {
            let grid = TerminalGrid::at(px(16. * zoom));
            assert_eq!(
                grid.fits(size(px(w * zoom), px(h * zoom))),
                TerminalSize { columns, rows },
                "{w} x {h} at {zoom}"
            );
        }
    }
}

#[test]
fn a_point_gives_the_cell_under_it_or_the_nearest_at_every_zoom() {
    let screen = TerminalSize {
        columns: 200,
        rows: 60,
    };
    let middle = |column: f32, row: f32| (14. + (column + 0.5) * 7.8, 10. + (row + 0.5) * 20.);
    let points = [
        (middle(0., 0.), (0, 0)),
        (middle(7., 3.), (7, 3)),
        (middle(199., 59.), (199, 59)),
        ((2., middle(0., 5.).1), (0, 5)),
        ((-300., middle(0., 5.).1), (0, 5)),
        ((5000., middle(0., 5.).1), (199, 5)),
        ((middle(9., 0.).0, 3.), (9, 0)),
        ((middle(9., 0.).0, 5000.), (9, 59)),
    ];
    for zoom in ZOOMS {
        for ((x, y), (column, row)) in points {
            let grid = TerminalGrid::at(px(16. * zoom));
            assert_eq!(
                grid.cell_at(screen, point(px(x * zoom), px(y * zoom))),
                TerminalCell { column, row },
                "{x}, {y} at {zoom}"
            );
        }
    }
}

#[gpui::test]
fn a_letter_stands_at_its_column_after_an_emoji_and_chinese_signs(cx: &mut TestAppContext) {
    let letters = "x".repeat(190);
    let apart = line(vec![
        TerminalPiece::new(0, 2, "\u{1f980}"),
        TerminalPiece::new(2, 4, "\u{4e2d}\u{6587}"),
        TerminalPiece::new(6, 190, letters.clone()),
    ]);
    let together = line(vec![TerminalPiece::new(
        0,
        196,
        format!("\u{1f980}\u{4e2d}\u{6587}{letters}"),
    )]);
    for row in [apart, together] {
        let mut app = cx.new_app();
        let (_, cx) = show(vec![row], None, &mut app);
        for by in ZOOMS {
            zoom(cx, by);
            let lines: Vec<f32> = cx.glyphs().iter().map(|g| g.at.y / SCALE).collect();
            let off = |y: &f32| (y - lines[0]).abs() > 0.5;
            assert!(!lines.iter().any(off), "one line for all: {lines:?}");
            let drawn = letters_at(cx);
            for (nth, at) in drawn[drawn.len() - 190..].iter().enumerate() {
                let want = (14. + (6 + nth) as f32 * 7.8) * by;
                assert!((at - want).abs() < 0.5, "{nth} at {by}: {at}, not {want}");
            }
        }
    }
}

#[gpui::test]
fn signs_of_one_and_of_two_columns_stand_in_one_piece(cx: &mut TestAppContext) {
    let rows: [(&str, &[usize]); 7] = [
        ("\u{2502} \u{1f980} \u{2502}|", &[1, 1, 2, 1, 1, 1]),
        ("\u{279c} \u{4e2d}\u{6587}|", &[1, 1, 2, 2, 1]),
        ("\u{e9}\u{4e2d}e\u{301}|", &[1, 2, 1, 1]),
        ("\u{2764}\u{fe0f}\u{4e2d}|", &[1, 2, 1]),
        ("\u{2764}\u{fe0f}\u{4e2d}|", &[2, 2, 1]),
        ("\u{1f44d}\u{1f3fd}\u{4e2d}|", &[4, 2, 1]),
        ("\u{1f44d}\u{1f3fd}\u{4e2d}|", &[2, 2, 1]),
    ];
    let (page, cx) = show(vec![], None, cx);
    for (text, widths) in rows {
        let columns = widths.iter().sum();
        change(&page, cx, |page| {
            page.lines = vec![line(vec![TerminalPiece::new(3, columns, text)])];
            page.cursor = None;
        });
        let last = *letters_at(cx).last().expect("a letter");
        let want = 14. + (3 + columns - 1) as f32 * 7.8;
        assert!((last - want).abs() < 2.5, "{text}: {last}, not {want}");
        let mut at = 3;
        for &wide in widths {
            change(&page, cx, |page| {
                page.cursor = Some(cursor(at, 0, CursorShape::Block, true));
            });
            let drawn = boxes(cx, color(CREAM));
            let want = cell_box(at as f32, 0., wide as f32);
            assert!(near(drawn[0], want), "{text} at {at}: {drawn:?}");
            at += wide;
        }
    }
}

#[gpui::test]
fn the_two_hundredth_letter_has_not_drifted(cx: &mut TestAppContext) {
    let mut bold = TerminalPiece::new(0, 200, "m".repeat(200));
    bold.bold = true;
    let (_, cx) = show(vec![words(&"m".repeat(200)), line(vec![bold])], None, cx);
    for by in ZOOMS {
        zoom(cx, by);
        let drawn = letters_at(cx);
        assert_eq!(drawn.len(), 400);
        for (nth, at) in drawn.iter().enumerate() {
            let want = (14. + (nth / 2) as f32 * 7.8) * by;
            assert!((at - want).abs() < 0.5, "{nth} at {by}: {at}, not {want}");
        }
    }
}

#[test]
fn letters_never_join_into_one_sign() {
    let css = include_str!("../../../../../../docs/artifact/versions/v3/term.css");
    assert!(css.contains(r#"font-feature-settings: "liga" 0, "calt" 0;"#));
    let font = font_of(&TerminalPiece::new(0, 2, "->"));
    let off = [("liga".to_string(), 0), ("calt".to_string(), 0)];
    assert_eq!(font.features.tag_value_list(), off);
}

#[gpui::test]
fn bold_and_italic_can_be_told_from_plain(cx: &mut TestAppContext) {
    let mut looks = [0, 1, 2].map(|at| TerminalPiece::new(at, 1, "a"));
    looks[1].bold = true;
    looks[2].italic = true;
    let (_, cx) = show(vec![line(looks.to_vec())], None, cx);
    let mut fonts = cx.glyphs();
    fonts.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    assert_ne!(fonts[0].glyph.0, fonts[1].glyph.0, "bold");
    let dimmer = color(TERMINAL_TEXT).opacity(TERMINAL_ITALIC_ALPHA);
    let dimmer = format!("{dimmer:?}");
    let scene = cx.scene();
    assert_eq!(scene.iter().filter(|l| l.contains(&dimmer)).count(), 1);
}

#[gpui::test]
fn a_selection_covers_exactly_its_columns(cx: &mut TestAppContext) {
    let mut lines = vec![words("cargo test"), words("ok"), words("done")];
    lines[0].selected = 3..10;
    lines[2].selected = 0..1;
    let (_, cx) = show(lines, None, cx);
    let drawn = boxes(cx, color_a(TERMINAL_SELECTION_A));
    assert_eq!(drawn.len(), 2, "{drawn:?}");
    assert!(near(drawn[0], cell_box(3., 0., 7.)), "{drawn:?}");
    assert!(near(drawn[1], cell_box(0., 2., 1.)), "{drawn:?}");
    let fill = format!("{:?}", color_a(TERMINAL_SELECTION_A));
    let scene = cx.scene();
    let first = scene.iter().position(|l| l.contains(&fill));
    let words = scene.iter().position(|l| l.contains("sprite"));
    assert!(words < first, "it lies over the words, as in the drawing");
}

#[gpui::test]
fn a_piece_has_its_ground_and_its_lines_over_all_its_columns(cx: &mut TestAppContext) {
    let mut marked = TerminalPiece::new(4, 6, "\u{4e2d} ok ");
    marked.ground = Some(TERMINAL_COLOURS[4]);
    marked.underline = true;
    marked.struck = true;
    marked.ink = TERMINAL_COLOURS[1];
    let (_, cx) = show(vec![words("a"), line(vec![marked])], None, cx);
    let ground = boxes(cx, color(TERMINAL_COLOURS[4]));
    assert_eq!(ground.len(), 1, "{ground:?}");
    assert!(near(ground[0], cell_box(4., 1., 6.)), "{ground:?}");
    let ink = format!("{:?}", color(TERMINAL_COLOURS[1]));
    let scene = cx.scene();
    let lines = (scene.iter()).filter(|l| l.contains("underline") && l.contains(&ink));
    let wide = format!("{}x", (6. * 7.8 * SCALE).round());
    let wide = lines.filter(|l| l.contains(&wide)).count();
    assert_eq!(wide, 2, "{scene:#?}");
}

#[gpui::test]
fn only_a_changed_row_is_laid_out_again(cx: &mut TestAppContext) {
    let lines: Vec<_> = (0..20).map(|n| words(&format!("line {n}"))).collect();
    let (page, cx) = show(lines, None, cx);
    let mut before = laid_rows();
    let mut laid = || laid_rows() - std::mem::replace(&mut before, laid_rows());
    change(&page, cx, |_| {});
    assert_eq!(laid(), 0, "nothing changed");
    change(&page, cx, |page| page.lines[7] = words("another"));
    assert_eq!(laid(), 1, "one row changed");
    change(&page, cx, |page| {
        page.lines.remove(0);
        page.lines.push(words("line 20"));
    });
    assert_eq!(laid(), 1, "all rows moved up for a new one");
    change(&page, cx, |page| {
        page.lines[3].selected = 0..4;
        page.cursor = Some(cursor(2, 5, CursorShape::Block, true));
    });
    assert_eq!(laid(), 0, "a selection and the cursor change no row");
}

#[gpui::test]
fn a_row_out_of_sight_is_not_laid_out(cx: &mut TestAppContext) {
    let (page, cx) = show(vec![], None, cx);
    let before = laid_rows();
    change(&page, cx, |page| {
        page.height = 90.;
        page.lines = (0..500).map(|n| words(&format!("line {n}"))).collect();
    });
    assert_eq!(laid_rows() - before, 4);
}

#[gpui::test]
fn the_cursor_blinks_without_drawing_the_window_again(cx: &mut TestAppContext) {
    force_on();
    let block = cursor(1, 0, CursorShape::Block, true);
    let (page, cx) = show(vec![words("ls")], Some(block), cx);
    let renders = page.read_with(cx, |page, _| page.renders);
    let full = |cx: &mut VisualTestContext, ms: f64| {
        hold_clock(ms);
        cx.frame_now();
        boxes(cx, color(CREAM))
    };
    assert!(near(full(cx, 0.)[0], cell_box(1., 0., 1.)));
    for (ms, shown) in [(549., 1), (551., 0), (1099., 0), (1101., 1), (1651., 0)] {
        assert_eq!(full(cx, ms).len(), shown, "after {ms} ms");
    }
    assert_eq!(page.read_with(cx, |page, _| page.renders), renders);
    change(&page, cx, |page| {
        page.cursor = Some(cursor(0, 0, CursorShape::Block, true));
    });
    assert_eq!(full(cx, 1700.).len(), 1, "full where it has just come to");
    assert_eq!(full(cx, 2250.).len(), 0, "and blinking from then on");
}

#[gpui::test]
fn without_motion_the_cursor_stays(cx: &mut TestAppContext) {
    let block = cursor(1, 0, CursorShape::Block, true);
    let (_, cx) = show(vec![words("ls")], Some(block), cx);
    desktop_asks(true);
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    for ms in [0., 600., 1200.] {
        hold_clock(ms);
        cx.frame_now();
        assert_eq!(boxes(cx, color(CREAM)).len(), 1, "after {ms} ms");
    }
}

#[gpui::test]
fn each_cursor_has_its_shape_and_none_is_full_without_the_keys(cx: &mut TestAppContext) {
    let (page, cx) = show(vec![words("ab")], None, cx);
    assert_eq!(boxes(cx, color(CREAM)).len(), 0);
    let [x, y, w, h] = cell_box(1., 0., 1.);
    let shapes = [
        (CursorShape::Block, [x, y, w, h]),
        (CursorShape::Bar, [x, y, 2., h]),
        (CursorShape::Underline, [x, y + 18., w, 2.]),
    ];
    for (shape, want) in shapes {
        change(&page, cx, |page| {
            page.cursor = Some(cursor(1, 0, shape, true));
        });
        let drawn = boxes(cx, color(CREAM));
        assert_eq!(drawn.len(), 1, "{shape:?}");
        assert!(near(drawn[0], want), "{shape:?}: {drawn:?}");
        change(&page, cx, |page| {
            page.cursor = Some(cursor(1, 0, shape, false));
        });
        assert_eq!(boxes(cx, color(CREAM)).len(), 0, "{shape:?}");
        let line = format!("{:?}", color(TERMINAL_DIM));
        assert!(cx.scene().iter().any(|l| l.contains(&line)), "{shape:?}");
    }
    change(&page, cx, |page| {
        page.cursor = Some(cursor(0, 9, CursorShape::Block, true));
    });
    assert_eq!(boxes(cx, color(CREAM)).len(), 0, "below the last row");
}

#[gpui::test]
fn the_sign_under_a_block_is_drawn_dark_and_a_wide_one_is_covered_whole(cx: &mut TestAppContext) {
    let row = line(vec![TerminalPiece::new(0, 6, "a\u{4e2d}bcd")]);
    let (page, cx) = show(vec![row], Some(cursor(4, 0, CursorShape::Block, true)), cx);
    let dark = format!("{:?}", color(TERMINAL_BG));
    let mut dark_signs = || {
        let scene = cx.scene();
        let dark = (scene.iter()).filter(|l| l.contains("sprite") && l.contains(&dark));
        dark.count()
    };
    assert_eq!(dark_signs(), 1);
    change(&page, cx, |page| {
        page.cursor = Some(cursor(1, 0, CursorShape::Block, true));
    });
    let drawn = boxes(cx, color(CREAM));
    assert!(near(drawn[0], cell_box(1., 0., 2.)), "{drawn:?}");
}

#[test]
fn every_colour_but_black_can_be_read_on_the_background() {
    let light = |hex: u32| {
        let part = |shift: u32| {
            let c = f64::from((hex >> shift) & 0xFF) / 255.;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    };
    for (n, hex) in TERMINAL_COLOURS.into_iter().enumerate().skip(1) {
        let contrast = (light(hex) + 0.05) / (light(TERMINAL_BG) + 0.05);
        assert!(contrast >= 3., "colour {n}: {contrast:.2}");
    }
}

fn left_alone(cx: &mut TestAppContext) -> &mut VisualTestContext {
    force_on();
    let block = cursor(1, 0, CursorShape::Block, true);
    let (_, cx) = show(vec![words("ls")], Some(block), cx);
    cx.executor().advance_clock(Duration::from_secs(16));
    hold_clock(16_000.);
    assert!(!crate::motion::cursor_shows(16_000.), "in the dark half");
    cx.frame_now();
    cx
}

fn draws(cx: &mut VisualTestContext) -> u64 {
    cx.update(|window, _| window.draw_counters().draws)
}

#[gpui::test]
fn a_cursor_nobody_touches_rests(cx: &mut TestAppContext) {
    let cx = left_alone(cx);
    assert_eq!(boxes(cx, color(CREAM)).len(), 1, "it rests full");
    let rested = draws(cx);
    for _ in 0..10 {
        cx.next_frame();
    }
    assert_eq!(draws(cx), rested, "frames drawn for a resting cursor");
}

#[gpui::test]
fn a_resting_cursor_wakes_visible_and_blinks(cx: &mut TestAppContext) {
    let cx = left_alone(cx);
    let rested = draws(cx);
    cx.simulate_mouse_move(point(px(5.), px(5.)), None, Modifiers::default());
    for (ms, shown) in [(16_000., 1), (16_551., 0), (17_101., 1)] {
        hold_clock(ms);
        cx.frame_now();
        assert_eq!(boxes(cx, color(CREAM)).len(), shown, "at {ms} ms");
    }
    assert!(draws(cx) >= rested + 3, "it is drawn again");
}
