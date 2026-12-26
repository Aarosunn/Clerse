use super::stream::start_turn;
use super::*;
use clerse_theme::components as ui;
use gpui::Bounds;

const TABLE: &str = "| Module | What it does | Worst input | What happens |\n|---|---|---|---|\n\
    | `median.py` | Middle value of a list; averages the two middle ones for an even length | `[]` | \
    `IndexError`. Empty input is not checked, so the index is past the end |\n\
    | `slug.py` | Lowercases and **turns runs** of other characters into one dash | `\"Caf\u{e9}\"` | \
    Returns `\"caf-d-j-and-all-that-follows-in-one-word\"`. Accents are lost |\n\
    | `n` | Pneumonoultramicroscopicsilicovolcanoconiosis, [see](https://a.b) | 0 | |\n";

struct Page {
    blocks: Vec<ui::Block>,
    w: f32,
    body: f32,
}

impl gpui::Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        let md = ui::markdown(&self.blocks, self.body);
        gpui::div().w(px(self.w)).flex().child(md)
    }
}

type Cell = (Vec<ui::Inline>, Bounds<Pixels>);

fn cells_at(cx: &mut VisualTestContext, text: &str, w: f32, body: f32) -> Vec<Vec<Cell>> {
    let blocks = crate::markdown::parse(text, false);
    let ui::Block::Table(table) = &blocks[0] else {
        panic!("a table: {blocks:?}")
    };
    let page = Page {
        blocks: blocks.clone(),
        w,
        body,
    };
    cx.update(|window, cx| window.replace_root(cx, |_, _| page));
    cx.simulate_resize(gpui::size(px(w), px(3000.)));
    cx.run_until_parked();
    let place = |r: usize, c: usize, cx: &mut VisualTestContext| {
        let name = sel(format!("md-cell-{r}-{c}"));
        cx.debug_bounds(name).expect(name)
    };
    let all = std::iter::once(&table.header)
        .chain(&table.rows)
        .enumerate();
    all.map(|(r, cells)| {
        let cells = cells.iter().enumerate();
        cells
            .map(|(c, text)| (text.clone(), place(r, c, cx)))
            .collect()
    })
    .collect()
}

fn lines(cx: &mut VisualTestContext, text: &[ui::Inline], font: f32, width: f32) -> usize {
    let part = |i: &ui::Inline| match i.code {
        true => format!("\u{202f}{}\u{202f}", i.text),
        false => i.text.clone(),
    };
    let text: String = text.iter().map(part).collect();
    cx.update(|window, _| {
        let run = window.text_style().to_run(text.len());
        let system = window.text_system();
        let shaped = system.shape_text(text.into(), px(font), &[run], Some(px(width)), None);
        shaped.unwrap()[0].wrap_boundaries().len() + 1
    })
}

#[gpui::test]
fn every_cell_shows_all_its_text_at_any_width(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let body = 14.;
    let font = body * 0.93;
    let mut heights = vec![];
    for w in [330., 470., 677., 900., 1500.] {
        let rows = cells_at(cx, TABLE, w, body);
        for (r, cells) in rows.iter().enumerate() {
            let mut most = 1;
            for (c, (text, at)) in cells.iter().enumerate() {
                let head = &rows[0][c].1;
                assert_eq!((at.left(), at.right()), (head.left(), head.right()));
                assert_eq!(at.top(), cells[0].1.top(), "side by side");
                assert!(at.left() >= px(0.) && at.right() <= px(w), "{w}: {at:?}");
                let inside = f32::from(at.size.width) - 1.5 * font;
                assert!(inside > 0., "{w}: {at:?}");
                most = most.max(lines(cx, text, font, inside));
            }
            let row = f32::from(cells[0].1.size.height);
            let want = most as f32 * font * clerse_theme::tokens::PROSE_LINE + 0.9 * font;
            assert!((row - want).abs() < 2., "{w}, row {r}: {row}, not {want}");
        }
        let (first, last) = (&rows[0][0].1, &rows.last().unwrap()[0].1);
        heights.push(last.bottom() - first.top());
        if w > 600. {
            let short = f32::from(rows[1][0].1.size.width) - 1.5 * font;
            assert_eq!(lines(cx, &rows[1][0].0, font, short), 1);
            assert!(rows[0][0].1.size.width < rows[0][1].1.size.width);
        }
    }
    assert!(heights.is_sorted_by(|a, b| a > b), "{heights:?}");
}

