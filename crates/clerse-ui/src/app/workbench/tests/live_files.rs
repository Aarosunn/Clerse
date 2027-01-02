use super::*;
use crate::viewer::view_win;
use clerse_protocol::{ToolCall, ViewItem, ViewKind, ViewState};
use std::path::Path;
use std::time::{Duration, SystemTime};

#[cfg(target_os = "linux")]
mod far;
mod typing;

pub(super) const CARD: &str = "win-1152921504606846977";
pub(super) const SECOND: Duration = Duration::from_secs(1);
const OLD: &str = "**Quick** words";

fn read_by_claude(m: &mut Model, path: &str) -> ViewItem {
    let call = ToolCall {
        id: "a".into(),
        name: "Read".into(),
        kind: fixtures::kind_of("Read"),
        input: json!({ "file_path": path }),
        result: Some(format!("1\t{OLD}")),
        ..Default::default()
    };
    let node = m.nodes.iter_mut().find(|n| n.id == 2).unwrap();
    node.content.tools = vec![call];
    crate::viewer::item_for_tool(node, 0).unwrap()
}

fn dropped(path: &str) -> ViewItem {
    ViewItem {
        kind: ViewKind::File,
        title: "a file".into(),
        node_id: None,
        tool_use_id: None,
        path: Some(path.into()),
        text: Some(OLD.into()),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    }
}

fn open_card<'a>(
    folder: &Path,
    item: impl FnOnce(&mut Model) -> ViewItem,
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let item = wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        m.projects[0].path = folder.display().to_string();
        item(m)
    });
    view_answer(&wb, cx, a_view(1, item));
    assert_eq!(CARD, format!("win-{}", view_win(1)));
    super::windows::stand_free(&wb, cx, view_win(1), 4000., 124.);
    let r = rect_of(&wb, cx, view_win(1));
    wb.update(cx, |t, _| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 1.;
        t.camera.pan = point(500. - r.x, 300. - r.y);
    });
    opened(cx);
    (wb, cx)
}

pub(super) fn open_read<'a>(
    path: &Path,
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let path = path.display().to_string();
    open_card(Path::new("/w"), |m| read_by_claude(m, &path), cx)
}

fn rows_without_blanks(cx: &mut VisualTestContext) -> Vec<String> {
    let rows = rows_with_places(CARD, cx).into_iter();
    rows.map(|(_, text)| text).collect()
}

pub(super) fn rows_with_places(
    card: &'static str,
    cx: &mut VisualTestContext,
) -> Vec<(f32, String)> {
    let mut body = cx.debug_bounds(card).expect("the card is drawn");
    let head = px(clerse_theme::tokens::VIEW_CARD_TAB_H);
    body.origin.y += head;
    body.size.height -= head;
    rows_inside(body, cx)
}

