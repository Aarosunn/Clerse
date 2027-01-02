use super::clear::{cleared, cut, open_family, tell};
use super::*;
use crate::app::unsent::{Keeper, Said};
use crate::app::workbench::about::{AboutEdit, AboutEnd};
use crate::state::unsent::{Made, Unsent, What};
use clerse_protocol::{Aside, AttachmentInput, AttachmentKind, Author, NodeStatus, TurnOptions};
use clerse_theme::components::EditMode;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

pub(super) type App<'a> = (Entity<Workbench>, &'a mut VisualTestContext);

pub(super) fn app(cx: &mut TestAppContext, nodes: Vec<clerse_protocol::Node>) -> App<'_> {
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    draw(cx);
    sent(&wb, cx);
    (wb, cx)
}

pub(super) fn chat(reply: NodeStatus) -> Vec<clerse_protocol::Node> {
    let mut nodes = vec![
        said(1, None, Role::User, "a question"),
        said(2, Some(1), Role::Assistant, "an answer"),
        heads_branch(node(3, Some(2), Role::User)),
    ];
    nodes[1].status = reply;
    nodes[2].status = NodeStatus::Draft;
    nodes
}

pub(super) fn left(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Unsent> {
    let all = wb.update(cx, |t, cx| t.unsent(cx));
    serde_json::from_value(json!(all)).unwrap()
}

pub(super) struct Heard {
    from: UnboundedReceiver<Said>,
    to: UnboundedSender<Said>,
}

impl Heard {
    pub(super) fn keeping(
        wb: &Entity<Workbench>,
        cx: &mut VisualTestContext,
        root: &std::path::Path,
    ) -> Heard {
        let (keeper, from) = Keeper::start(root.to_path_buf());
        let (to, said) = unbounded();
        wb.update_in(cx, |t, w, cx| t.keep_unsent_with((keeper, said), w, cx));
        Heard { from, to }
    }

    pub(super) fn pass_on(&mut self, cx: &mut VisualTestContext) {
        while let Ok(said) = self.from.try_recv() {
            self.to.unbounded_send(said).ok();
        }
        cx.run_until_parked();
    }
}

pub(super) fn finds(wb: &Entity<Workbench>, cx: &mut VisualTestContext, all: Vec<Unsent>) {
    wb.update(cx, |t, cx| t.unsent_found(all, cx));
    draw(cx);
    draw(cx);
}

fn at(node: NodeId, what: What) -> Unsent {
    Unsent {
        project: Some(Made { id: 1, at: 0 }),
        node: Some(Made { id: node, at: 0 }),
        what,
        wiped: None,
    }
}

fn draft(text: &str) -> What {
    What::Draft {
        message: text.into(),
        options: TurnOptions::default(),
        newest: Some(3),
    }
}

fn waits(text: &str, after_stop: bool) -> What {
    What::Held {
        reply: Made { id: 2, at: 0 },
        messages: vec![text.into()],
        after_stop,
        options: TurnOptions::default(),
    }
}

pub(super) fn select(wb: &Entity<Workbench>, cx: &mut VisualTestContext, node: NodeId) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.model.select(Some(node)));
    });
    draw(cx);
}

fn draft_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId) -> Option<String> {
    wb.read_with(cx, |t, _| t.drafts.get(&win).map(|d| d.text.clone()))
}

fn picked() -> TurnOptions {
    TurnOptions {
        account_id: Some(2),
        model: Some("gpt".into()),
        effort: Some("high".into()),
    }
}

fn file() -> AttachmentInput {
    AttachmentInput {
        kind: AttachmentKind::File,
        name: "notes.txt".into(),
        media_type: None,
        data: "a file".into(),
        upload: None,
    }
}

#[gpui::test]
fn drafts_are_back_in_their_boxes_with_files_and_picks(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    select(&wb, cx, 2);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("for the chat");
    wb.update(cx, |t, _| {
        t.controls.pick_again(1, picked());
        t.live_mut().unwrap().model.attach(file());
    });
    select(&wb, cx, 3);
    cx.simulate_input("for the branch");
    open_workspace(&wb, cx, 2, &[]);
    wb.update(cx, |t, cx| {
        t.input.update(cx, |i, _| i.fill("for a new chat".into()));
    });
    let all = left(&wb, cx);
    assert_eq!(all.len(), 3, "{all:?}");

    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    finds(&wb, cx, all.clone());
    select(&wb, cx, 2);
    assert_eq!(box_text(&wb, cx), "for the chat");
    let (options, files) = wb.read_with(cx, |t, _| {
        let l = t.live_ref().unwrap();
        (t.controls.options(1), l.model.attachments.clone())
    });
    assert_eq!((options, files), (picked(), vec![file()]));
    select(&wb, cx, 3);
    assert_eq!(box_text(&wb, cx), "for the branch");
    assert_eq!(left(&wb, cx), all, "also what waits for its workspace");
    open_workspace(&wb, cx, 2, &[]);
    assert_eq!(box_text(&wb, cx), "for a new chat");
    assert_eq!(left(&wb, cx), all);
    assert_eq!(sent(&wb, cx), vec![]);
}

#[gpui::test]
fn what_was_typed_is_saved_while_an_older_line_is_in_the_box(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    cx.simulate_keystrokes("enter");
    cx.simulate_input("abc");
    cx.simulate_keystrokes("up");
    assert_eq!(box_text(&wb, cx), "a question");
    assert_eq!(left(&wb, cx), [at(1, draft("abc"))]);
}

#[gpui::test]
fn a_queue_whose_reply_still_runs_goes_on_waiting(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Streaming));
    select(&wb, cx, 2);
    cx.simulate_keystrokes("enter");
    for text in ["one", "two"] {
        cx.simulate_input(text);
        cx.simulate_keystrokes("enter");
    }
    wb.update(cx, |t, _| t.controls.pick_again(1, picked()));
    let all = left(&wb, cx);

    let (wb, cx) = app(cx, chat(NodeStatus::Streaming));
    finds(&wb, cx, all);
    let held = wb.read_with(cx, |t, _| t.queue.paragraphs(1));
    assert_eq!(held, ["one", "two"]);
    assert_eq!(sent(&wb, cx), vec![]);
    let end = Event::Result {
        node_id: 2,
        text: "ok".into(),
        cost_usd: None,
        usage: json!(null),
        is_error: false,
        reason: None,
    };
    turn_ends(&wb, cx, end);
    let send = Call::TurnSend {
        node_id: 2,
        prompt: "one\n\ntwo".into(),
        options: picked(),
        attachments: vec![],
        goes_on: true,
    };
    assert_eq!(sent(&wb, cx), [send]);
}

