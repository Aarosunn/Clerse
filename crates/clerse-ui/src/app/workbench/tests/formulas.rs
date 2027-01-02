use super::stream::start_turn;
use super::*;
use clerse_theme::components as ui;
use gpui::Bounds;

struct Page {
    blocks: Vec<ui::Block>,
    w: f32,
}

impl gpui::Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
        let md = ui::markdown(&self.blocks, 14.);
        gpui::div().w(px(self.w)).flex().child(md)
    }
}

pub(super) fn page<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    w: f32,
) -> &'a mut VisualTestContext {
    let blocks = crate::markdown::parse(text, false);
    let (_, cx) = cx.add_window_view(|_, _| Page { blocks, w });
    cx.run_until_parked();
    cx
}

fn formula(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.debug_bounds("formula")
}

fn images(cx: &mut VisualTestContext) -> Vec<String> {
    let mut scene = cx.scene();
    scene.retain(|line| line.contains(" image "));
    scene
}

#[gpui::test]
fn a_formula_wider_than_the_chat_is_seen_to_its_end(cx: &mut TestAppContext) {
    let text = format!("$${} = z$$", "a + ".repeat(120));
    let cx = page(cx, &text, 677.);
    let before = formula(cx).unwrap();
    assert_eq!(before.left(), px(0.), "from its start");
    assert!(before.right() > px(2. * 677.), "{before:?}");
    let image = &images(cx)[..];
    let place = format!("0 0 {}x", (f32::from(before.size.width) * 2.).round());
    assert!(
        image.len() == 1 && image[0].starts_with(&place),
        "{image:?}, not {place}"
    );
    let mut wheel = |x: f32, y: f32| {
        cx.simulate_event(gpui::ScrollEvent {
            position: point(px(300.), px(10.)),
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            ..Default::default()
        });
        cx.run_until_parked();
        formula(cx).unwrap()
    };
    assert_eq!(wheel(0., -50.), before);
    let at = wheel(-50_000., 0.);
    assert!(at.right() <= px(677.) && at.right() > px(600.), "{at:?}");
}

#[gpui::test]
fn a_formula_that_cannot_be_read_looks_like_its_code(cx: &mut TestAppContext) {
    let source = "$$\n\\unknown{x\n$$";
    let shown = |cx: &mut TestAppContext, text: &str| {
        let cx = page(cx, text, 677.);
        assert_eq!(formula(cx), None);
        cx.scene()
    };
    let code = shown(cx, &format!("```\n{source}\n```"));
    assert!(!code.is_empty());
    assert_eq!(shown(cx, source), code);
}

fn says(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str) {
    let delta = Event::AssistantDelta {
        node_id: 4,
        text: text.into(),
        offset: None,
    };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(delta)));
    advance_chats(cx, 1.);
}

#[gpui::test]
fn a_reply_shows_the_source_until_the_formula_is_whole(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    start_turn(&wb, cx);
    let before = images(cx).len();
    says(&wb, cx, "So\n\n");
    for piece in ["$", "$x", "\n= 1", "\n$", "$"] {
        says(&wb, cx, piece);
        assert_eq!(formula(cx), None, "{piece}");
    }
    says(&wb, cx, "\nand");
    let drawn = formula(cx).expect("its line has ended");
    assert_eq!(images(cx).len(), before + 1);
    for piece in ["\n$$", "y$$", " more\n"] {
        says(&wb, cx, piece);
        let now = formula(cx).expect("still there").size;
        assert_eq!(now, drawn.size, "{piece}");
    }
}

#[gpui::test]
fn a_formula_grows_with_the_zoom_and_is_drawn_for_it(cx: &mut TestAppContext) {
    let (wb, cx) = with_reply(cx, "So\n\n$$x^2 + \\frac{1}{2}$$\n\nend");
    let mut zoomed = |zoom: f32| {
        wb.update(cx, |t, cx| t.set_zoom(zoom, point(300., 200.), cx));
        advance_chats(cx, 1.);
        let at = formula(cx).expect("it is drawn").size;
        let pictures = images(cx);
        assert_eq!(pictures.len(), 1, "{pictures:?}");
        (at, pictures[0].clone())
    };
    let (small, one) = zoomed(0.6);
    let (large, other) = zoomed(1.2);
    let grown = large.width / small.width;
    assert!((grown - 2.).abs() < 0.05, "{small:?} {large:?}");
    let tile = |line: &str| line.rsplit(' ').next().unwrap().to_owned();
    assert_ne!(tile(&one), tile(&other), "a picture for each size");
}

pub(super) fn with_reply<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    m.nodes[1].content.text = text.into();
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    advance_chats(cx, 1.);
    (wb, cx)
}

#[gpui::test]
fn a_copied_reply_has_the_code_of_its_formulas(cx: &mut TestAppContext) {
    const TEXT: &str = "So\n\n$$\nx^2\n$$\n\nand\n\n\\[ \\frac{1 \\]";
    let (wb, cx) = with_reply(cx, TEXT);
    assert!(formula(cx).is_some());
    let (win, item) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        *l.node_of_item.iter().find(|(_, n)| **n == 2).unwrap().0
    });
    wb.update(cx, |t, cx| t.copy_message(win, item, cx));
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some(TEXT));
}