pub(super) fn rows_inside(
    body: gpui::Bounds<Pixels>,
    cx: &mut VisualTestContext,
) -> Vec<(f32, String)> {
    use clerse_theme::tokens::{mono_font, ui_font};
    let (scale, known) = cx.update(|w, _| {
        let mut known = HashMap::new();
        for family in [ui_font(), mono_font()] {
            for weight in [400., 500., 600.] {
                for letter in ('!'..='~').map(|c| c.to_string()).chain(["fi".into()]) {
                    let run = gpui::TextRun {
                        len: letter.len(),
                        font: gpui::Font {
                            weight: gpui::FontWeight(weight),
                            ..gpui::font(family.clone())
                        },
                        color: gpui::Hsla::default(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let system = w.text_system();
                    let text = letter.clone().into();
                    let shaped = system.shape_text(text, px(14.), &[run], None, None);
                    let run = &shaped.unwrap()[0].unwrapped_layout.runs[0];
                    if let [glyph] = &run.glyphs[..] {
                        known.insert((run.font_id, glyph.id), letter);
                    }
                }
            }
        }
        (w.scale_factor(), known)
    });
    let mut found: Vec<_> = (cx.glyphs().iter())
        .map(|g| (g.at.map(|v| px(v / scale)), known.get(&g.glyph)))
        .filter(|(at, _)| body.contains(at))
        .map(|(at, letter)| (f32::from(at.y).round() as i32, at, letter))
        .collect();
    found.sort_by(|a, b| (a.0, a.1.x).partial_cmp(&(b.0, b.1.x)).unwrap());
    let rows = found.chunk_by(|a, b| a.0.abs_diff(b.0) <= 2);
    let text = |row: &[(i32, Point<Pixels>, Option<&String>)]| {
        let letters = row.iter().map(|(.., letter)| letter.map_or("?", |l| l));
        (f32::from(row[0].1.y), letters.collect())
    };
    rows.map(text).collect()
}

pub(super) fn wait(cx: &mut VisualTestContext, by: Duration) {
    cx.executor().advance_clock(by);
    cx.run_until_parked();
}

fn replaced(path: &Path, text: &str) {
    let new = path.with_extension("new");
    std::fs::write(&new, text).unwrap();
    std::fs::rename(new, path).unwrap();
}

#[gpui::test]
fn an_md_card_shows_the_file_as_it_is_now_and_not_what_claude_read(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, "# Now\n\nOne **Zebra**\nof two\n\n- [x] done").unwrap();
    let path = path.display().to_string();
    let now = ["Now", "OneZebraoftwo", "done"];
    let (_wb, read) = open_card(Path::new("/w"), |m| read_by_claude(m, &path), cx);
    assert_eq!(rows_without_blanks(read), now);
    let (_wb, dropped) = open_card(Path::new("/w"), |_| dropped(&path), cx);
    assert_eq!(rows_without_blanks(dropped), now);
}

#[gpui::test]
fn an_open_md_card_shows_each_change_on_the_disk_within_a_second(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, "one").unwrap();
    let (_wb, cx) = open_read(&path, cx);
    assert_eq!(rows_without_blanks(cx), ["one"]);
    std::fs::write(&path, "one more").unwrap();
    wait(cx, SECOND);
    assert_eq!(rows_without_blanks(cx), ["onemore"], "written in place");
    replaced(&path, "a **new** file");
    wait(cx, SECOND);
    assert_eq!(
        rows_without_blanks(cx),
        ["anewfile"],
        "a new file over the old one"
    );
    std::fs::write(&path, "a **odd** file").unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
    wait(cx, SECOND);
    assert_eq!(rows_without_blanks(cx), ["aoddfile"], "as long as before");
    std::fs::write(&path, "").unwrap();
    wait(cx, SECOND);
    assert_eq!(
        rows_without_blanks(cx),
        [""; 0],
        "an empty file is an empty card"
    );
}

#[gpui::test]
fn an_md_card_says_why_it_cannot_show_the_file_and_shows_it_once_it_can(cx: &mut TestAppContext) {
    const MIB: usize = 1024 * 1024;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, "one").unwrap();
    let (_wb, cx) = open_read(&path, cx);
    let as_read = "1**Quick**words".to_string();
    let write = |bytes: &[u8]| std::fs::write(&path, bytes).unwrap();

    std::fs::remove_file(&path).unwrap();
    wait(cx, SECOND);
    let gone = "Notlive:thefileisgone".to_string();
    assert_eq!(rows_without_blanks(cx), [gone, as_read.clone()]);
    write(b"two");
    wait(cx, SECOND);
    assert_eq!(rows_without_blanks(cx), ["two"]);

    write(&vec![b'x'; 2 * MIB]);
    wait(cx, SECOND);
    let large = "Notlive:thefileislargerthan1MiB".to_string();
    assert_eq!(rows_without_blanks(cx), [large.clone(), as_read.clone()]);
    let largest = format!("Zebra{}", " ".repeat(MIB - 5));
    write(largest.as_bytes());
    wait(cx, SECOND);
    assert_eq!(
        rows_without_blanks(cx),
        ["Zebra"],
        "1 MiB is not larger than 1 MiB"
    );
    write(format!("{largest} ").as_bytes());
    wait(cx, SECOND);
    assert_eq!(
        rows_without_blanks(cx),
        [large, as_read.clone()],
        "one byte more is"
    );

    write(&[0xff, 0xfe, 0]);
    wait(cx, SECOND);
    let no_text = "Notlive:thefileisnottext".to_string();
    assert_eq!(rows_without_blanks(cx), [no_text, as_read.clone()]);

    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    wait(cx, SECOND);
    let folder = "Notlive:itisnotafile".to_string();
    assert_eq!(rows_without_blanks(cx), [folder, as_read]);
}

#[gpui::test]
fn an_md_card_that_may_not_read_its_file_says_so_without_the_systems_number(
    cx: &mut TestAppContext,
) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, "one").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let (_wb, cx) = open_read(&path, cx);
    wait(cx, SECOND);
    assert_eq!(
        rows_without_blanks(cx),
        [
            "Notlive:thefilecouldnotberead:Permissiondenied",
            "1**Quick**words"
        ]
    );
}