#[gpui::test]
fn a_queue_whose_reply_ended_meanwhile_is_in_its_box_and_not_sent(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    select(&wb, cx, 2);
    finds(
        &wb,
        cx,
        vec![at(1, waits("queued", true)), at(1, draft("typed"))],
    );
    let text = box_text(&wb, cx);
    assert!(text.contains("queued") && text.contains("typed"), "{text}");
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert!(status.contains("ended while Clerse was closed"), "{status}");
    assert_eq!(sent(&wb, cx), vec![]);
}

#[gpui::test]
fn a_queue_that_was_sent_does_not_come_back(cx: &mut TestAppContext) {
    let mut nodes = chat(NodeStatus::Done);
    nodes.push(said(4, Some(2), Role::User, "queued"));
    let (wb, cx) = app(cx, nodes);
    finds(&wb, cx, vec![at(1, waits("queued", false))]);
    assert_eq!(left(&wb, cx), []);
}

#[gpui::test]
fn open_editors_and_side_questions_come_back(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    select(&wb, cx, 2);
    wb.update_in(cx, |t, w, cx| {
        let of_items = &t.live_ref().unwrap().node_of_item;
        let (&(win, item), _) = of_items.iter().find(|(_, n)| **n == 1).unwrap();
        t.start_msg_edit(win, item, w, cx);
        let editor = t.msg_edit.as_ref().unwrap().editor.clone();
        editor.update(cx, |e, _| e.fill("other words".into()));
        t.open_btw_on(1, w, cx);
        let input = t.btw.panel.as_ref().unwrap().input.clone();
        input.update(cx, |i, _| i.fill("why?".into()));
    });
    draw(cx);
    let mut all = left(&wb, cx);
    assert_eq!(all.len(), 2, "{all:?}");
    let shown = String::from("a reply in the user's words");
    all.push(at(
        2,
        What::Edit {
            reply: true,
            text: shown,
        },
    ));

    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    finds(&wb, cx, all.clone());
    let open = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            let edit = t.msg_edit.as_ref().expect("an editor is open");
            (edit.mode(), edit.editor.read(cx).text().to_string())
        })
    };
    assert_eq!(open(&wb, cx), (EditMode::Ask, "other words".into()));
    let asked = wb.read_with(cx, |t, cx| t.btw.typed(cx));
    assert_eq!(asked, Some((1, "why?".into())));
    assert_eq!(left(&wb, cx).len(), 3, "the second editor waits");
    wb.update_in(cx, |t, w, cx| {
        t.finish_msg_edit(clerse_theme::components::EditEnd::Cancel, w, cx);
    });
    draw(cx);
    draw(cx);
    let shown = "a reply in the user's words".to_string();
    assert_eq!(open(&wb, cx), (EditMode::ReplyEdit, shown));
}

#[gpui::test]
fn a_closed_btw_panel_opens_with_the_question_that_was_not_asked(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    wb.update_in(cx, |t, w, cx| {
        t.open_btw_on(1, w, cx);
        let input = t.btw.panel.as_ref().unwrap().input.clone();
        input.update(cx, |i, _| i.fill("why?".into()));
        t.close_btw(w, cx);
    });
    draw(cx);
    assert_eq!(left(&wb, cx).len(), 1);
    wb.update_in(cx, |t, w, cx| t.open_btw_on(1, w, cx));
    let asked = wb.read_with(cx, |t, cx| t.btw.typed(cx));
    assert_eq!(asked, Some((1, "why?".into())));
}

#[gpui::test]
fn a_description_that_was_being_typed_is_saved(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let text = "what this is".to_string();
    finds(
        &wb,
        cx,
        vec![at(
            1,
            What::About {
                text,
                typed_on: None,
            },
        )],
    );
    let calls = sent(&wb, cx);
    let saved = |c: &Call| matches!(c, Call::ChatUpdate { node_id: 1, description: Some(d), .. } if d == "what this is");
    let call = calls.iter().find(|c| saved(c)).expect("it is saved");
    assert_eq!(left(&wb, cx).len(), 1, "until the daemon has it");
    let mut chat = said(1, None, Role::User, "a question");
    chat.content.description = Some("what this is".into());
    wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        m.on_response(call, Ok(json!(chat)));
    });
    assert_eq!(left(&wb, cx), []);
}

fn went_out(call: Call) -> What {
    What::Sent {
        call,
        request: 77,
        since: None,
        stood: None,
        newest: 3,
        card: None,
    }
}

#[gpui::test]
fn a_send_without_an_answer_is_there_or_back_in_the_box(cx: &mut TestAppContext) {
    let send = Call::TurnSend {
        node_id: 2,
        prompt: "go on".into(),
        options: TurnOptions::default(),
        attachments: vec![],
        goes_on: true,
    };
    let mut nodes = chat(NodeStatus::Done);
    let mut arrived = said(4, Some(2), Role::User, "go on");
    arrived.content.send_id = Some(77);
    nodes.push(arrived);
    let (wb, cx) = app(cx, nodes);
    finds(&wb, cx, vec![at(2, went_out(send.clone()))]);
    assert_eq!(left(&wb, cx), []);

    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    select(&wb, cx, 2);
    finds(&wb, cx, vec![at(2, went_out(send))]);
    assert_eq!(box_text(&wb, cx), "go on");
    assert_eq!(sent(&wb, cx), vec![]);
}

