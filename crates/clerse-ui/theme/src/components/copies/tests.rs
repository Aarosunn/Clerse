use super::*;
use crate::motion::desktop_asks;
use gpui::{
    Context, Entity, Modifiers, Point, Render, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px, size,
};
use std::cell::RefCell;

const PILL_LEFT: f32 = 300.;
const PILL_TOP: f32 = 600.;
const LONG: &str = "feature/permission-timeouts-for-every-kind-of-command-and-tool";

struct Page {
    copies: Copies,
    open: bool,
    room: f32,
    boxed: (f32, f32),
    said: Rc<RefCell<Vec<CopiesHit>>>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let said = self.said.clone();
        let on: CopiesHandler = Rc::new(move |hit, _, _| said.borrow_mut().push(hit));
        let (left, width) = self.boxed;
        let boxed = Bounds {
            origin: point(px(left), px(PILL_TOP)),
            size: size(px(width), px(40.)),
        };
        let (copies, boxed) = (Rc::new(self.copies.clone()), Rc::new(Cell::new(boxed)));
        let pill = copy_pill("p", copies, self.open, AgentLook::Claude, boxed, Some(on));
        let row = div().absolute().left(u(PILL_LEFT)).top(u(PILL_TOP));
        (div().size_full()).child(row.w(u(self.room)).flex().child(pill))
    }
}

fn other(id: i64, name: &str) -> Who {
    let name = name.to_owned().into();
    Who::Chat { id, name }
}

fn row(branch: &str, chats: Vec<Who>, files: Option<u32>) -> CopyRow {
    CopyRow {
        path: format!("/{branch}").into(),
        branch: branch.to_owned().into(),
        chats,
        works_now: false,
        files,
        shown: false,
    }
}

fn copies(own: &str, rows: Vec<CopyRow>) -> Copies {
    Copies {
        folder: "clerse".into(),
        own: own.to_owned().into(),
        rows,
    }
}

fn many(n: i64) -> Vec<CopyRow> {
    let named = |i| {
        row(
            &format!("b{i}"),
            vec![other(i, &format!("Chat {i}"))],
            Some(3),
        )
    };
    (1..=n).map(named).collect()
}

fn show(
    copies: Copies,
    open: bool,
    cx: &mut TestAppContext,
) -> (Entity<Page>, &mut VisualTestContext) {
    desktop_asks(true);
    cx.use_text_system(gpui_platform::headless().text_system());
    cx.update(crate::fonts::register);
    let page = Page {
        copies,
        open,
        room: 400.,
        boxed: (200., 700.),
        said: Rc::default(),
    };
    let (page, cx) = cx.add_window_view(|_, _| page);
    cx.simulate_resize(size(px(1000.), px(700.)));
    cx.run_until_parked();
    (page, cx)
}

fn change(page: &Entity<Page>, cx: &mut VisualTestContext, f: impl FnOnce(&mut Page)) {
    page.update(cx, |page, cx| {
        f(page);
        cx.notify();
    });
    cx.run_until_parked();
    cx.next_frame();
}

fn box_of(cx: &mut VisualTestContext, name: &'static str) -> [f32; 4] {
    let b = (cx.debug_bounds(name)).unwrap_or_else(|| panic!("{name} is drawn"));
    [b.left(), b.top(), b.size.width, b.size.height].map(f32::from)
}

fn click(page: &Entity<Page>, cx: &mut VisualTestContext, name: &'static str) -> Vec<CopiesHit> {
    let to: Point<Pixels> = cx.debug_bounds(name).expect(name).center();
    cx.simulate_mouse_move(to, None, Modifiers::none());
    cx.simulate_click(to, Modifiers::none());
    cx.run_until_parked();
    page.read_with(cx, |page, _| page.said.take())
}

#[test]
fn a_long_branch_is_cut_in_the_middle() {
    assert_eq!(cut_middle("fix-timeout", 24), "fix-timeout");
    assert_eq!(cut_middle("abcdefghij", 10), "abcdefghij");
    assert_eq!(cut_middle("abcdefghijk", 10), "abcde\u{2026}hijk");
    assert_eq!(cut_middle("abcdefghijk", 9), "abcd\u{2026}hijk");
    assert_eq!(cut_middle(LONG, 24).chars().count(), 24);
    assert_eq!(
        cut_middle("\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}", 4),
        "\u{e9}\u{e9}\u{2026}\u{e9}"
    );
}

#[gpui::test]
fn the_pill_is_only_its_icon_however_long_the_name_and_wide_the_room(cx: &mut TestAppContext) {
    let (page, cx) = show(copies(LONG, many(2)), false, cx);
    for room in [400., 30.] {
        change(&page, cx, |p| p.room = room);
        assert_eq!(box_of(cx, "copy-pill"), [PILL_LEFT, PILL_TOP, 24., 24.]);
        assert!(cx.glyphs().is_empty(), "no word and no number");
    }
    assert_eq!(click(&page, cx, "copy-pill"), [CopiesHit::Pill]);
}