#[gpui::test]
fn a_relative_path_counts_from_the_folder_of_the_workspace(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs/a.md"), "**Zebra**").unwrap();
    let (_wb, cx) = open_card(dir.path(), |m| read_by_claude(m, "docs/a.md"), cx);
    assert_eq!(rows_without_blanks(cx), ["Zebra"]);
}

#[gpui::test]
fn only_a_file_card_of_an_md_file_is_live(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let edited = |m: &mut Model, path: &str| {
        let item = read_by_claude(m, path);
        let node = m.nodes.iter_mut().find(|n| n.id == 2).unwrap();
        let call = &mut node.content.tools[0];
        (call.name, call.kind) = ("Edit".into(), fixtures::kind_of("Edit"));
        call.input = json!({ "file_path": path, "old_string": "Quick", "new_string": "Quack" });
        ViewItem {
            kind: ViewKind::Diff,
            ..item
        }
    };
    for (name, live) in [("a.md", true), ("a.rs", false), ("a.txt", false)] {
        let path = dir.path().join(name);
        std::fs::write(&path, "**Zebra**").unwrap();
        let (_wb, cx) = open_read(&path, cx);
        let shows = if live { "Zebra" } else { "1**Quick**words" };
        assert_eq!(rows_without_blanks(cx), [shows], "{name}");
        let path = path.display().to_string();
        let (_wb, cx) = open_card(Path::new("/w"), |m| edited(m, &path), cx);
        let shows = rows_without_blanks(cx).concat();
        assert!(shows.contains("Quack"), "{name}: {shows}");
        assert!(!shows.contains("Zebra"), "{name}: {shows}");
    }
}

#[gpui::test]
fn frames_are_drawn_while_the_file_is_still_being_read(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, "one").unwrap();
    let (wb, cx) = open_read(&path, cx);
    std::fs::write(&path, "one more").unwrap();
    let clock = cx.executor();
    let clock = clock.dispatcher().as_test().unwrap();
    assert!(clock.advance_clock_to_next_timer());
    let left = |cx: &mut VisualTestContext| cx.debug_bounds(CARD).unwrap().left();
    let was = left(cx);
    for step in 1..=5 {
        cx.update(|w, cx| {
            wb.update(cx, |t, _| t.camera.pan.x += 10.);
            w.refresh();
            w.draw(cx).clear(cx);
        });
        assert_eq!(left(cx), was + px(10. * step as f32), "it moves");
        assert_eq!(
            rows_without_blanks(cx),
            ["one"],
            "nothing is read in a frame"
        );
    }
    cx.run_until_parked();
    assert_eq!(rows_without_blanks(cx), ["onemore"]);
}

#[gpui::test]
fn the_disk_is_looked_at_only_while_an_md_card_is_on_the_screen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, "one").unwrap();
    let (wb, cx) = open_read(&path, cx);
    let timers_in_ten_seconds = |cx: &mut VisualTestContext| {
        draw(cx);
        draw(cx);
        wait(cx, SECOND * 10);
        let until = cx.executor().now() + SECOND * 10;
        let mut timers = 0;
        while cx.executor().now() < until {
            let clock = cx.executor();
            if !clock
                .dispatcher()
                .as_test()
                .unwrap()
                .advance_clock_to_next_timer()
            {
                break;
            }
            timers += 1;
            cx.run_until_parked();
        }
        timers
    };
    let on_screen = |cx: &mut VisualTestContext, text: &str| {
        let timers = timers_in_ten_seconds(cx);
        assert!((10..=13).contains(&timers), "about one a second: {timers}");
        assert_eq!(rows_without_blanks(cx), [text]);
    };
    on_screen(cx, "one");

    let pan = |cx: &mut VisualTestContext, by: f32| {
        wb.update(cx, |t, cx| t.pan_by(by, 0., cx));
    };
    pan(cx, 9000.);
    assert_eq!(timers_in_ten_seconds(cx), 0, "it is off the screen");
    std::fs::write(&path, "two of it").unwrap();
    pan(cx, -9000.);
    on_screen(cx, "twoofit");

    super::clear::show_view(&wb, cx, View::Menu);
    assert_eq!(timers_in_ten_seconds(cx), 0, "the Hub lies over it");
    super::clear::show_view(&wb, cx, View::Canvas);
    on_screen(cx, "twoofit");

    let state = |cx: &mut VisualTestContext, state| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.views[0].state = state;
            l.dirty = true;
        });
    };
    state(cx, ViewState::Closed);
    assert_eq!(timers_in_ten_seconds(cx), 0, "it is closed");
    state(cx, ViewState::Open);
    opened(cx);
    on_screen(cx, "twoofit");
    state(cx, ViewState::Minimised);
    assert_eq!(timers_in_ten_seconds(cx), 0, "only its tab is there");
}