#[gpui::test]
fn a_side_question_without_an_answer_is_there_or_back(cx: &mut TestAppContext) {
    let ask = Call::AsideAsk {
        node_id: 2,
        prompt: "why?".into(),
        view_id: None,
        formula: None,
    };
    for arrived in [true, false] {
        let (wb, cx) = app(cx, chat(NodeStatus::Done));
        select(&wb, cx, 2);
        finds(&wb, cx, vec![at(2, went_out(ask.clone()))]);
        let aside = Aside {
            id: 9,
            project_id: 1,
            node_id: Some(2),
            question: "why?".into(),
            status: NodeStatus::Done,
            ..serde_json::from_value(json!({
                "id": 9, "project_id": 1, "node_id": 2, "question": "why?", "status": "done",
                "content": {}, "created_at": 0
            }))
            .unwrap()
        };
        let asides: Vec<Aside> = arrived.then_some(aside).into_iter().collect();
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let list = Call::AsideList { project_id: 1 };
                l.model.on_response(&list, Ok(json!(asides)));
            });
        });
        draw(cx);
        let back = if arrived { "" } else { "why?" };
        assert_eq!(box_text(&wb, cx), back);
    }
}

#[gpui::test]
fn a_text_goes_to_no_other_chat_or_workspace(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let mut chat_gone = at(1, draft("of a purged chat"));
    chat_gone.node = Some(Made { id: 1, at: 5 });
    let mut elsewhere = at(1, draft("of another daemon"));
    elsewhere.project = Some(Made { id: 1, at: 5 });
    finds(&wb, cx, vec![chat_gone, elsewhere.clone()]);
    select(&wb, cx, 2);
    assert_eq!(box_text(&wb, cx), "");
    assert_eq!(draft_of(&wb, cx, 1), None);
    assert_eq!(left(&wb, cx), [elsewhere], "it waits for its own");
}

#[gpui::test]
fn the_texts_of_two_apps_are_both_there_and_the_same_one_only_once(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    select(&wb, cx, 2);
    finds(&wb, cx, vec![at(1, draft("one"))]);
    finds(&wb, cx, vec![at(1, draft("one"))]);
    assert_eq!(box_text(&wb, cx), "one");
    finds(&wb, cx, vec![at(1, draft("two"))]);
    assert_eq!(box_text(&wb, cx), "two\n\none");
}

#[gpui::test]
fn a_closed_window_leaves_its_text_to_the_next_app(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("unsent");
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let _heard = Heard::keeping(&wb, cx, &root);
    select(&wb, cx, 2);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("half a thou");
    drop(wb);
    cx.update(|w, _| w.remove_window());
    cx.run_until_parked();

    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let mut heard = Heard::keeping(&wb, cx, &root);
    select(&wb, cx, 2);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while box_text(&wb, cx).is_empty() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
        heard.pass_on(cx);
        draw(cx);
    }
    assert_eq!(box_text(&wb, cx), "half a thou");
}

#[gpui::test]
fn a_camera_that_rests_is_saved_when_the_window_closes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let _heard = Heard::keeping(&wb, cx, &dir.path().join("unsent"));
    camera_saved(&wb, cx);
    wb.update(cx, |t, cx| {
        t.glide = None;
        t.camera.zoom = 0.3;
        t.camera.pan = point(60., 120.);
        cx.notify();
    });
    draw(cx);
    assert!(
        sent(&wb, cx).is_empty(),
        "the save waits for the camera to rest"
    );
    assert!(cx.simulate_close());
    let saved = sent(&wb, cx).into_iter().find_map(|c| match c {
        Call::CanvasSet { layout, .. } => layout.camera,
        _ => None,
    });
    let camera = saved.expect("the camera was saved");
    assert_eq!(
        camera,
        crate::canvas::placement::camera_out((60., 120.), 0.3)
    );
}

#[gpui::test]
fn a_window_that_would_lose_its_text_says_so_before_it_closes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("unsent");
    std::fs::write(&root, "in the way").unwrap();
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let mut heard = Heard::keeping(&wb, cx, &root);
    select(&wb, cx, 2);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("half a thou");
    assert!(!cx.simulate_close());
    let status = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let m = &t.live_ref().unwrap().model;
            (m.status.clone(), m.status_is_error())
        })
    };
    heard.pass_on(cx);
    let (said, error) = status(cx);
    assert!(
        error && said.contains("close Clerse again to lose it"),
        "{said}"
    );
    assert!(cx.simulate_close());
    std::fs::remove_file(&root).unwrap();
    assert!(cx.simulate_close());
    drop(wb);
    assert!(root.is_dir(), "it was saved after all");
}

#[gpui::test]
fn what_cannot_be_read_back_is_said_in_the_app(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let why = "notes.txt is no longer attached";
    wb.update(cx, |t, cx| t.keeper_said(Said::NotRead(why.into()), cx));
    draw(cx);
    let said = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(said, why);
}

#[gpui::test]
fn a_pick_outlives_the_app_though_the_box_is_empty(cx: &mut TestAppContext) {
    use super::composer::pick_model;
    use clerse_theme::components::PickAt;
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    select(&wb, cx, 2);
    assert_eq!(left(&wb, cx), []);
    pick_model(&wb, cx, 1, PickAt::Model(1));
    let options = wb.read_with(cx, |t, _| t.controls.options(1));
    assert_eq!(options.account_id, Some(2));
    let all = left(&wb, cx);
    assert_eq!(all.len(), 1, "{all:?}");

    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    finds(&wb, cx, all.clone());
    assert_eq!(left(&wb, cx), all);
    select(&wb, cx, 2);
    let cue = wb.read_with(cx, |t, cx| {
        let view = t.windows[&1].read(cx).composer_ui.clone();
        view.and_then(|v| v.cue)
    });
    assert_eq!(cue.as_deref(), Some(crate::chat::CACHE_RESET_CUE));
    cx.simulate_keystrokes("enter");
    cx.simulate_input("go on");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    let on = calls.iter().find_map(|c| match c {
        Call::TurnSend { options, .. } => Some(options),
        _ => None,
    });
    assert_eq!(on, Some(&options), "{calls:?}");
    assert!(left(&wb, cx).iter().all(|u| u.what != all[0].what));

    let mut nodes = chat(NodeStatus::Done);
    nodes.push(said(4, Some(2), Role::User, "from elsewhere"));
    let (wb, cx) = app(cx, nodes);
    finds(&wb, cx, all);
    assert_eq!(left(&wb, cx), []);
}