#[gpui::test]
fn a_table_of_many_columns_scrolls_sideways(cx: &mut TestAppContext) {
    let row = |of: &str| {
        let cells = (0..12).map(|i| format!(" {of} {i} and more words "));
        format!("|{}|\n", cells.collect::<Vec<_>>().join("|"))
    };
    let text = row("Head") + &"|---".repeat(12) + "|\n" + &row("Cell");
    let blocks = crate::markdown::parse(&text, false);
    let (_, cx) = cx.add_window_view(|_, _| Page {
        blocks,
        w: 677.,
        body: 14.,
    });
    let last = |cx: &mut VisualTestContext| cx.debug_bounds("md-cell-1-11").unwrap();
    let before = last(cx);
    assert!(before.right() > px(677.), "{before:?}");
    assert!(before.size.width > px(60.), "still wide enough to read");
    let mut wheel = |x: f32, y: f32| {
        cx.simulate_event(gpui::ScrollWheelEvent {
            position: point(px(300.), px(20.)),
            delta: gpui::ScrollDelta::Pixels(point(px(x), px(y))),
            ..Default::default()
        });
        cx.run_until_parked();
        last(cx)
    };
    assert_eq!(wheel(0., -50.), before);
    let at = wheel(-5000., 0.);
    assert!(at.right() <= px(677.) && at.left() > px(500.), "{at:?}");
}

fn says(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str, secs: f64) {
    let delta = Event::AssistantDelta {
        node_id: 4,
        text: text.into(),
        offset: None,
    };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(delta)));
    for _ in 0..(secs * 20.) as usize {
        advance_chats(cx, 0.05);
    }
}

#[gpui::test]
fn the_columns_stand_still_while_a_row_comes_in(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    start_turn(&wb, cx);
    let columns = |cx: &mut VisualTestContext| -> Vec<(Pixels, Pixels)> {
        (0..4)
            .map(|c| cx.debug_bounds(sel(format!("md-cell-0-{c}"))).unwrap())
            .map(|b| (b.left(), b.right()))
            .collect()
    };
    let mut parts = TABLE.split_inclusive('\n');
    let head: String = parts.by_ref().take(2).collect();
    says(&wb, cx, &head, 1.);
    let mut moves = 0;
    let mut was = columns(cx);
    for (r, row) in parts.enumerate() {
        for (i, piece) in row.split_inclusive(' ').enumerate() {
            says(&wb, cx, piece, 0.2);
            let now = columns(cx);
            if now != was {
                moves += 1;
                assert!(i < 2, "row {r} moved them at its piece {i}: {piece}");
            }
            was = now;
        }
    }
    assert!((1..=3).contains(&moves), "{moves}");
}

fn long_table(rows: usize) -> String {
    let row =
        |i| format!("| `file_{i}.rs` | some words that wrap in a narrow column, row {i} | {i} |\n");
    let rows: String = (0..rows).map(row).collect();
    format!("| File | What it does | n |\n|---|---|---|\n{rows}")
}

fn work(cx: &mut VisualTestContext, f: impl FnOnce(&mut VisualTestContext)) -> [u64; 3] {
    let count = |cx: &mut VisualTestContext| {
        let c = cx.update(|w, _| w.draw_counters());
        [c.draws, c.layouts, c.shapes]
    };
    let before = count(cx);
    f(cx);
    let after = count(cx);
    std::array::from_fn(|i| after[i] - before[i])
}

fn frames(cx: &mut VisualTestContext, frames: usize) {
    for _ in 0..frames {
        cx.next_frame();
    }
}

#[gpui::test]
fn a_long_table_that_stands_is_not_laid_out_again(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    start_turn(&wb, cx);
    let text = |text: &str| Event::AssistantDelta {
        node_id: 4,
        text: text.into(),
        offset: None,
    };
    let told = |cx: &mut VisualTestContext, t: &str| {
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(text(t))));
    };
    told(cx, &long_table(200));
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(5));
        cx.next_frame();
    }
    let row = work(cx, |cx| {
        told(cx, "| `one.rs` | more | 1 |\n");
        frames(cx, 20);
    });
    told(cx, "\nAnd so on.");
    frames(cx, 60);
    let under = work(cx, |cx| {
        for _ in 0..10 {
            told(cx, " word");
            frames(cx, 6);
        }
    });
    let over = cx.debug_bounds("composer-box").unwrap().center() - point(px(0.), px(200.));
    let row_at = |cx: &mut VisualTestContext| {
        let all =
            (0..=201).filter_map(|r| Some((r, cx.debug_bounds(sel(format!("md-cell-{r}-1")))?)));
        let at = all
            .into_iter()
            .find(|(_, b)| b.top() <= over.y && over.y < b.bottom());
        at.expect("a row of the table under the pointer").0
    };
    let was = row_at(cx);
    let scrolled = work(cx, |cx| {
        for _ in 0..10 {
            cx.simulate_event(gpui::ScrollWheelEvent {
                position: over,
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(60.))),
                ..Default::default()
            });
            frames(cx, 2);
        }
    });
    let now = row_at(cx);
    assert!(now + 5 < was, "the chat went from row {was} to {now}");
    println!(
        "(frames, layouts, shapes): a row more {row:?}, under it {under:?}, scrolled {scrolled:?}"
    );
    assert!(row[2] < 60, "{row:?}");
    for [frames, layouts, shapes] in [under, scrolled] {
        assert!(
            frames >= 10 && layouts < 300 * frames,
            "{layouts} in {frames}"
        );
        assert!(shapes < 60, "{shapes}");
    }
}

