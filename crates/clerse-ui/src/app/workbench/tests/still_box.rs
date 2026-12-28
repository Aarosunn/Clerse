use super::unsent::select;
use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;

const NEW_CHAT: NodeId = 9;
const BRANCH: NodeId = 3;

thread_local! {
    static MARKS: RefCell<Vec<gpui::Mark>> = const { RefCell::new(vec![]) };
}

type Parts = BTreeMap<String, gpui::Bounds<Pixels>>;

fn parts_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: NodeId) -> Parts {
    for _ in 0..2 {
        wb.update(cx, |t, _| {
            (t.glide, t.section_fit, t.camera_auto) = (None, None, false);
            (t.camera.zoom, t.camera.pan) = (0.7, point(80., -100.));
        });
        advance_chats(cx, 0.2);
    }
    let mut around: Vec<String> = vec![];
    let (own, box_name) = (format!("win-{win}"), format!("box-{win}"));
    let mut parts = Parts::new();
    for m in MARKS.with_borrow(Clone::clone) {
        around.truncate(m.depth);
        around.push(m.name.replace(&box_name, "note-field"));
        let inside = around.contains(&own) && m.name != "note-editor";
        if inside {
            parts.insert(around.join("/"), m.bounds);
        }
    }
    parts
}

fn three_windows(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    gpui::on_marks(|marks, _| MARKS.set(marks.to_vec()));
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(2400.), px(1400.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        branch_3_made(&mut l.model);
        let mut chat = node(NEW_CHAT, None, Role::User);
        chat.status = clerse_protocol::NodeStatus::Draft;
        l.model.apply(Event::NodeCreated { node: chat });
        l.dirty = true;
    });
    draw(cx);
    (wb, cx)
}

fn types(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str) {
    wb.update_in(cx, |t, w, cx| {
        t.focus_composer(w, cx);
        t.input.update(cx, |i, cx| {
            i.fill(text.into());
            cx.emit(crate::chat::note_editor::NoteEvent::Edited);
            cx.notify();
        });
    });
}

fn moved(what: &str, was: &Parts, is: &Parts) -> Vec<String> {
    (was.iter())
        .filter(|(name, at)| is.get(*name) != Some(at))
        .map(|(name, at)| format!("{what}: {name} {at:?} -> {:?}", is.get(name)))
        .collect()
}

fn holds(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: NodeId, what: &str) {
    wb.update_in(cx, |t, w, cx| match what {
        "a queue" => {
            let not_heard_of = 999;
            t.queue
                .hold(win as WinId, 2, not_heard_of, "wait\nfor it".to_string());
            t.sync(cx);
        }
        "a file" => {
            let a = crate::chat::attach::image_input("a.png", "image/png", b"x").unwrap();
            t.with_live(w, cx, |l| l.model.attach(a));
        }
        _ => {}
    });
}

#[gpui::test]
fn a_box_stays_as_it_is_when_another_window_is_picked(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    let texts = [
        String::new(),
        "one line".into(),
        "one\ntwo\nthree".into(),
        "some words that go on for a while. ".repeat(9),
        "a line\n".repeat(14) + "the end",
        format!("so \\(\\frac{{{}1}}{{2}}\\) is", "x + ".repeat(90)),
    ];
    let mut wrong = vec![];
    for (win, other) in [(NEW_CHAT, 1), (1, NEW_CHAT), (BRANCH, 1)] {
        for with in ["", "a file", "a queue"] {
            if with == "a queue" && win == NEW_CHAT {
                continue;
            }
            select(&wb, cx, win);
            holds(&wb, cx, win, with);
            for text in &texts {
                types(&wb, cx, text);
                let live = parts_of(&wb, cx, win);
                assert!(live.keys().any(|k| k.ends_with("note-field")), "{live:?}");
                let shows = |part: &str| live.keys().any(|k| k.contains(part));
                assert_eq!(shows("composer-chip-x-0"), !with.is_empty());
                assert_eq!(shows("queue-edit"), with == "a queue");
                let short: String = text.chars().take(12).collect();
                select(&wb, cx, other);
                let still = parts_of(&wb, cx, win);
                wrong.extend(moved(
                    &format!("{win} {short:?} {with}, left"),
                    &live,
                    &still,
                ));
                select(&wb, cx, win);
                let again = parts_of(&wb, cx, win);
                wrong.extend(moved(
                    &format!("{win} {short:?} {with}, back"),
                    &live,
                    &again,
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

#[gpui::test]
fn a_click_takes_a_file_out_of_a_box_that_was_left(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    select(&wb, cx, NEW_CHAT);
    holds(&wb, cx, NEW_CHAT, "a file");
    select(&wb, cx, 1);
    parts_of(&wb, cx, NEW_CHAT);
    let x = cx
        .debug_bounds("composer-chip-x-0")
        .expect("the file shows");
    click(cx, x.center());
    draw(cx);
    let (win, files) = wb.read_with(cx, |t, _| {
        let files = t.live_ref().unwrap().model.attachments.len();
        (
            t.composer_win,
            files + t.drafts.values().map(|d| d.files.len()).sum::<usize>(),
        )
    });
    assert_eq!((win, files), (Some(NEW_CHAT as WinId), 0));
}

#[gpui::test]
fn the_btw_box_stays_as_it_is_when_another_window_is_picked(cx: &mut TestAppContext) {
    let (wb, cx) = three_windows(cx);
    select(&wb, cx, 1);
    wb.update_in(cx, |t, w, cx| {
        t.open_panel(1, crate::state::BtwMode::Ask, w, cx);
    });
    cx.simulate_input("one two");
    opened(cx);
    let box_at = |cx: &mut VisualTestContext| cx.debug_bounds("btw-box").map(|b| b.size);
    let live = box_at(cx);
    assert!(live.is_some());
    select(&wb, cx, BRANCH);
    opened(cx);
    assert_eq!(box_at(cx), live);
}

#[gpui::test]
fn an_agents_box_stays_as_it_is_when_another_window_is_picked(cx: &mut TestAppContext) {
    gpui::on_marks(|marks, _| MARKS.set(marks.to_vec()));
    let agents = json!([super::side::agent(10, 2, "Reader")]);
    let (wb, cx) = super::side::open_answered(Call::AgentList { node_id: 1 }, agents, cx);
    let key = crate::state::side_windows::SideKey {
        kind: crate::state::side_windows::SideKind::Agents,
        owner: 1,
    };
    wb.update(cx, |t, cx| t.open_side(key, 10, cx));
    super::side::settle(&wb, cx);
    let win = crate::chat::side::side_win(key.kind, 10);
    let mut pick = |id: WinId| {
        wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Select(id), w, cx));
        parts_of(&wb, cx, win as NodeId)
    };
    let (live, still) = (pick(win), pick(1));
    assert!(live.keys().any(|k| k.ends_with("composer-box")), "{live:?}");
    assert_eq!(moved("left", &live, &still), [""; 0]);
}