pub(super) fn wheel(cx: &mut VisualTestContext, by: f32, frames: usize) {
    let position = cx.debug_bounds(CARD).unwrap().center();
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(by))),
        ..Default::default()
    });
    for _ in 0..frames {
        cx.next_frame();
    }
}

#[gpui::test]
fn a_file_that_grows_does_not_move_what_is_read(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, "one").unwrap();
    let (_wb, cx) = open_read(&path, cx);
    wheel(cx, -100., 2);
    let more = (0..100).map(|i| format!("{i}\n\n")).collect::<String>();
    std::fs::write(&path, format!("one\n\n{more}")).unwrap();
    wait(cx, SECOND);
    draw(cx);
    assert_eq!(rows_without_blanks(cx)[..2], ["one", "0"]);
}

#[gpui::test]
fn a_long_md_file_is_there_to_its_end_and_stays_where_it_was_scrolled(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    let text = |last: &str| {
        let parts: String = (0..1500)
            .map(|i| match i % 3 {
                0 => format!("## Part {i}\n\n"),
                1 => format!("{} {i}\n\n", "Some more words.".repeat(i % 40)),
                _ => format!("- point {i}\n- below\n\n"),
            })
            .collect();
        parts + last
    };
    std::fs::write(&path, text("The end")).unwrap();
    let (_wb, cx) = open_read(&path, cx);
    assert_eq!(rows_without_blanks(cx)[0], "Part0");
    wheel(cx, -45_000., 3);
    let middle = rows_without_blanks(cx);
    assert!(middle.len() > 5, "{middle:?}");
    std::fs::write(&path, text("A new end")).unwrap();
    wait(cx, SECOND);
    for _ in 0..30 {
        cx.next_frame();
    }
    assert_eq!(rows_without_blanks(cx), middle);
    std::fs::write(&path, text("Another end")).unwrap();
    wait(cx, SECOND);
    assert_eq!(rows_without_blanks(cx), middle);
    wheel(cx, -900_000., 30);
    assert_eq!(rows_without_blanks(cx).last().unwrap(), "Anotherend");
    wheel(cx, 900_000., 3);
    assert_eq!(rows_without_blanks(cx)[0], "Part0");
}

#[gpui::test]
fn a_long_file_costs_a_frame_only_what_is_near_and_comes_to_rest(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    let text: String = (0..1000).map(|i| format!("word {i}\n\n")).collect();
    std::fs::write(&path, text).unwrap();
    let (wb, cx) = open_read(&path, cx);
    let draws = |cx: &mut VisualTestContext| {
        cx.next_frame();
        cx.update(|w, _| w.draw_counters().draws)
    };
    let rests = (0..40).any(|_| draws(cx) == draws(cx));
    assert!(rests, "it asks for one frame after the other");
    let card = wb.read_with(cx, |t, _| t.windows[&view_win(1)].clone());
    card.update(cx, |_, cx| cx.notify());
    draw(cx);
    let built = card.read_with(cx, |t, _| t.blocks_built());
    assert!((10..30).contains(&built), "{built} of 1000");
}