#[gpui::test]
fn a_text_comes_back_without_its_old_model_when_the_chat_went_on(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    select(&wb, cx, 2);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("half a thought");
    wb.update(cx, |t, _| t.controls.pick_again(1, picked()));
    let all = left(&wb, cx);

    let mut nodes = chat(NodeStatus::Done);
    nodes.push(said(4, Some(2), Role::User, "from elsewhere"));
    nodes[3].content.model = Some("opus".into());
    let (wb, cx) = app(cx, nodes);
    finds(&wb, cx, all);
    select(&wb, cx, 4);
    assert_eq!(box_text(&wb, cx), "half a thought");
    let options = wb.read_with(cx, |t, _| t.controls.options(1));
    assert_eq!(options.model.as_deref(), Some("opus"));
    assert_eq!(options.account_id, None);
}

#[gpui::test]
fn a_pick_for_a_new_chat_outlives_the_app(cx: &mut TestAppContext) {
    use super::composer::pick_model;
    use clerse_theme::components::PickAt;
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    open_workspace(&wb, cx, 2, &[]);
    pick_model(&wb, cx, 1, PickAt::Model(1));
    let options = wb.read_with(cx, |t, _| t.controls.options(EMPTY_WIN));
    assert_eq!(options.account_id, Some(2));
    open_workspace(&wb, cx, 1, &chat(NodeStatus::Done));
    let all = left(&wb, cx);
    assert_eq!(all.len(), 1, "{all:?}");

    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    finds(&wb, cx, all.clone());
    assert_eq!(left(&wb, cx), all, "it waits for its workspace");
    open_workspace(&wb, cx, 2, &[]);
    draw(cx);
    let again = wb.read_with(cx, |t, _| t.controls.options(EMPTY_WIN));
    assert_eq!(again, options);
}

#[gpui::test]
fn a_text_typed_before_any_workspace_was_open_is_for_the_first(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    select(&wb, cx, 2);
    let nowhere = Unsent {
        project: None::<Made>,
        node: None,
        what: draft("early"),
        wiped: None,
    };
    finds(&wb, cx, vec![nowhere]);
    assert_eq!(box_text(&wb, cx), "early");
}

fn renames(wb: &Entity<Workbench>, cx: &mut VisualTestContext, win: WinId, name: &str) {
    wb.update_in(cx, |t, w, cx| t.start_rename(win, w, cx));
    draw(cx);
    cx.simulate_input(name);
}

fn titles(calls: &[Call]) -> Vec<String> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::ChatUpdate { title, .. } => title.clone(),
            Call::ViewUpdate { item, .. } => item.as_ref().map(|i| i.title.clone()),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn a_name_that_was_being_typed_is_saved(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    renames(&wb, cx, 3, "a branch");
    let all = left(&wb, cx);
    assert_eq!(all.len(), 1, "{all:?}");

    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    finds(&wb, cx, all);
    assert_eq!(titles(&sent(&wb, cx)), ["a branch"]);
    assert_eq!(left(&wb, cx), []);
}

#[gpui::test]
fn what_was_typed_on_a_card_comes_back_to_it(cx: &mut TestAppContext) {
    use clerse_protocol::ViewKind::{List, Note};
    let item = |kind, text: &str| clerse_protocol::ViewItem {
        kind,
        title: "a card".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(text.into()),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    let cards = [a_view(3, item(Note, "x")), a_view(4, item(List, ""))];
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let list = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let call = Call::ViewList { project_id: 1 };
                l.model.on_response(&call, Ok(json!(cards.clone())));
            });
        });
        draw(cx);
        draw(cx);
    };
    list(&wb, cx);
    let step = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            let w = t.windows.get(&crate::viewer::view_win(4))?;
            w.read(cx).step_typed(cx)
        })
    };
    wb.update_in(cx, |t, w, cx| {
        let list = t.windows[&crate::viewer::view_win(4)].clone();
        assert!(list.update(cx, |l, cx| l.step_again("half a st", w, cx)));
    });
    renames(&wb, cx, crate::viewer::view_win(3), "Ideas");
    let all = left(&wb, cx);
    assert_eq!(all.len(), 2, "{all:?}");

    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    finds(&wb, cx, all);
    assert_eq!(left(&wb, cx).len(), 2, "the cards are not there yet");
    list(&wb, cx);
    assert_eq!(step(&wb, cx).as_deref(), Some("half a st"));
    assert_eq!(titles(&sent(&wb, cx)), ["Ideas"]);
}

#[gpui::test]
fn a_description_stays_in_its_field_while_the_daemon_is_away(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    wb.update_in(cx, |t, w, cx| t.start_about_edit(1, w, cx));
    draw(cx);
    cx.simulate_input("about this");
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.on_disconnected("gone");
    });
    cx.simulate_keystrokes("enter");
    let typed = wb.read_with(cx, |t, cx| {
        let edit = t.about_edit.as_ref()?;
        Some(edit.editor.read(cx).text().to_string())
    });
    assert_eq!(typed.as_deref(), Some("about this"));
}

fn descriptions(calls: &[Call]) -> Vec<(NodeId, String)> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::ChatUpdate {
                node_id,
                description: Some(text),
                ..
            } => Some((*node_id, text.clone())),
            _ => None,
        })
        .collect()
}

fn described_while_away<'a>(cx: &'a mut TestAppContext, typed: &str) -> App<'a> {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    wb.update_in(cx, |t, w, cx| t.start_about_edit(1, w, cx));
    draw(cx);
    cx.simulate_input(typed);
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.on_disconnected("gone");
    });
    click(cx, point(px(5.), px(700.)));
    wb.update(cx, |t, _| {
        let m = &mut t.live_mut().unwrap().model;
        m.on_connected();
        let list = Call::NodeList { project_id: 1 };
        m.on_response(&list, Ok(json!(chat(NodeStatus::Done))));
    });
    draw(cx);
    sent(&wb, cx);
    (wb, cx)
}

