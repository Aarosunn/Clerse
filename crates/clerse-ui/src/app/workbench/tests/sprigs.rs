use super::formulas::{page, with_reply};
use super::*;
use crate::chat::note_editor::{Act, NoteEditor};
use clerse_theme::sprig::tiny::TINY;
use clerse_theme::sprig::{self, Action, AppHalf, Typing};
use gpui::Modifiers;

const REPLY: &str = "So\n\n{{it}}\n\n{{\n\nend";
const KEY: &str = "ctrl-shift-k";

fn composer(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str) -> Entity<NoteEditor> {
    let input = wb.update_in(cx, |t, w, cx| {
        t.focus_composer(w, cx);
        t.input.update(cx, |i, cx| {
            i.fill(text.into());
            cx.notify();
        });
        t.input.clone()
    });
    advance_chats(cx, 1.);
    input
}

fn text(e: &Entity<NoteEditor>, cx: &VisualTestContext) -> String {
    e.read_with(cx, |e, _| e.text().to_owned())
}

fn is_marked(cx: &mut VisualTestContext) -> bool {
    advance_chats(cx, 1.);
    let size = gpui::size(px(33.), px(7.));
    cx.scene().iter().any(|line| {
        let of = |side: Pixels| f32::from(side) * 2.;
        line.contains(&format!("{}x{} ", of(size.width), of(size.height)))
    })
}

#[gpui::test]
fn a_sprig_adds_a_key_a_text_and_a_piece(cx: &mut TestAppContext) {
    sprig::start(&[TINY], &["other".into()]);
    let (wb, cx) = with_reply(cx, REPLY);
    assert!(cx.debug_bounds("tiny").is_some(), "the piece is drawn");

    let e = composer(&wb, cx, "abc");
    assert!(!is_marked(cx));
    cx.simulate_keystrokes(KEY);
    assert_eq!(text(&e, cx), "{{abc}}");
    assert!(is_marked(cx), "the sprig paints its box");
    cx.simulate_keystrokes("x");
    assert_eq!(text(&e, cx), "{{abc}}x");
    cx.simulate_keystrokes(KEY);
    assert_eq!(text(&e, cx), "{{abc}}x+");
    let button = cx.debug_bounds("switch-math").expect("its button");
    cx.simulate_click(button.center(), Modifiers::default());
    assert_eq!(text(&e, cx), "{{abc}}x++");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(text(&e, cx), "abc");
    assert!(!is_marked(cx), "the plain box is back");
    cx.simulate_keystrokes("ctrl-a");
    advance_chats(cx, 1.);
    let button = cx.debug_bounds("switch-math").expect("that of typed math");
    cx.simulate_click(button.center(), Modifiers::default());
    assert_eq!(text(&e, cx), "\\(abc\\)", "each button does its own");

    let e = composer(&wb, cx, "tiny");
    cx.simulate_keystrokes("ctrl-a");
    advance_chats(cx, 1.);
    let button = cx.debug_bounds("switch-math").expect("a button for tiny");
    cx.simulate_click(button.center(), Modifiers::default());
    assert_eq!(text(&e, cx), "{{tiny}}");

    let e = composer(&wb, cx, "a draft {{b}}");
    assert!(is_marked(cx), "a text with a piece opens its box");
    assert_eq!(text(&e, cx), "a draft {{b}}");
    composer(&wb, cx, "so \\(x^2\\)");
    assert!(!is_marked(cx), "typed math keeps its own box");
}

#[gpui::test]
fn a_piece_that_its_sprig_cannot_draw_looks_like_its_code(cx: &mut TestAppContext) {
    sprig::start(&[TINY], &[]);
    let source = "%%%\na piece\n%%%";
    let mut scene = |text: &str| page(cx, text, 677.).scene();
    let code = scene(&format!("```\n{source}\n```"));
    assert!(!code.is_empty());
    assert_eq!(scene(source), code);
}

#[gpui::test]
fn a_sprig_switched_off_leaves_plain_text(cx: &mut TestAppContext) {
    sprig::start(&[TINY], &["tiny".into()]);
    assert_eq!(sprig::plain_words("so {{it}}"), "so {{it}}");
    let (wb, cx) = with_reply(cx, REPLY);
    assert_eq!(cx.debug_bounds("tiny"), None);
    let plain = |text: &str| ui::Block::Paragraph(vec![ui::Inline::plain(text)]);
    assert_eq!(
        crate::markdown::parse(REPLY, false),
        ["So", "{{it}}", "{{", "end"].map(plain)
    );
    let e = composer(&wb, cx, "abc {{b}}");
    cx.simulate_keystrokes(KEY);
    assert_eq!(text(&e, cx), "abc {{b}}");
    assert!(!is_marked(cx));
    assert_eq!(keys_of("tiny", cx), 0);
}

fn keys_of(action: &'static str, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        keymap.bindings_for_action(&Act(action)).count()
    })
}

fn with_key(name: &'static str, key: &'static str) -> AppHalf {
    let action = Action { name, key };
    AppHalf {
        typing: Typing {
            action,
            ..TINY.typing
        },
        ..TINY
    }
}

#[gpui::test]
fn a_sprig_key_of_the_core_is_left_out(cx: &mut TestAppContext) {
    let sprigs = [
        with_key("in the box", "ctrl-a"),
        with_key("on the canvas", "shift-p"),
        with_key("free", KEY),
        with_key("second", KEY),
    ];
    sprig::start(&sprigs, &[]);
    let (_, left_out) = crate::app::sprig_keys(&crate::app::core_keys());
    let named = |name: &str, key: &str| {
        format!("{name:?} of the sprig \"tiny\" has no key, for {key} is taken")
    };
    assert_eq!(
        left_out,
        [
            named("in the box", "ctrl-a"),
            named("on the canvas", "shift-p"),
            named("second", KEY),
        ]
    );
    let (wb, cx) = with_reply(cx, REPLY);
    for name in ["in the box", "on the canvas", "second"] {
        assert_eq!(keys_of(name, cx), 0, "{name}");
    }
    assert_eq!(keys_of("free", cx), 1);
    let e = composer(&wb, cx, "abc");
    cx.simulate_keystrokes("ctrl-a x");
    assert_eq!(text(&e, cx), "x", "ctrl-a still selects all");
}
