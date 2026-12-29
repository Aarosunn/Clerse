use super::figure_btw::{ASKED, answer, ask, model, says, seven, with_card};
use super::figures::{made, open_with};
use super::live_files::{rows_inside, rows_with_places};
use super::*;
use crate::fixtures::figures::{FILTER, TREE};
use crate::viewer::view_win;
use clerse_protocol::{Aside, NodeStatus};

const NUMBERS: &str =
    "As a tree:\n\n```ui\nroot = Tree(\"Numbers\", [\"8\", \"3\", \"10\"])\n```\n\nThat is all.";
const BROKEN: &str = "As a tree:\n\n```ui\nroot = Canvas([circle)\n```";
const STEPS: &str = "```ui
root = Walkthrough(\"Steps\", [f1, f2])
f1 = Frame(\"One.\", Stat(\"Crates\", 1))
f2 = Frame(\"Two.\", Stat(\"Crates\", 2))
```

Go on.";

#[derive(Clone, Copy, Debug, PartialEq)]
enum In {
    Answer,
    History,
}
const BOTH: [In; 2] = [In::Answer, In::History];

type Opened<'a> = (Entity<Workbench>, &'a mut VisualTestContext);

fn of_chat(id: i64, status: NodeStatus, text: &str) -> Aside {
    Aside {
        view_id: None,
        ..answer(id, status, text)
    }
}

fn zoomed(wb: &Entity<Workbench>, cx: &mut VisualTestContext, zoom: f32) {
    wb.update(cx, |t, cx| {
        (t.glide, t.camera_auto) = (None, false);
        t.camera.zoom = zoom;
        let chat = t.scene.windows.iter().find(|w| w.id == 1).unwrap().rect;
        t.camera.pan = point(900. - chat.x * zoom, 40. - chat.y * zoom);
        cx.notify();
    });
    opened(cx);
}

fn popup(place: In, first: Aside, cx: &mut TestAppContext) -> Opened<'_> {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_with("Hello.", false, cx);
    model(&wb, cx, |m| m.select(Some(4)));
    match place {
        In::Answer => {
            wb.update_in(cx, |t, w, cx| t.open_btw_on(1, w, cx));
            cx.simulate_input(ASKED);
            cx.simulate_keystrokes("enter");
            let calls = goes_out(&wb, cx);
            assert!(matches!(&calls[..], [Call::AsideAsk { node_id: 4, .. }]));
            model(&wb, cx, |m| m.on_response(&calls[0], Ok(json!(first))));
        }
        In::History => {
            let row = sel(format!("btw-row-{}", first.id));
            says(&wb, cx, first);
            wb.update_in(cx, |t, w, cx| t.toggle_btw_history(1, w, cx));
            click_on(cx, row);
        }
    }
    zoomed(&wb, cx, 1.);
    (wb, cx)
}

fn rows(cx: &mut VisualTestContext) -> Vec<String> {
    draw(cx);
    let panel = cx.debug_bounds("btw-panel").expect("the popup is open");
    let rows = rows_inside(panel, cx).into_iter().map(|(_, row)| row);
    rows.collect()
}

fn answered(cx: &mut VisualTestContext) -> Vec<String> {
    let mut rows = rows(cx);
    let age_or_head = |row: &String| !row.starts_with("Asatree");
    let head = rows.iter().take_while(|r| age_or_head(r)).count();
    rows.split_off(head)
}

fn shows(cx: &mut VisualTestContext, text: &str) -> bool {
    rows(cx).iter().any(|row| row.contains(text))
}

fn is_there(cx: &mut VisualTestContext, button: &'static str) -> bool {
    opened(cx);
    cx.debug_bounds(button).is_some()
}

fn moves(cx: &mut VisualTestContext) -> bool {
    advance_chats(cx, 5.);
    let before = cx.scene();
    advance_chats(cx, 0.3);
    cx.scene() != before
}

#[gpui::test]
fn an_answer_shows_its_figure_and_no_source(cx: &mut TestAppContext) {
    let buttons = |place| match place {
        In::Answer => &["PintoView"][..],
        In::History => &["Thatisall.", "PinasnoteTurnintobranch", "Delete"],
    };
    for place in BOTH {
        let (wb, cx) = popup(place, of_chat(5, NodeStatus::Done, NUMBERS), cx);
        let drawn = [&["Asatree:", "Numbers", "8", "310"], buttons(place)].concat();
        assert_eq!(answered(cx), drawn, "{place:?}");
        let panel = cx.debug_bounds("btw-panel").unwrap();
        let title = (rows_inside(panel, cx).iter())
            .find(|r| r.1 == "Numbers")
            .map(|r| r.0);
        let on_it = point(panel.left() + px(100.), px(title.unwrap() + 30.));
        sent(&wb, cx);
        drag_by(cx, on_it, point(px(1200.), px(-100.)));
        assert_eq!(goes_out(&wb, cx), [], "it cannot be dragged out");
        assert_eq!(answered(cx), drawn, "{place:?}");
    }
}

#[gpui::test]
fn a_pinned_answer_draws_the_figure_the_popup_draws(cx: &mut TestAppContext) {
    let pinned = |place| match place {
        In::Answer => "btw-pin",
        In::History => "btw-pin-note",
    };
    for place in BOTH {
        let (wb, cx) = popup(place, of_chat(5, NodeStatus::Done, NUMBERS), cx);
        goes_out(&wb, cx);
        click_on(cx, pinned(place));
        let calls = goes_out(&wb, cx);
        let item = made(&wb, cx, &calls[0]);
        assert_eq!(item.text, Some(format!("{ASKED}\n\n{NUMBERS}")));
        let r = rect_of(&wb, cx, view_win(9));
        wb.update(cx, |t, _| t.camera.pan = point(900. - r.x, 100. - r.y));
        opened(cx);
        let rows = rows_with_places(sel(format!("win-{}", view_win(9))), cx);
        let rows: Vec<_> = rows.into_iter().map(|(_, row)| row).collect();
        let asked = ASKED.replace(' ', "");
        let drawn = [&asked, "Asatree:", "Numbers", "8", "310", "Thatisall."];
        assert_eq!(rows, drawn, "{place:?}");
    }
}

#[gpui::test]
fn a_figure_forms_while_its_answer_is_written_and_then_rests(cx: &mut TestAppContext) {
    let first = "As a tree:\n\n```ui\nroot = Row([a, b])\na = Stat(\"Crates\", 128)\n";
    let whole = format!("{first}b = Stat(\"Tests\", 9)\n```");
    for place in BOTH {
        let (wb, cx) = popup(place, of_chat(5, NodeStatus::Streaming, "As a tree:"), cx);
        assert!(!moves(cx), "{place:?}: only words");
        says(&wb, cx, of_chat(5, NodeStatus::Streaming, first));
        assert!(moves(cx), "{place:?}: it waits for its second part");
        assert!(shows(cx, "Crates") && !shows(cx, "root"), "{place:?}");
        says(&wb, cx, of_chat(5, NodeStatus::Done, &whole));
        assert!(!moves(cx), "{place:?}: finished");
        assert!(shows(cx, "Crates") && shows(cx, "Tests"), "{place:?}");
    }
}

#[gpui::test]
fn a_figure_in_a_btw_is_code_while_figures_are_off(cx: &mut TestAppContext) {
    for place in BOTH {
        let (wb, cx) = popup(place, of_chat(5, NodeStatus::Done, NUMBERS), cx);
        for on in [false, true] {
            model(&wb, cx, |m| m.figures = Some(on));
            let seen = [shows(cx, "root=Tree("), answered(cx)[1] == "Numbers"];
            assert_eq!(seen, [!on, on], "{place:?}");
        }
    }
}

#[gpui::test]
fn a_figure_that_cannot_be_drawn_stays_code_in_a_btw(cx: &mut TestAppContext) {
    for place in BOTH {
        let (_, cx) = popup(place, of_chat(5, NodeStatus::Done, BROKEN), cx);
        assert_eq!(
            answered(cx)[1..3],
            ["ui", "root=Canvas([circle)"],
            "{place:?}"
        );
    }
}

#[gpui::test]
fn each_answer_has_a_walkthrough_of_its_own_once_it_is_written(cx: &mut TestAppContext) {
    const ON: [&str; 2] = ["on-5-6-0-0-0", "on-6-6-0-0-0"];
    const BACK: [&str; 2] = ["back-5-6-0-0-0", "back-6-6-0-0-0"];
    for place in BOTH {
        let (wb, cx) = popup(place, of_chat(5, NodeStatus::Streaming, STEPS), cx);
        advance_chats(cx, 5.);
        assert!(shows(cx, "One.") && !is_there(cx, ON[0]), "{place:?}");
        says(&wb, cx, of_chat(5, NodeStatus::Done, STEPS));
        click_on(cx, ON[0]);
        assert!(is_there(cx, BACK[0]), "{place:?}");
        assert_eq!(goes_out(&wb, cx), []);
        if place == In::History {
            says(&wb, cx, of_chat(6, NodeStatus::Done, STEPS));
            click_on(cx, "btw-row-6");
            assert!(is_there(cx, ON[1]) && !is_there(cx, BACK[1]));
            click_on(cx, "btw-row-5");
            assert!(is_there(cx, BACK[0]), "it stays where it was");
        }
    }
}

#[gpui::test]
fn a_wide_figure_keeps_to_the_popup_and_scrolls_with_the_text(cx: &mut TestAppContext) {
    let (wb, cx) = popup(In::Answer, of_chat(5, NodeStatus::Done, FILTER), cx);
    for zoom in [0.2, 1., 2.] {
        zoomed(&wb, cx, zoom);
        let widths = [false, true].map(|on| {
            model(&wb, cx, |m| m.figures = Some(on));
            opened(cx);
            cx.debug_bounds("btw-panel").unwrap().size.width
        });
        assert_eq!(widths, [px(360. * zoom); 2]);
        assert!(!shows(cx, "root="), "drawn at {zoom}");
    }
    zoomed(&wb, cx, 1.);
    let ends = |cx: &mut VisualTestContext| [shows(cx, "RClow-passfilter"), shows(cx, "Below")];
    assert_eq!(ends(cx), [true, false]);
    let middle = cx.debug_bounds("btw-panel").unwrap().center();
    cx.simulate_event(gpui::ScrollEvent {
        position: middle,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-3000.))),
        ..Default::default()
    });
    opened(cx);
    assert_eq!(ends(cx), [false, true]);
}

