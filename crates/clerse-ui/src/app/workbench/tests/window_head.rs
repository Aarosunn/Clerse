//! A window's head is kept from frame to frame (`theme/src/components/window_head.rs`).

use super::*;
use clerse_theme::components::{ModePill, Pill, PillTone, WindowFrame, name_field, window_frame};
use clerse_theme::icons::Icon;
use gpui::{IntoElement, ParentElement as _, Render, Styled as _, div};

type Change = fn(WindowFrame) -> WindowFrame;

/// A window whose parts note the `turn` they were made in.
struct Head {
    turn: usize,
    change: Change,
    did: Vec<(&'static str, usize)>,
}

impl Render for Head {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let turn = self.turn;
        let me = cx.weak_entity();
        let note = move |what| {
            let me = me.clone();
            move |cx: &mut gpui::App| me.update(cx, |t, _| t.did.push((what, turn))).unwrap()
        };
        let (min, max, close, mode) = (note("min"), note("max"), note("close"), note("mode"));
        let (tab, head) = (note("tab"), note("head"));
        let pill = ModePill {
            label: "auto".into(),
            tone: PillTone::Quiet,
            tip: "auto".into(),
        };
        let frame = window_frame(true, "Name")
            .id("win")
            .on_minimize(move |_, _, cx| min(cx))
            .on_maximize(move |_, _, cx| max(cx))
            .on_close(Icon::X, move |_, _, cx| close(cx))
            .mode_pill(pill, move |_, cx| mode(cx))
            .on_head_down(move |_, _, cx| head(cx))
            .on_tab_down(move |_, _, cx| {
                cx.stop_propagation();
                tab(cx)
            });
        div()
            .size_full()
            .child((div().w(px(500.)).h(px(300.))).child((self.change)(frame).child(div())))
    }
}

fn head(cx: &mut TestAppContext) -> (Entity<Head>, &mut VisualTestContext) {
    clerse_theme::motion::desktop_asks(true);
    let (view, cx) = cx.add_window_view(|_, _| Head {
        turn: 0,
        change: |f| f,
        did: vec![],
    });
    cx.simulate_resize(gpui::size(px(800.), px(600.)));
    cx.run_until_parked();
    (view, cx)
}

/// What a part does may change while the head looks the same (an agent's window grows where a
/// chat's is focused): it does what the last frame said, though that did not draw it.
#[gpui::test]
fn a_kept_head_does_what_the_last_frame_said(cx: &mut TestAppContext) {
    let (view, cx) = head(cx);
    let layouts = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters().layouts);
    let before = layouts(cx);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let anew = layouts(cx) - before;
    view.update(cx, |t, cx| {
        t.turn = 1;
        cx.notify();
    });
    cx.run_until_parked();
    let again = layouts(cx) - before - anew;
    assert!(again * 2 < anew, "{again} layouts, all of it is {anew}");
    for (part, name) in [
        ("win-min-win", "min"),
        ("win-max-win", "max"),
        ("win-close-win", "close"),
        ("win-mode-win", "mode"),
        ("win-tab-win", "tab"),
    ] {
        let at = cx.debug_bounds(part).expect(part).center();
        cx.simulate_click(at, Modifiers::default());
        let did = view.update(cx, |t, _| std::mem::take(&mut t.did));
        assert_eq!(did, [(name, 1)], "{part}");
    }
    let (head, tab) = (
        cx.debug_bounds("win-head-win"),
        cx.debug_bounds("win-tab-win"),
    );
    let (head, tab) = (head.unwrap(), tab.unwrap());
    let free = gpui::point((tab.right() + head.right()) / 2., head.center().y);
    cx.simulate_click(free, Modifiers::default());
    view.read_with(cx, |t, _| assert_eq!(t.did, [("head", 1)]));
}

/// Whatever changes on it, a kept head looks like one drawn anew.
#[gpui::test]
fn a_kept_head_looks_like_one_drawn_anew(cx: &mut TestAppContext) {
    let (view, cx) = head(cx);
    let steps: [(&str, Change); 15] = [
        ("as it was", |f| f),
        ("its age", |f| f.meta("3 min")),
        ("working", |f| f.meta("working").pill(Pill::Live)),
        ("its time", |f| {
            f.meta("working").pill(Pill::Live).time("0:12")
        }),
        ("later", |f| {
            f.meta("working").pill(Pill::Live).time("10:13")
        }),
        ("waiting", |f| f.meta("waiting").pill(Pill::Waiting)),
        ("not the selected chat", |f| f.clay(true)),
        ("folded", |f| f.folded(true)),
        ("a tile", |f| f.tile(true)),
        ("a waiting tile", |f| f.tile(true).waiting(true)),
        ("a branch", |f| {
            f.tile(true).branch_point("from", |_, _, _| {})
        }),
        ("a branch fading in", |f| {
            f.tile(true)
                .branch_point("from", |_, _, _| {})
                .label_opacity(0.5)
        }),
        ("cut off", |f| f.tile(true).cut_from("gone", "tip")),
        ("a card", |f| {
            f.viewer().loose(true).chain(false).meta("Chat")
        }),
        ("renamed", |f| {
            f.title_field(name_field("Name", div().child("Name")))
        }),
    ];
    let mut looks = vec![];
    for (step, change) in steps {
        view.update(cx, |t, cx| {
            t.change = change;
            cx.notify();
        });
        cx.run_until_parked();
        let kept = cx.scene();
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert_eq!(kept, cx.scene(), "{step}");
        assert!(!looks.contains(&kept), "{step}: nothing changed");
        looks.push(kept);
    }
}
