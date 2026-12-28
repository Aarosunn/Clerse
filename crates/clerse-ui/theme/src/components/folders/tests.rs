use super::*;
use crate::motion::{MENU_IN, MENU_OUT, desktop_asks, force_on};
use gpui::{
    Bounds, Context, Entity, Modifiers, Pixels, Point, Render, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, point, px, size,
};
use std::{cell::RefCell, time::Duration};

const SEVEN: [&str; 7] = [
    "/w/one", "/w/two", "/w/three", "/w/four", "/w/five", "/w/six", "/w/seven",
];
const PILL_LEFT: f32 = 300.;
const PILL_TOP: f32 = 500.;

struct Page {
    folders: Rc<[Folder]>,
    open: bool,
    room: f32,
    agent: AgentLook,
    said: Rc<RefCell<Vec<FolderHit>>>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let said = self.said.clone();
        let on: FolderHandler = Rc::new(move |hit, _, _| said.borrow_mut().push(hit));
        let pill = folder_pill("p", self.folders.clone(), self.open, self.agent)
            .on_hit(move |hit, w, cx| on(hit, w, cx));
        let row = div().absolute().left(u(PILL_LEFT)).top(u(PILL_TOP));
        div()
            .size_full()
            .child(row.w(u(self.room)).flex().child(pill))
    }
}

fn folders(paths: &[&str]) -> Rc<[Folder]> {
    let folder = |path: &&str| Folder {
        path: SharedString::from(path.to_string()),
        there: true,
    };
    paths.iter().map(folder).collect()
}