#[gpui::test]
fn the_hint_has_the_whole_name_and_says_what_a_copy_is(cx: &mut TestAppContext) {
    let (_, cx) = show(copies("fix-timeout", many(2)), false, cx);
    let pill = cx.debug_bounds("copy-pill").unwrap().center();
    cx.simulate_mouse_move(pill, None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    let name = box_of(cx, "tip-name: fix-timeout");
    let says = box_of(
        cx,
        "text-tip: This chat works in its own copy of clerse. \
         Your files don't change until you add them.",
    );
    assert_eq!([name[0], name[3]], [says[0], 18.]);
    assert!(says[1] >= name[1] + 18., "the name stands first");
}

#[gpui::test]
fn the_list_stands_over_the_pill_inside_the_box(cx: &mut TestAppContext) {
    let (page, cx) = show(copies("b1", many(2)), true, cx);
    for (boxed, left, wide) in [
        ((200., 700.), PILL_LEFT - 8., 360.),
        ((200., 400.), 240., 360.),
        ((280., 300.), 280., 300.),
    ] {
        change(&page, cx, |p| p.boxed = boxed);
        let [x, y, w, h] = box_of(cx, "copies-popup");
        assert_eq!([x, y + h, w], [left, PILL_TOP - 2.5, wide]);
        assert_eq!(h, 31. + 2. * 52. + 12.);
        assert_eq!(h, popup_h(2));
    }
}

#[gpui::test]
fn a_row_is_one_height_and_both_its_parts_stand_in_its_middle(cx: &mut TestAppContext) {
    let chats = vec![other(1, LONG), other(2, "Second"), other(3, "Third")];
    let rows = vec![
        row(LONG, chats, Some(128)),
        row("b", vec![Who::ThisChat], None),
    ];
    let (page, cx) = show(copies("b", rows), true, cx);
    change(&page, cx, |p| p.copies.rows[0].works_now = true);
    let [x, y, w, h] = box_of(
        cx,
        "copy-row: feature/permission-timeouts-for-every-kind-of-command-and-tool",
    );
    assert_eq!([w, h], [348., 52.]);
    let files = box_of(cx, "copy-files: 128 files");
    assert_eq!(files[0] + files[2], x + w - 31.);
    assert_eq!(files[1] + files[3] / 2., y + 26.);
    let dot = box_of(cx, "copy-works-now");
    assert_eq!([dot[2], dot[3]], [6., 6.]);
    assert!(dot[0] + 6. <= files[0] - 16., "a long chat name gives way");
    assert_eq!(box_of(cx, "copy-row: b")[3], 52.);
}

#[test]
fn a_row_says_how_many_files_its_copy_changed() {
    let says = [0, 1, 3].map(files_changed);
    assert_eq!(says, ["no changes yet", "1 file", "3 files"]);
}

#[gpui::test]
fn only_the_row_of_another_chat_that_is_there_leads_somewhere(cx: &mut TestAppContext) {
    let rows = vec![
        row("mine", vec![Who::ThisChat], Some(3)),
        row("old", vec![Who::Gone], None),
        row("none", vec![other(7, "Settings page")], Some(0)),
    ];
    let (page, cx) = show(copies("mine", rows), true, cx);
    let opens = |path: &str| [CopiesHit::Changes(path.to_owned().into())];
    assert_eq!(click(&page, cx, "copy-row: mine"), opens("/mine"));
    assert_eq!(click(&page, cx, "copy-row: old"), opens("/old"));
    assert_eq!(click(&page, cx, "copy-row: none"), []);
    assert_eq!(click(&page, cx, "copy-pill"), [CopiesHit::Dismiss]);
}

#[gpui::test]
fn a_row_ends_with_an_arrow_and_its_place_stays_without_changes(cx: &mut TestAppContext) {
    let rows = vec![
        row("a", vec![Who::ThisChat], Some(3)),
        row("b", vec![Who::ThisChat], Some(0)),
    ];
    let (_, cx) = show(copies("a", rows), true, cx);
    let [x, _, w, _] = box_of(cx, "copy-row: a");
    let arrow = box_of(cx, "copy-arrow");
    assert_eq!([arrow[0] + arrow[2], arrow[2]], [x + w - 10., 13.]);
    let ends = ["copy-files: 3 files", "copy-files: no changes yet"].map(|name| {
        let [x, _, w, _] = box_of(cx, name);
        x + w
    });
    assert_eq!(ends, [arrow[0] - 8.; 2]);
}

#[gpui::test]
fn more_copies_than_fit_are_reached_by_scrolling(cx: &mut TestAppContext) {
    let (page, cx) = show(copies("b1", many(7)), true, cx);
    let list = cx.debug_bounds("copies-list").unwrap();
    assert_eq!(f32::from(list.size.height), 264.);
    cx.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-500.))),
        ..Default::default()
    });
    cx.run_until_parked();
    assert_eq!(
        click(&page, cx, "copy-row: b7"),
        [CopiesHit::Changes("/b7".into())]
    );
}