#[gpui::test]
fn a_line_of_very_many_marks_is_drawn(cx: &mut TestAppContext) {
    const ALONE: &str = "CLERSE_TEST_DRAWS_MANY_MARKS";
    if std::env::var_os(ALONE).is_none() {
        let (_, module) = module_path!().split_once("::").unwrap();
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("{module}::a_line_of_very_many_marks_is_drawn"),
            ])
            .env(ALONE, "1")
            .output()
            .unwrap();
        let said = [run.stdout, run.stderr].concat();
        let said = String::from_utf8_lossy(&said);
        assert!(
            run.status.success() && said.contains("1 passed"),
            "{}: {said}",
            run.status
        );
        return;
    }
    let cx = cx.add_empty_window();
    for mark in ["> ", "- ", "1. "] {
        let blocks = crate::markdown::parse(&(mark.repeat(20_000) + "word"), false);
        let (w, body) = (330., 14.);
        let page = Page { blocks, w, body };
        cx.update(|window, cx| window.replace_root(cx, |_, _| page));
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_column_stands_as_its_mark_says_and_so_do_its_links(cx: &mut TestAppContext) {
    let press = ui::OnLinkPress(std::rc::Rc::new(|_, _| {}));
    cx.update(|cx| cx.set_global(press));
    let cx = cx.add_empty_window();
    let (body, w) = (14., 300.);
    let pad = 0.75 * body * 0.93;
    let long = "a link of so many words that it needs more than one row in here";
    for (mark, left, right) in [(":--", 1., 0.), (":-:", 1., 1.), ("--:", 0., 1.)] {
        for (words, rows) in [("x", 1), (long, 2)] {
            let table = format!("| Head |\n|{mark}|\n| [{words}](https://a.b) |\n");
            let cell = cells_at(cx, &table, w, body)[1][0].1;
            for row in 0..rows {
                let link = cx.debug_bounds(sel(format!("md-link-0-{row}"))).unwrap();
                let before = f32::from(link.left() - cell.left()) - pad;
                let after = f32::from(cell.right() - link.right()) - pad;
                let free = before + after;
                assert!(free > 8., "{mark} {words}: no free room to see it by");
                let want = free * right / (left + right);
                assert!(
                    (before - want).abs() < 2.,
                    "{mark} {words}: {before} of {free}"
                );
            }
        }
    }
}

fn painted(cx: &mut VisualTestContext, within: Bounds<Pixels>, look: &str) -> Vec<[f32; 3]> {
    let scale = cx.update(|w, _| w.scale_factor());
    let scene = cx.scene();
    let drawn = scene.iter().filter(|l| l.contains(look)).map(|line| {
        let numbers = line.split([' ', 'x']).take(3);
        let at: Vec<f32> = numbers.map(|n| n.parse::<f32>().unwrap() / scale).collect();
        [at[1], at[0], at[0] + at[2]]
    });
    let inside = |[y, left, right]: &[f32; 3]| {
        let middle = gpui::point(px((left + right) / 2.), px(*y));
        within.contains(&middle)
    };
    let mut rows: Vec<_> = drawn.filter(inside).collect();
    rows.sort_by(|a, b| a[0].total_cmp(&b[0]));
    rows
}

#[gpui::test]
fn what_marks_words_in_an_aligned_cell_stands_where_the_words_do(cx: &mut TestAppContext) {
    let press = ui::OnLinkPress(std::rc::Rc::new(|_, _| {}));
    cx.update(|cx| cx.set_global(press));
    let cx = cx.add_empty_window();
    let (body, w) = (14., 300.);
    let pad = 0.75 * body * 0.93;
    let raised = clerse_theme::tokens::color(clerse_theme::tokens::WINDOW_RAISED);
    let raised = format!("{:?}", gpui::Background::from(raised));
    let long = "so many words that they need more than one row in here";
    for (open, close, look) in [
        ("`", "`", raised.as_str()),
        ("~~", "~~", " underline "),
        ("[", "](https://a.b)", " underline "),
    ] {
        for (mark, left, right) in [(":--", 1., 0.), (":-:", 1., 1.), ("--:", 0., 1.)] {
            for (words, rows) in [("xy", 1), (long, 2)] {
                for after in ["", " z"] {
                    let text = format!("{open}{words}{close}{after}");
                    let table = format!("| Head |\n|{mark}|\n| {text} |\n");
                    let cell = cells_at(cx, &table, w, body)[1][0].1;
                    let drawn = painted(cx, cell, look);
                    assert_eq!(drawn.len(), rows, "{mark} {text}: {drawn:?}");
                    let tail = [0., after.len() as f32 * 0.6 * body * 0.93];
                    for (row, [_, from, to]) in drawn.into_iter().enumerate() {
                        let tail = tail[usize::from(row + 1 == rows)];
                        let before = from - f32::from(cell.left()) - pad;
                        let behind = f32::from(cell.right()) - to - pad;
                        let free = before + behind - tail;
                        let want = free * right / (left + right);
                        assert!(
                            (before - want).abs() < 2.,
                            "{mark} {text}: {before} of {free}"
                        );
                    }
                }
            }
        }
    }
}