fn show<'a>(
    paths: &[&str],
    open: bool,
    cx: &'a mut TestAppContext,
) -> (Entity<Page>, &'a mut VisualTestContext) {
    cx.use_text_system(gpui_platform::headless().text_system());
    cx.update(crate::fonts::register);
    let page = Page {
        folders: folders(paths),
        open,
        room: 400.,
        agent: AgentLook::Claude,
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
}

fn at(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    (cx.debug_bounds(name)).unwrap_or_else(|| panic!("{name} is drawn"))
}

fn box_of(cx: &mut VisualTestContext, name: &'static str) -> [f32; 4] {
    let b = at(cx, name);
    [b.left(), b.top(), b.size.width, b.size.height].map(f32::from)
}

fn near(got: &[f32], want: &[f32]) {
    let off = |(got, want): (&f32, &f32)| (got - want).abs() > 0.5;
    let far = got.len() != want.len() || got.iter().zip(want).any(off);
    assert!(
        !far,
        "{got:?} is not {want:?}, to the whole pixel of a popup"
    );
}

fn hover(cx: &mut VisualTestContext, to: Point<Pixels>) {
    cx.simulate_mouse_move(to, None, Modifiers::none());
    cx.run_until_parked();
}

fn click(page: &Entity<Page>, cx: &mut VisualTestContext, to: Point<Pixels>) -> Vec<FolderHit> {
    hover(cx, to);
    cx.simulate_click(to, Modifiers::none());
    cx.run_until_parked();
    page.read_with(cx, |page, _| page.said.take())
}

fn later(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.frame_now();
}

fn inks(cx: &mut VisualTestContext, name: &'static str) -> Vec<String> {
    let b = at(cx, name);
    let k = cx.update(|w, _| w.scale_factor());
    let mut inks: Vec<_> = (cx.scene().iter())
        .filter_map(|line| {
            let (place, look) = line.split_once(" seen ")?;
            let mut place = place.split([' ', 'x']).map(|n| n.parse::<f32>().unwrap());
            let mid = |from: f32, long: f32| px((from + long / 2.) / k);
            let (x, y, w, h) = (place.next()?, place.next()?, place.next()?, place.next()?);
            let ink = look.split_once(" sprite ")?.1;
            let ink = &ink[ink.find("Hsla")?..=ink.find('}')?];
            (b.contains(&point(mid(x, w), mid(y, h)))).then(|| ink.to_string())
        })
        .collect();
    inks.dedup();
    inks
}

fn ink(hex: u32) -> Vec<String> {
    vec![format!("{:?}", color(hex))]
}

fn filled(cx: &mut VisualTestContext, name: &'static str, hex: u32) -> bool {
    let [x, y, w, h] = box_of(cx, name).map(|v| v * 2.);
    let fill = format!("{:?}", gpui::Background::from(color(hex)));
    let at = format!("{x} {y} {w}x{h} seen");
    (cx.scene().iter()).any(|line| line.starts_with(&at) && line.contains(&fill))
}

#[gpui::test]
fn the_pill_says_no_repo_its_name_or_how_many(cx: &mut TestAppContext) {
    let (page, cx) = show(&[], false, cx);
    assert_eq!(inks(cx, "folder-pill: No repo"), ink(TEXT_SECONDARY));
    let [x, y, _, h] = box_of(cx, "folder-pill");
    assert_eq!([x, y, h], [PILL_LEFT, PILL_TOP, 25.5]);
    let [name_x, _, _, name_h] = box_of(cx, "folder-pill: No repo");
    assert_eq!([name_x - x, name_h], [26., 19.5]);

    change(&page, cx, |p| p.folders = folders(&["/w/api-server"]));
    assert_eq!(inks(cx, "folder-pill: api-server"), ink(TEXT));

    change(&page, cx, |p| p.folders = folders(&SEVEN[..3]));
    assert_eq!(inks(cx, "folder-pill: 3 repos"), ink(TEXT));
    assert!(cx.glyphs().iter().all(|g| g.size == 26.), "13 px");
}

#[gpui::test]
fn the_pill_is_lit_under_the_pointer_and_while_open(cx: &mut TestAppContext) {
    let (page, cx) = show(&[], false, cx);
    let lit = |cx: &mut VisualTestContext| filled(cx, "folder-pill", CONTROL_FILL);
    assert!(!lit(cx));
    let pill = at(cx, "folder-pill").center();
    hover(cx, pill);
    assert!(lit(cx));
    hover(cx, point(px(5.), px(5.)));
    assert!(!lit(cx));
    change(&page, cx, |p| p.open = true);
    assert!(lit(cx));
}

#[gpui::test]
fn two_or_more_names_stand_over_the_pill_under_the_pointer(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (page, cx) = show(&["/w/one"], false, cx);
    let pill = at(cx, "folder-pill").center();
    hover(cx, pill);
    assert!(
        cx.debug_bounds("folder-tip").is_none(),
        "one is on the pill"
    );

    change(&page, cx, |p| {
        p.folders = folders(&["/a/web", "/b/web", "/w/docs"]);
    });
    let [x, y, _, h] = box_of(cx, "folder-tip");
    near(&[x, y + h, h], &[PILL_LEFT + 16., PILL_TOP - 8., 66.75]);
    let lines = ["folder-tip: a/web", "folder-tip: b/web", "folder-tip: docs"];
    let tops = lines.map(|line| box_of(cx, line)[1] - y);
    near(&tops, &[6., 25.25, 44.5]);
    assert_eq!(inks(cx, "folder-tip"), ink(TEXT));
    assert!(filled(cx, "folder-tip", SIDE_CHIP_ON.claude));

    change(&page, cx, |p| p.open = true);
    assert!(cx.debug_bounds("folder-tip").is_none(), "the popup is open");
    change(&page, cx, |p| p.open = false);
    hover(cx, point(px(5.), px(5.)));
    assert!(cx.debug_bounds("folder-tip").is_none(), "the pointer left");
}

#[gpui::test]
fn the_popup_stands_over_the_pill_and_is_as_tall_as_its_rows(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (page, cx) = show(&[], true, cx);
    for (n, tall) in [(0, 45.5), (1, 90.), (2, 123.5), (5, 224.), (7, 224.)] {
        change(&page, cx, |p| p.folders = folders(&SEVEN[..n]));
        let [x, y, w, h] = box_of(cx, "folder-popup");
        near(&[x, y + h], &[PILL_LEFT - 8., PILL_TOP - 6.]);
        assert_eq!([w, h], [215., tall], "{n}");
        assert_eq!(cx.debug_bounds("folder-rule").is_some(), n > 0, "{n}");
        assert_eq!(popup_h(n), tall);
    }
    assert_eq!(box_of(cx, "folder-row: one")[3], 33.5);
    assert_eq!(box_of(cx, "folder-add")[3], 33.5);
}

#[gpui::test]
fn a_click_gives_back_what_it_hit(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (page, cx) = show(&SEVEN[..3], false, cx);
    let pill = at(cx, "folder-pill").center();
    assert_eq!(click(&page, cx, pill), [FolderHit::Pill]);

    change(&page, cx, |p| p.open = true);
    let x = at(cx, "folder-x: two").center();
    assert_eq!(click(&page, cx, x), [FolderHit::Remove("/w/two".into())]);
    let add = at(cx, "folder-add").center();
    assert_eq!(click(&page, cx, add), [FolderHit::Add]);
    let name = at(cx, "folder-row: two").center();
    assert_eq!(click(&page, cx, name), [], "a name is no button");
    assert_eq!(click(&page, cx, pill), [FolderHit::Dismiss]);
    let outside = point(px(900.), px(50.));
    assert_eq!(click(&page, cx, outside), [FolderHit::Dismiss]);
}

#[gpui::test]
fn only_what_is_under_the_pointer_is_lit_in_the_popup(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (_, cx) = show(&SEVEN[..2], true, cx);
    let parts = ["folder-x: one", "folder-x: two", "folder-add"];
    let lit = |cx: &mut VisualTestContext| parts.map(|part| filled(cx, part, CONTROL_FILL));
    assert_eq!(lit(cx), [false; 3]);
    let two = at(cx, "folder-x: two").center();
    hover(cx, two);
    assert_eq!(lit(cx), [false, true, false]);
    let crosses = ["folder-x: one", "folder-x: two"].map(|x| inks(cx, x));
    assert_eq!(crosses, [ink(TEXT_PLACEHOLDER), ink(TEXT)]);
    let add = at(cx, "folder-add").center();
    hover(cx, add);
    assert_eq!(lit(cx), [false, false, true]);
}

#[gpui::test]
fn in_a_codex_chat_the_popup_has_the_greys_of_codex(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (page, cx) = show(&SEVEN[..2], true, cx);
    change(&page, cx, |p| p.agent = AgentLook::Codex);
    assert!(filled(cx, "folder-popup", CHAT_RAISED.codex));
    assert!(filled(cx, "folder-pill", CHAT_CONTROL.codex));
    assert!(filled(cx, "folder-rule", CHAT_LIFTED.codex));
}

#[gpui::test]
fn a_long_name_ends_before_its_x(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (_, cx) = show(
        &["/w/a-name-far-too-long-for-one-row-of-the-popup"],
        true,
        cx,
    );
    let name = at(
        cx,
        "folder-name: a-name-far-too-long-for-one-row-of-the-popup",
    );
    let x = at(cx, "folder-x: a-name-far-too-long-for-one-row-of-the-popup");
    assert_eq!(name.right() + px(8.), x.left());
    assert_eq!(f32::from(name.size.height), 19.5, "one line");
    assert_eq!(box_of(cx, "folder-popup")[2], 215.);
}

#[gpui::test]
fn the_sixth_and_seventh_repo_are_reached_by_scrolling(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (page, cx) = show(&SEVEN, true, cx);
    let list = at(cx, "folder-list");
    assert_eq!(f32::from(list.size.height), 5. * 33.5);
    let seen = |cx: &mut VisualTestContext, row| {
        let row = at(cx, row);
        list.top() <= row.top() && row.bottom() <= list.bottom()
    };
    assert!(seen(cx, "folder-row: one") && seen(cx, "folder-row: five"));
    assert!(!seen(cx, "folder-row: six"));

    cx.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-500.))),
        ..Default::default()
    });
    cx.run_until_parked();
    assert!(!seen(cx, "folder-row: two"));
    assert!(seen(cx, "folder-row: three") && seen(cx, "folder-row: seven"));
    let x = at(cx, "folder-x: seven").center();
    assert_eq!(click(&page, cx, x), [FolderHit::Remove("/w/seven".into())]);
    let add = at(cx, "folder-add").center();
    assert_eq!(click(&page, cx, add), [FolderHit::Add]);
}

