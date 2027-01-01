use super::*;
use crate::motion::desktop_asks;
use gpui::{
    Context, Entity, Modifiers, Point, Render, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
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

fn other(id: i64, name: &str) -> CopyWorker {
    CopyWorker {
        who: Who::Chat {
            id,
            name: name.to_owned().into(),
        },
        works_now: false,
    }
}

fn row(branch: &str, chats: Vec<CopyWorker>, facts: &[&'static str]) -> CopyRow {
    CopyRow {
        branch: branch.to_owned().into(),
        chats,
        facts: facts.iter().map(|fact| (*fact).into()).collect(),
    }
}

fn copies(own: &[&str], rows: Vec<CopyRow>) -> Copies {
    Copies {
        folder: "clerse".into(),
        own: own.iter().map(|own| (*own).to_owned().into()).collect(),
        rows,
    }
}

fn many(n: i64) -> Vec<CopyRow> {
    let named = |i| row(&format!("b{i}"), vec![other(i, &format!("Chat {i}"))], &[]);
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
fn the_pill_says_it_is_a_separate_copy_and_shortens_where_it_is_narrow(cx: &mut TestAppContext) {
    let (page, cx) = show(copies(&["fix-timeout"], many(2)), false, cx);
    let [x, y, whole, h] = box_of(cx, "copy-pill");
    assert_eq!([x, y, h], [PILL_LEFT, PILL_TOP, 25.5]);
    let words = box_of(cx, "copy-pill: Separate copy: fix-timeout");
    assert_eq!(words[0] - x, 26.);
    assert_eq!(click(&page, cx, "copy-pill"), [CopiesHit::Pill]);

    change(&page, cx, |p| p.room = whole - 2.);
    box_of(cx, "copy-pill: Copy: fix-timeout");
    assert!(box_of(cx, "copy-pill")[2] < whole - 40.);
    change(&page, cx, |p| p.room = 80.);
    assert_eq!(box_of(cx, "copy-pill")[2], 26.);
    assert!(cx.debug_bounds("copy-arrow").is_none(), "only its icon");

    change(&page, cx, |p| {
        (p.room, p.copies) = (400., copies(&[LONG], many(3)));
    });
    box_of(
        cx,
        "copy-pill: Separate copy: feature/perm\u{2026}nd-and-tool",
    );
    change(&page, cx, |p| p.copies = copies(&["a", "b"], many(3)));
    box_of(cx, "copy-pill: 2 separate copies");
}

#[test]
fn the_hint_says_what_a_copy_is_and_names_it_whole_where_the_pill_cannot() {
    let one = copies(&["fix-timeout"], vec![]);
    let says = "This chat works in its own copy of clerse. \
                Your files don't change until you add them.";
    assert_eq!(one.hint(false), says);
    assert_eq!(one.hint(true), format!("{says}\nfix-timeout"));
}

#[gpui::test]
fn the_list_stands_over_the_pill_inside_the_box(cx: &mut TestAppContext) {
    let (page, cx) = show(copies(&["mine"], many(2)), true, cx);
    for (boxed, left, wide) in [
        ((200., 700.), PILL_LEFT - 8., 500.),
        ((200., 540.), 240., 500.),
        ((280., 440.), 280., 440.),
    ] {
        change(&page, cx, |p| p.boxed = boxed);
        let [x, y, w, h] = box_of(cx, "copies-popup");
        assert_eq!([x, y + h, w], [left, PILL_TOP - 6., wide]);
        assert_eq!(h, popup_h(&many(2)));
    }
    assert_eq!(box_of(cx, "copy-row: b1")[3], 52.);
}

#[gpui::test]
fn each_further_chat_has_a_line_and_the_facts_are_never_cut(cx: &mut TestAppContext) {
    let long = "A chat with a very long name that says all of what it is about in full";
    let chats = vec![other(1, long), other(2, "Second")];
    let facts = ["12 commits ahead", "uncommitted changes"];
    let (page, cx) = show(copies(&["mine"], vec![row(LONG, chats, &facts)]), true, cx);
    change(&page, cx, |_| {});
    let [x, y, w, h] = box_of(cx, "copies-popup");
    assert_eq!(
        h,
        popup_h(&page.read_with(cx, |p, _| p.copies.rows.clone()))
    );
    let fact = box_of(cx, "copy-fact: uncommitted changes");
    assert!(fact[0] + fact[2] <= x + w - 12., "{fact:?}");
    let second = box_of(cx, "copy-chat: Second");
    assert!(second[1] > fact[1] + 10. && second[1] < y + h);
}

#[gpui::test]
fn only_another_chat_that_is_there_leads_somewhere(cx: &mut TestAppContext) {
    let plain = |who| CopyWorker {
        who,
        works_now: true,
    };
    let rows = vec![
        row("mine", vec![plain(Who::ThisChat)], &[]),
        row("old", vec![plain(Who::Gone)], &[]),
        row("hers", vec![other(7, "Settings page")], &[]),
    ];
    let (page, cx) = show(copies(&["mine"], rows), true, cx);
    assert_eq!(click(&page, cx, "copy-chat: this chat"), []);
    assert_eq!(click(&page, cx, "copy-chat: a chat that is gone"), []);
    let to = click(&page, cx, "copy-chat: Settings page");
    assert_eq!(to, [CopiesHit::Chat(7)]);
    assert_eq!(click(&page, cx, "copy-pill"), [CopiesHit::Dismiss]);
}

#[gpui::test]
fn the_sixth_copy_is_reached_by_scrolling(cx: &mut TestAppContext) {
    let (page, cx) = show(copies(&["mine"], many(7)), true, cx);
    let list = cx.debug_bounds("copies-list").unwrap();
    assert_eq!(f32::from(list.size.height), 5. * 52.);
    cx.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-500.))),
        ..Default::default()
    });
    cx.run_until_parked();
    assert_eq!(click(&page, cx, "copy-chat: Chat 7"), [CopiesHit::Chat(7)]);
}