#[gpui::test]
fn the_meter_counts_a_docked_md_file_as_it_is_on_the_disk(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, "x".repeat(400)).unwrap();
    let (wb, cx) = open_live(cx);
    let card = clerse_protocol::View {
        linked_id: Some(1),
        state: ViewState::Minimised,
        ..a_view(1, dropped(&path.display().to_string()))
    };
    view_answer(&wb, cx, card);
    wb.update_in(cx, |t, w, cx| {
        t._tasks.push(crate::chat::connection::run_ticker(w, cx));
    });
    let counted = |cx: &mut VisualTestContext| {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let m = &l.model;
            let count = crate::viewer::linked_tokens(m, |id| m.message(id), 1, 2);
            (std::mem::take(&mut l.derives), count)
        })
    };
    let held = OLD.len().div_ceil(4) as u64 + 12;
    assert_eq!(counted(cx).1, held, "not looked yet");
    let mut after = |change: &dyn Fn()| {
        change();
        wait(cx, SECOND);
        draw(cx);
        counted(cx)
    };
    let (drawn, count) = after(&|| {});
    assert_eq!(count, 100 + 12);
    assert!(drawn > 0, "the chat shows it");
    assert_eq!(after(&|| {}).1, 100 + 12);
    let write = |bytes: usize| std::fs::write(&path, "x".repeat(bytes)).unwrap();
    assert_eq!(after(&|| write(800)).1, 200 + 12);
    let most = clerse_protocol::MAX_TEXT_BYTES;
    assert_eq!(after(&|| write(most as usize + 9)).1, most / 4 + 12);
    assert_eq!(after(&|| write(0)).1, 0, "nothing goes along");
    assert_eq!(
        after(&|| write(1024 * 1024 + 1)).1,
        held,
        "it cannot be shown"
    );
    assert_eq!(after(&|| write(8)).1, 2 + 12);
    assert_eq!(after(&|| std::fs::remove_file(&path).unwrap()).1, held);

    std::fs::write(&path, "tan").unwrap();
    let mut had = |text: &str| {
        wb.update(cx, |t, _| {
            t.live_mut().unwrap().dirty = true;
            let m = &mut t.live_mut().unwrap().model;
            m.views[0].item.text = Some(text.into());
            m.nodes[0].content.attachments = vec![clerse_protocol::AttachmentRef {
                id: 1,
                kind: clerse_protocol::AttachmentKind::File,
                name: "a file".into(),
                media_type: None,
                size: text.len() as u64,
                view_id: Some(1),
            }];
        });
        wait(cx, SECOND);
        counted(cx).1
    };
    assert_eq!(had("tan"), 0, "the chat has it");
    assert_eq!(had("red"), 1 + 12, "as long, but another text");
    assert_eq!(had(OLD), 1 + 12, "what was there before");
}

#[gpui::test]
fn a_message_brings_what_its_docked_card_shows_and_not_what_was_saved_since(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    std::fs::write(&path, "one").unwrap();
    let (wb, cx) = open_read(&path, cx);
    wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        (m.views[0].linked_id, m.views[0].item.node_id) = (Some(1), None);
    });
    std::fs::write(&path, "saved since").unwrap();
    assert_eq!(rows_without_blanks(cx), ["one"]);
    let calls = sent_from_the_reply(&wb, cx);
    let [
        update @ Call::ViewUpdate {
            item: Some(item), ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(item.text.as_deref(), Some("one"));

    let minimised = clerse_protocol::View {
        linked_id: Some(1),
        state: ViewState::Minimised,
        ..a_view(1, item.clone())
    };
    view_made(&wb, cx, update, minimised);
    let calls = sent_from_the_reply(&wb, cx);
    let [
        Call::ViewUpdate {
            item: Some(item), ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(
        item.text.as_deref(),
        Some("saved since"),
        "it shows nothing"
    );
}

fn sent_from_the_reply(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let go = Call::TurnSend {
        node_id: 2,
        prompt: "go".into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    };
    wb.update_in(cx, |t, w, cx| {
        t.live_mut().unwrap().outbox.clear();
        t.with_live(w, cx, |l| l.send_all(vec![go]));
    });
    cx.run_until_parked();
    sent_but_the_layout(wb, cx)
}

fn sent_but_the_layout(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
    let mut calls = wb.update(cx, |t, _| std::mem::take(&mut t.live_mut().unwrap().outbox));
    calls.retain(|c| !matches!(c, Call::CanvasSet { .. }));
    calls
}

#[gpui::test]
fn a_file_that_does_not_answer_holds_a_message_for_three_seconds_and_is_asked_once(
    cx: &mut TestAppContext,
) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    let (wb, cx) = open_live(cx);
    let card = clerse_protocol::View {
        linked_id: Some(1),
        state: ViewState::Minimised,
        ..a_view(1, dropped("/w/a.md"))
    };
    view_answer(&wb, cx, card);
    wb.update(cx, |t, _| {
        t.read_docked_file = |_, executor| {
            ASKED.fetch_add(1, Ordering::Relaxed);
            executor.spawn(std::future::pending())
        };
    });
    for time in 1..=2 {
        assert_eq!(sent_from_the_reply(&wb, cx), [], "{time}: it waits");
        wait(cx, 3 * SECOND);
        let calls = sent_but_the_layout(&wb, cx);
        assert!(matches!(calls[..], [Call::TurnSend { .. }]), "{calls:?}");
    }
    assert_eq!(ASKED.load(Ordering::Relaxed), 1);
}