#[gpui::test]
fn a_repo_that_is_gone_is_grey_and_its_x_still_works(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (page, cx) = show(&[], true, cx);
    change(&page, cx, |p| {
        let mut two = folders(&["/w/here", "/w/gone"]).to_vec();
        two[1].there = false;
        p.folders = two.into();
    });
    assert_eq!(inks(cx, "folder-name: here"), ink(TEXT));
    assert_eq!(inks(cx, "folder-name: gone"), ink(TEXT_HINT));
    assert_eq!(inks(cx, "folder-x: gone"), ink(TEXT_PLACEHOLDER));
    let x = at(cx, "folder-x: gone").center();
    assert_eq!(click(&page, cx, x), [FolderHit::Remove("/w/gone".into())]);
}

#[gpui::test]
fn without_motion_the_popup_opens_and_closes_in_one_frame(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (page, cx) = show(&SEVEN[..2], false, cx);
    change(&page, cx, |p| p.open = true);
    let first = cx.scene();
    assert!(filled(cx, "folder-popup", WINDOW_RAISED));
    later(cx, 1000);
    assert_eq!(cx.scene(), first);
    change(&page, cx, |p| p.open = false);
    assert!(cx.debug_bounds("folder-popup").is_none());
}

#[gpui::test]
fn with_motion_it_opens_and_closes_in_the_time_of_a_menu(cx: &mut TestAppContext) {
    force_on();
    let (page, cx) = show(&SEVEN[..2], false, cx);
    change(&page, cx, |p| p.open = true);
    let whole = |cx: &mut VisualTestContext| filled(cx, "folder-popup", WINDOW_RAISED);
    assert!(!whole(cx));
    later(cx, MENU_IN.ms / 3);
    assert!(!whole(cx));
    later(cx, MENU_IN.ms);
    assert!(whole(cx));

    let x = at(cx, "folder-x: two").center();
    change(&page, cx, |p| p.open = false);
    later(cx, MENU_OUT.ms / 2);
    assert!(cx.debug_bounds("folder-popup").is_some());
    assert_eq!(click(&page, cx, x), [], "it is on its way out");
    later(cx, MENU_OUT.ms);
    cx.run_until_parked();
    assert!(cx.debug_bounds("folder-popup").is_none());
}