#[gpui::test]
fn a_figure_that_is_out_of_the_chat_is_drawn_in_an_answer(cx: &mut TestAppContext) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = with_card(cx);
    says(&wb, cx, of_chat(4, NodeStatus::Done, TREE));
    wb.update_in(cx, |t, w, cx| t.toggle_btw_history(1, w, cx));
    zoomed(&wb, cx, 1.);
    click_on(cx, "btw-row-4");
    assert!(cx.debug_bounds("figure-4-0.1").is_none(), "out of the chat");
    assert!(shows(cx, "BSTafterinserting5") && !shows(cx, "root="));
}

#[gpui::test]
fn on_a_card_only_the_history_shows_the_changed_figure(cx: &mut TestAppContext) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = with_card(cx);
    let calls = ask(&wb, cx, ASKED);
    let done = answer(5, NodeStatus::Done, &seven());
    model(&wb, cx, |m| m.on_response(&calls[0], Ok(json!(done))));
    opened(cx);
    let seen = |cx: &mut VisualTestContext| {
        [
            shows(cx, "Inserting5"),
            shows(cx, "Insert7"),
            shows(cx, "root="),
        ]
    };
    assert_eq!(seen(cx), [true, false, false]);
    wb.update_in(cx, |t, w, cx| t.toggle_btw_history(view_win(9), w, cx));
    click_on(cx, "btw-row-5");
    opened(cx);
    assert_eq!(seen(cx), [true, true, false]);
}