#[gpui::test]
fn a_description_the_daemon_did_not_get_is_saved_when_its_workspace_is_back(
    cx: &mut TestAppContext,
) {
    for (typed, kept) in [("about this", vec!["about this"]), ("", vec![])] {
        let (wb, cx) = described_while_away(cx, typed);
        open_workspace(&wb, cx, 2, &[]);
        advance_chats(cx, 2.);
        let about = |text: &&str| {
            at(
                1,
                What::About {
                    text: (*text).into(),
                    typed_on: Some(String::new()),
                },
            )
        };
        let all: Vec<Unsent> = kept.iter().map(about).collect();
        assert_eq!(left(&wb, cx), all);
        assert_eq!(descriptions(&sent(&wb, cx)), []);
        open_workspace(&wb, cx, 1, &chat(NodeStatus::Done));
        draw(cx);
        let saved: Vec<_> = kept.iter().map(|text| (1, text.to_string())).collect();
        assert_eq!(descriptions(&sent(&wb, cx)), saved);
    }
}

#[gpui::test]
fn a_description_the_daemon_did_not_get_is_saved_when_its_chat_is_closed(cx: &mut TestAppContext) {
    let (wb, cx) = described_while_away(cx, "about this");
    let mut closed = chat(NodeStatus::Done).remove(0);
    closed.content.off_canvas = true;
    turn_ends(&wb, cx, Event::NodeUpdated { node: closed });
    advance_chats(cx, 2.);
    assert!(wb.read_with(cx, |t, _| t.about_edit.is_none()));
    let saved = [(1, "about this".to_string())];
    assert_eq!(descriptions(&sent(&wb, cx)), saved);
}

fn described_by(author: Author) -> Vec<clerse_protocol::Node> {
    let mut nodes = chat(NodeStatus::Done);
    nodes[0].content.description = Some("newer".into());
    nodes[0].content.described_by = Some(author);
    nodes
}

fn newer_one_stays(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    draw(cx);
    draw(cx);
    assert_eq!(descriptions(&sent(wb, cx)), []);
    assert_eq!(box_text(wb, cx), "about this");
    let (stored, says) = wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        (m.description_of(1).to_string(), m.status.clone())
    });
    assert_eq!(stored, "newer");
    assert!(says.contains("changed in another window"), "{says}");
    assert_eq!(left(wb, cx).len(), 1);
    cx.simulate_keystrokes("enter");
    let saved = [(1, "about this".to_string())];
    assert_eq!(descriptions(&sent(wb, cx)), saved);
}

#[gpui::test]
fn a_description_put_away_does_not_go_over_a_newer_one(cx: &mut TestAppContext) {
    let (wb, cx) = described_while_away(cx, "about this");
    open_workspace(&wb, cx, 2, &[]);
    advance_chats(cx, 2.);
    open_workspace(&wb, cx, 1, &described_by(Author::Owner));
    newer_one_stays(&wb, cx);
}

#[gpui::test]
fn a_description_left_in_its_field_does_not_go_over_a_newer_one(cx: &mut TestAppContext) {
    let (wb, cx) = described_while_away(cx, "about this");
    let node = described_by(Author::Owner).remove(0);
    turn_ends(&wb, cx, Event::NodeUpdated { node });
    wb.update_in(cx, |t, w, cx| t.finish_about_edit(AboutEnd::Save, w, cx));
    newer_one_stays(&wb, cx);
}

#[gpui::test]
fn a_description_goes_over_the_one_this_window_saved_just_before(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    for (typed, first_comes_back) in [("newer", false), ("about this", true)] {
        wb.update_in(cx, |t, w, cx| t.start_about_edit(1, w, cx));
        draw(cx);
        cx.simulate_input(typed);
        if first_comes_back {
            let node = described_by(Author::Owner).remove(0);
            tell(&wb, cx, Event::NodeUpdated { node });
        }
        cx.simulate_keystrokes("enter");
        let saved = [(1, typed.to_string())];
        assert_eq!(descriptions(&sent(&wb, cx)), saved);
    }
}

#[gpui::test]
fn a_description_kept_over_a_restart_does_not_go_over_a_newer_one(cx: &mut TestAppContext) {
    let (wb, cx) = described_while_away(cx, "about this");
    let all = left(&wb, cx);
    let (wb, cx) = app(cx, described_by(Author::Owner));
    finds(&wb, cx, all);
    newer_one_stays(&wb, cx);
}

#[gpui::test]
fn a_description_beside_a_newer_one_waits_while_its_chat_is_closed(cx: &mut TestAppContext) {
    let (wb, cx) = described_while_away(cx, "about this");
    let mut closed = described_by(Author::Owner).remove(0);
    closed.content.off_canvas = true;
    turn_ends(&wb, cx, Event::NodeUpdated { node: closed });
    advance_chats(cx, 2.);
    draw(cx);
    assert_eq!(descriptions(&sent(&wb, cx)), []);
    assert_eq!(box_text(&wb, cx), "");
    assert_eq!(left(&wb, cx).len(), 1);
    let node = described_by(Author::Owner).remove(0);
    turn_ends(&wb, cx, Event::NodeUpdated { node });
    newer_one_stays(&wb, cx);
}

#[gpui::test]
fn a_description_put_away_goes_over_one_an_agent_wrote(cx: &mut TestAppContext) {
    let (wb, cx) = described_while_away(cx, "about this");
    open_workspace(&wb, cx, 2, &[]);
    advance_chats(cx, 2.);
    open_workspace(&wb, cx, 1, &described_by(Author::Agent));
    draw(cx);
    let saved = [(1, "about this".to_string())];
    assert_eq!(descriptions(&sent(&wb, cx)), saved);
}