#[gpui::test]
fn in_little_room_the_name_is_cut_and_then_only_the_icon_is_left(cx: &mut TestAppContext) {
    let (page, cx) = show(&["/w/projectexample"], false, cx);
    let name = "folder-pill: projectexample";
    let ([_, _, wide, _], [_, _, name_w, _]) = (box_of(cx, "folder-pill"), box_of(cx, name));
    let letters = |cx: &mut VisualTestContext| {
        let drawn = cx.glyphs();
        assert!(drawn.iter().all(|g| g.whole), "no half letter");
        drawn.len()
    };
    assert_eq!(letters(cx), "projectexample".len());
    change(&page, cx, |p| p.room = 100.);
    let [_, _, cut_w, cut_h] = box_of(cx, "folder-pill");
    assert_eq!([cut_w, cut_h], [100., 25.5]);
    assert!(box_of(cx, name)[2] < name_w && letters(cx) < "projectexample".len());
    assert!(at(cx, "folder-arrow").right() < at(cx, "folder-pill").right());

    for room in [71., 26., 10.] {
        change(&page, cx, |p| p.room = room);
        assert_eq!(box_of(cx, "folder-pill")[2..], [26., 25.5], "{room}");
        assert_eq!(letters(cx), 0, "{room}");
        assert!(cx.debug_bounds("folder-arrow").is_none(), "{room}");
    }

    change(&page, cx, |p| p.room = 400.);
    assert_eq!(box_of(cx, "folder-pill")[2], wide);
    change(&page, cx, |p| {
        p.folders = folders(&["/w/a"]);
        p.room = 60.;
    });
    assert_eq!(letters(cx), 1, "a short name needs less");
}

#[gpui::test]
fn a_name_with_room_is_whole_on_every_screen_and_at_every_zoom(cx: &mut TestAppContext) {
    let (page, cx) = show(&[], false, cx);
    for name in ["a", "web", "projectexample"] {
        change(&page, cx, |p| p.folders = folders(&[name]));
        cx.simulate_resize(size(px(2000.), px(1400.)));
        for scale in [1., 1.25, 1.5, 2.] {
            cx.simulate_scale(scale);
            for zoom in [0.2, 0.55, 0.8, 1., 1.3, 2.] {
                cx.update(|w, _| {
                    w.set_rem_size(px(16. * zoom));
                    w.refresh();
                });
                cx.run_until_parked();
                let drawn = cx.glyphs().len();
                assert_eq!(drawn, name.len(), "{name}: scale {scale}, zoom {zoom}");
            }
        }
    }
}

#[test]
fn repos_with_the_same_last_name_show_the_folder_in_front() {
    let names = |paths: &[&str]| -> Vec<String> {
        let names = names(&folders(paths)).into_iter();
        names.map(|name| name.to_string()).collect()
    };
    assert_eq!(names(&[]), [""; 0]);
    assert_eq!(names(&["/w/app/"]), ["app"]);
    assert_eq!(
        names(&["/a/web", "/b/web", "/b/docs"]),
        ["a/web", "b/web", "docs"]
    );
    assert_eq!(names(&["/a/x/web", "/b/x/web"]), ["a/x/web", "b/x/web"]);
    assert_eq!(names(&["/web", "/b/web"]), ["/web", "b/web"]);
    assert_eq!(names(&["/a/my-web", "/b/web"]), ["my-web", "web"]);
    assert_eq!(
        names(&["/a/\u{fc}b", "/b/\u{fc}b"]),
        ["a/\u{fc}b", "b/\u{fc}b"]
    );
    assert_eq!(names(&["/", "/w"]), ["/", "w"]);
}