fn branch_described_while_away(cx: &mut TestAppContext) -> App<'_> {
    let (wb, cx) = open_family(cx);
    wb.update_in(cx, |t, w, cx| t.start_about_edit(3, w, cx));
    draw(cx);
    cx.simulate_input("about the branch");
    wb.update_in(cx, |t, w, cx| {
        t.live_mut().unwrap().model.on_disconnected("gone");
        t.finish_about_edit(AboutEnd::Save, w, cx);
        let m = &mut t.live_mut().unwrap().model;
        let nodes = m.nodes.clone();
        m.on_connected();
        let list = Call::NodeList { project_id: 1 };
        m.on_response(&list, Ok(json!(nodes)));
    });
    draw(cx);
    sent(&wb, cx);
    assert_eq!(
        wb.read_with(cx, |t, _| t.about_edit.as_ref().map(AboutEdit::win)),
        Some(3)
    );
    (wb, cx)
}

#[gpui::test]
fn a_description_is_saved_when_its_branch_became_a_chat_meanwhile(cx: &mut TestAppContext) {
    let (wb, cx) = branch_described_while_away(cx);
    tell(&wb, cx, cut(3, false, 1));
    tell(&wb, cx, cleared(1));
    cx.simulate_keystrokes("enter");
    let all = descriptions(&sent(&wb, cx));
    let [(3, text)] = all.as_slice() else {
        panic!("{all:?}")
    };
    assert!(text.contains("about the branch"), "{text}");
}

#[gpui::test]
fn a_description_typed_on_a_branch_is_not_sent(cx: &mut TestAppContext) {
    let (wb, cx) = branch_described_while_away(cx);
    cx.simulate_keystrokes("enter");
    assert!(wb.read_with(cx, |t, _| t.about_edit.is_none()));
    assert_eq!(descriptions(&sent(&wb, cx)), []);
}

#[gpui::test]
fn a_description_in_the_text_box_is_back_there_and_not_saved(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    select(&wb, cx, 2);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| l.model.arm_description());
    });
    draw(cx);
    cx.simulate_input("half a sent");
    let all = left(&wb, cx);
    assert_eq!(all.len(), 1, "{all:?}");

    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    finds(&wb, cx, all);
    draw(cx);
    assert_eq!(sent(&wb, cx), vec![]);
    assert_eq!(box_text(&wb, cx), "half a sent");
    let armed = |t: &Workbench| t.live_ref().unwrap().model.desc_armed;
    assert_eq!(wb.read_with(cx, |t, _| armed(t)), Some(1));
    assert_eq!(left(&wb, cx).len(), 1);
}

#[gpui::test]
fn a_text_that_was_sent_just_before_the_end_is_not_back_in_the_box(cx: &mut TestAppContext) {
    for (typed, back) in [("go on", ""), ("go o", ""), ("stop", "stop")] {
        let (wb, cx) = app(cx, chat(NodeStatus::Done));
        select(&wb, cx, 2);
        cx.simulate_keystrokes("enter");
        cx.simulate_input(typed);
        let all = left(&wb, cx);
        let mut nodes = chat(NodeStatus::Done);
        nodes.push(said(4, Some(2), Role::User, "go on"));
        let (wb, cx) = app(cx, nodes);
        finds(&wb, cx, all);
        select(&wb, cx, 4);
        assert_eq!(box_text(&wb, cx), back, "{typed}");
    }
}

#[gpui::test]
fn a_text_whose_message_comes_after_all_leaves_the_box(cx: &mut TestAppContext) {
    let send = Call::TurnSend {
        node_id: 2,
        prompt: "go on".into(),
        options: TurnOptions::default(),
        attachments: vec![],
        goes_on: true,
    };
    for (what, more, stays) in [
        (went_out(send.clone()), "", ""),
        (draft("go on"), "", ""),
        (went_out(send), " and more", "go on and more"),
    ] {
        let (wb, cx) = app(cx, chat(NodeStatus::Done));
        select(&wb, cx, 2);
        finds(&wb, cx, vec![at(2, what)]);
        assert_eq!(box_text(&wb, cx), "go on");
        cx.simulate_keystrokes("enter");
        cx.simulate_input(more);
        let mut arrived = said(4, Some(2), Role::User, "go on");
        arrived.content.send_id = Some(77);
        wb.update_in(cx, |t, w, cx| {
            let made = Event::NodeCreated { node: arrived };
            t.with_live(w, cx, |l| l.model.apply(made));
        });
        draw(cx);
        assert_eq!(box_text(&wb, cx), stays);
    }
}

#[gpui::test]
fn a_description_comes_back_in_the_box_of_its_own_chat(cx: &mut TestAppContext) {
    let two = || {
        let mut nodes = chat(NodeStatus::Done);
        nodes.push(said(4, None, Role::User, "another chat"));
        nodes.push(said(5, Some(4), Role::Assistant, "ok"));
        nodes
    };
    let (wb, cx) = app(cx, two());
    let half = What::AboutInBox {
        text: "half a sent".into(),
    };
    select(&wb, cx, 5);
    assert_eq!(wb.read_with(cx, |t, _| t.composer_win), Some(4));
    finds(&wb, cx, vec![at(1, half)]);
    let at_1 = wb.read_with(cx, |t, _| t.composer_win);
    assert_eq!((at_1, box_text(&wb, cx)), (Some(1), "half a sent".into()));
    assert_eq!(draft_of(&wb, cx, 4), None);
    cx.simulate_input("ence");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    assert!(
        matches!(&calls[..], [Call::ChatUpdate { node_id: 1, description: Some(d), .. }] if d == "half a sentence"),
        "{calls:?}"
    );
}

#[gpui::test]
fn a_saved_name_the_daemon_does_not_have_is_sent_by_the_next_app(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    renames(&wb, cx, 3, "a branch");
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.on_disconnected("gone");
    });
    cx.simulate_keystrokes("enter");
    let all = left(&wb, cx);
    assert_eq!(all.len(), 2, "the name, and that the tab shows it: {all:?}");

    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    finds(&wb, cx, all.clone());
    assert_eq!(titles(&sent(&wb, cx)), ["a branch"]);

    let mut nodes = chat(NodeStatus::Done);
    nodes[2].content.title = Some("theirs".into());
    nodes[2].content.title_by = Some(clerse_protocol::Author::Owner);
    let (wb, cx) = app(cx, nodes);
    finds(&wb, cx, all);
    assert_eq!(titles(&sent(&wb, cx)), Vec::<String>::new());
}

#[gpui::test]
fn half_a_step_waits_for_its_workspace(cx: &mut TestAppContext) {
    let item = clerse_protocol::ViewItem {
        kind: clerse_protocol::ViewKind::List,
        title: "a list".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(String::new()),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let answers = |cx: &mut VisualTestContext, project_id: i64, nodes, views: serde_json::Value| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let m = &mut l.model;
                m.on_response(&Call::NodeList { project_id }, Ok(json!(nodes)));
                m.on_response(&Call::ViewList { project_id }, Ok(views));
                l.dirty = true;
            });
        });
        draw(cx);
        draw(cx);
    };
    let open = |cx: &mut VisualTestContext, id: i64| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.open_project(id);
                l.dirty = true;
            });
        });
        draw(cx);
    };
    let list = a_view(4, item);
    answers(cx, 1, chat(NodeStatus::Done), json!([list]));
    wb.update_in(cx, |t, w, cx| {
        let list = t.windows[&crate::viewer::view_win(4)].clone();
        assert!(list.update(cx, |l, cx| l.step_again("half a st", w, cx)));
        let mut other = t.live_ref().unwrap().model.projects[0].clone();
        other.id = 2;
        t.live_mut().unwrap().model.projects.push(other);
    });
    open(cx, 2);
    let mut other = said(9, None, Role::User, "elsewhere");
    other.project_id = 2;
    answers(cx, 2, vec![other], json!([]));
    let kept = left(&wb, cx);
    assert!(
        matches!(&kept[..], [Unsent { what: What::Step { text, .. }, project: Some(p), .. }]
            if text == "half a st" && p.id == 1),
        "{kept:?}"
    );
    open(cx, 1);
    answers(cx, 1, chat(NodeStatus::Done), json!([list]));
    let typed = wb.read_with(cx, |t, cx| {
        let w = t.windows.get(&crate::viewer::view_win(4))?;
        w.read(cx).step_typed(cx)
    });
    assert_eq!(typed.as_deref(), Some("half a st"));
    assert_eq!(left(&wb, cx).len(), 1);
}

pub(super) fn opens(wb: &Entity<Workbench>, cx: &mut VisualTestContext, project_id: i64) {
    let mut there = said(9, None, Role::User, "elsewhere");
    there.project_id = 2;
    let nodes = if project_id == 2 { vec![there] } else { vec![] };
    opens_with(wb, cx, project_id, nodes);
}

pub(super) fn opens_with(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    project_id: i64,
    nodes: Vec<clerse_protocol::Node>,
) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let m = &mut l.model;
            if m.projects.len() == 1 {
                let mut other = m.projects[0].clone();
                (other.id, other.path) = (2, "/other".into());
                m.projects.push(other);
            }
            m.open_project(project_id);
            l.dirty = true;
        });
    });
    draw(cx);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model
                .on_response(&Call::NodeList { project_id }, Ok(json!(nodes)));
            l.dirty = true;
        });
    });
    draw(cx);
    draw(cx);
}

#[gpui::test]
fn words_for_a_new_chat_stay_in_its_workspace(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, vec![]);
    click_on(cx, "rail-New");
    click_on(cx, "add-row-0");
    let calls = sent(&wb, cx);
    let [made @ Call::BranchCreate { project_id: 1, .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    cx.simulate_input("for the first");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("and more");
    opens(&wb, cx, 2);
    select(&wb, cx, 9);
    let kept = left(&wb, cx);
    let of = |u: &Unsent| (u.project.map(|p| p.id), u.node.map(|n| n.id));
    assert_eq!(
        kept.iter().map(of).collect::<Vec<_>>(),
        [(Some(1), None); 2]
    );

    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let no = clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::Internal, "no");
            let next = l.model.on_response(made, Err(no));
            l.send_all(next);
        });
    });
    draw(cx);
    assert_eq!(box_text(&wb, cx), "");
    let (says, first) = wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        (m.status.clone(), m.projects[0].name.clone())
    });
    let place = format!("back in workspace {first}, not sent");
    assert!(says.contains(&place), "{says}");
    let kept = left(&wb, cx);
    assert_eq!(kept.iter().map(of).collect::<Vec<_>>(), [(Some(1), None)]);
    opens(&wb, cx, 1);
    assert_eq!(box_text(&wb, cx), "for the first\n\nand more");
}

fn first_message_goes_out(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Call {
    cx.simulate_keystrokes("enter");
    cx.simulate_input("first");
    cx.simulate_keystrokes("enter");
    let mut calls = sent(wb, cx);
    cx.simulate_input("abc");
    cx.simulate_keystrokes("up");
    assert_eq!(box_text(wb, cx), "first");
    calls.pop().expect("a call")
}

#[gpui::test]
fn what_is_typed_in_a_new_chat_is_there_when_the_chat_is(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, vec![]);
    let made = first_message_goes_out(&wb, cx);
    super::held::answer(&wb, cx, &made, Ok(json!(node(1, None, Role::User))));
    assert_eq!(wb.read_with(cx, |t, _| t.composer_win), Some(1));
    assert_eq!(box_text(&wb, cx), "abc");
}

#[gpui::test]
fn what_is_typed_in_a_new_chat_stays_in_its_workspace(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, vec![]);
    first_message_goes_out(&wb, cx);
    opens(&wb, cx, 2);
    assert_eq!(box_text(&wb, cx), "");
    opens(&wb, cx, 1);
    assert_eq!(box_text(&wb, cx), "abc");
}

#[gpui::test]
fn files_picked_for_a_new_chat_go_to_it_wherever_the_box_is(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, "one").unwrap();
    let comes = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, to| {
        wb.update_in(cx, |t, w, cx| {
            let to = t.files_come(to);
            t.attach_for(to, std::slice::from_ref(&path), false, w, cx);
        });
        draw(cx);
        draw(cx);
    };
    let files = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let files = &t.live_ref().unwrap().model.attachments;
            files.iter().map(|f| f.name.clone()).collect::<Vec<_>>()
        })
    };
    for other in [3, 2] {
        let (wb, cx) = app(cx, vec![]);
        cx.simulate_keystrokes("enter");
        cx.simulate_input("with a file");
        let to = wb.update(cx, |t, _| t.files_asked());
        if other == 3 {
            open_workspace(&wb, cx, 2, &[]);
        } else {
            opens(&wb, cx, 2);
            select(&wb, cx, 9);
        }
        comes(&wb, cx, to);
        assert_eq!(files(&wb, cx), [""; 0]);
        let all = left(&wb, cx);
        let whole = |u: &Unsent| match &u.what {
            What::Draft { message, .. } => {
                message.text == "with a file" && message.files.len() == 1
            }
            _ => false,
        };
        let of = |u: &&Unsent| u.project.map(|p| p.id) == Some(1) && whole(u);
        assert_eq!(all.iter().filter(of).count(), 1, "{all:?}");
        opens(&wb, cx, 1);
        assert_eq!(files(&wb, cx), ["a.txt"]);
        assert_eq!(box_text(&wb, cx), "with a file");
    }
    let (wb, cx) = app(cx, vec![]);
    cx.simulate_keystrokes("enter");
    let to = wb.update(cx, |t, _| t.files_asked());
    let mut nodes = chat(NodeStatus::Done);
    nodes.truncate(2);
    nodes.push(said(4, None, Role::User, "another"));
    nodes.push(said(5, Some(4), Role::Assistant, "an answer"));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let list = Call::NodeList { project_id: 1 };
            l.model.on_response(&list, Ok(json!(nodes)));
            l.model.select(Some(2));
            l.dirty = true;
        });
    });
    draw(cx);
    select(&wb, cx, 5);
    comes(&wb, cx, to);
    assert_eq!(files(&wb, cx), [""; 0]);
    select(&wb, cx, 2);
    assert_eq!(files(&wb, cx), ["a.txt"]);
}

#[gpui::test]
fn a_refused_first_message_says_which_workspace_has_it(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, vec![]);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("the first");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    let [made @ Call::BranchCreate { project_id: 1, .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    opens(&wb, cx, 2);
    select(&wb, cx, 9);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let no = clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::Internal, "no");
            let next = l.model.on_response(made, Err(no));
            l.send_all(next);
        });
    });
    draw(cx);
    assert_eq!(box_text(&wb, cx), "");
    let (says, first) = wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        (m.status.clone(), m.projects[0].name.clone())
    });
    let place = format!("back in workspace {first}, not sent");
    assert!(says.contains(&place), "{says}");
    opens(&wb, cx, 1);
    assert_eq!(box_text(&wb, cx), "the first");
}

#[gpui::test]
fn a_queue_is_back_when_only_its_words_were_sent(cx: &mut TestAppContext) {
    let sent_as = |branch: bool, file: Option<&str>| {
        let mut n = said(4, Some(2), Role::User, "queued");
        if branch {
            n = heads_branch(n);
        }
        let refs = file.map(|name| {
            json!([
                {"id": 1, "kind": "file", "name": name, "size": 6},
                {"id": 2, "kind": "note", "name": "Plan changes from a side question", "size": 9},
            ])
        });
        n.content.attachments = serde_json::from_value(refs.unwrap_or(json!([]))).unwrap();
        n
    };
    for (node, back) in [
        (sent_as(true, Some("notes.txt")), true),
        (sent_as(false, Some("other.txt")), true),
        (sent_as(false, None), true),
        (sent_as(false, Some("notes.txt")), false),
    ] {
        let mut nodes = chat(NodeStatus::Done);
        nodes.push(node);
        let (wb, cx) = app(cx, nodes);
        let mut queue = waits("queued", false);
        if let What::Held { messages, .. } = &mut queue {
            messages[0].files.push(file());
        }
        finds(&wb, cx, vec![at(1, queue)]);
        let kept = left(&wb, cx);
        assert_eq!(kept.len(), usize::from(back), "{kept:?}");
        if back {
            assert!(
                matches!(&kept[0].what, What::Draft { message, .. }
                    if message.text == "queued" && message.files == [file()]),
                "{kept:?}"
            );
        }
    }
}

#[gpui::test]
fn a_file_on_its_way_stays_when_the_old_draft_turns_out_sent(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "one").unwrap();
    let mut nodes = chat(NodeStatus::Done);
    nodes.truncate(2);
    let (wb, cx) = app(cx, nodes);
    finds(&wb, cx, vec![at(1, draft("already sent"))]);
    assert_eq!(box_text(&wb, cx), "already sent");
    let node = said(4, Some(2), Role::User, "already sent");
    wb.update_in(cx, |t, w, cx| {
        t.attach_paths(&[file], false, w, cx);
        t.hear(
            w,
            cx,
            [Incoming::msg(ServerMsg::event(Event::NodeCreated { node }))],
        );
    });
    cx.update(|w, _| w.refresh());
    assert_eq!(box_text(&wb, cx), "");
    draw(cx);
    let files = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.attachments.len());
    assert_eq!(files, 1);
}

#[gpui::test]
fn a_name_on_its_way_is_sent_by_the_next_app(cx: &mut TestAppContext) {
    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    let ((conn, _said), _daemon) = crate::app::client::pair();
    wb.update(cx, |t, _| t.live_mut().unwrap().conn = Some(conn));
    for name in ["first", "second"] {
        renames(&wb, cx, 3, name);
        cx.simulate_keystrokes("enter");
    }
    let all = left(&wb, cx);

    let (wb, cx) = app(cx, chat(NodeStatus::Done));
    finds(&wb, cx, all.clone());
    assert_eq!(titles(&sent(&wb, cx)), ["second"]);

    let named = |name: &str| {
        let mut nodes = chat(NodeStatus::Done);
        nodes[2].content.title = Some(name.into());
        nodes[2].content.title_by = Some(clerse_protocol::Author::Owner);
        nodes
    };
    let (wb, cx) = app(cx, named("first"));
    finds(&wb, cx, all.clone());
    assert_eq!(titles(&sent(&wb, cx)), ["second"]);

    let (wb, cx) = app(cx, named("theirs"));
    finds(&wb, cx, all);
    assert_eq!(titles(&sent(&wb, cx)), Vec::<String>::new());
}
