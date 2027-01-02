use super::side::{agent, open_answered, open_list, settle};
use super::*;
use crate::app::switcher;
use crate::state::side_windows::{SideKey, SideKind};
use clerse_model::test_support::shell;
use clerse_protocol::{Agent, AgentStatus, Node, NodeStatus, ShellStatus, Writer, WrittenBy};
use clerse_theme::components::SectionState;

const CHAT: SideKey = SideKey {
    kind: SideKind::Agents,
    owner: 1,
};
const LONG: &str = "Read every licence of every package below node_modules, name the ones that ask \
                    for a notice, and write that notice for the release";

fn helper(id: i64, name: &str) -> Agent {
    Agent {
        account_id: Some(1),
        child_node_id: Some(id * 10),
        ..agent(id, 2, name)
    }
}

fn over(a: Agent) -> Agent {
    Agent {
        status: AgentStatus::Done,
        ended_at: Some(a.started_at + 1_000),
        ..a
    }
}

fn silent(a: Agent) -> Agent {
    Agent {
        quiet_since: Some(a.started_at),
        ..a
    }
}

fn open_with<'a>(
    agents: &[Agent],
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    open_answered(Call::AgentList { node_id: 1 }, json!(agents), cx)
}

fn tell(wb: &Entity<Workbench>, cx: &mut VisualTestContext, ev: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(ev)));
    cx.executor().advance_clock(motion::TOOL_FOLD.dur() * 2);
    settle(wb, cx);
}

fn tell_agent(wb: &Entity<Workbench>, cx: &mut VisualTestContext, agent: Agent) {
    tell(wb, cx, Event::AgentUpdated { agent });
}

fn tell_activity(wb: &Entity<Workbench>, cx: &mut VisualTestContext, since: Option<i64>) {
    let activity = Event::ProjectActivity {
        project_id: 1,
        running_since: since,
    };
    tell(wb, cx, activity);
}

fn reply(id: i64, parent: i64, status: NodeStatus) -> Node {
    let mut n = node(id, Some(parent), Role::Assistant);
    n.status = status;
    n
}

#[derive(Debug, PartialEq)]
struct Told {
    chip: String,
    turns: bool,
    menu: (String, SectionState),
    pill: Option<String>,
    bar: Option<String>,
}

fn in_the_hub(cx: &mut VisualTestContext) -> Option<String> {
    let says = ["0 helpers work", "1 helper works", "2 helpers work"];
    let mut says = says.map(str::to_owned).into_iter();
    says.find(|w| drawn(cx, &format!("canvas-works: {w}")))
}

fn told(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Told {
    let (chip, menu, pill) = wb.read_with(cx, |t, _| {
        let win = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let row = switcher::rows(&t.scene).remove(0);
        let m = &t.live_ref().unwrap().model;
        let hub = crate::hub::live::scene(&m.menu_live(1_000), &m.menu);
        let mut rows = (hub.screen.unwrap().main.table.groups.into_iter()).flat_map(|g| g.rows);
        let pill = rows.find(|r| r.id == 1).unwrap().status;
        let chip = win.side.chips.first().cloned();
        (
            chip.expect("it has helpers"),
            (row.word, row.state),
            pill.map(|p| p.1),
        )
    });
    let key = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.update_in(cx, |t, w, cx| t.model_key("tab", false, w, cx));
        opened(cx);
    };
    key(wb, cx);
    let bar = in_the_hub(cx);
    key(wb, cx);
    Told {
        chip: chip.text,
        turns: chip.running,
        menu,
        pill,
        bar,
    }
}

fn works(says: &str) -> Told {
    Told {
        chip: says.into(),
        turns: true,
        menu: (says.into(), SectionState::Working),
        pill: Some(says.into()),
        bar: Some(says.into()),
    }
}

#[gpui::test]
fn helpers_that_work_after_the_reply_are_told_in_the_chat_the_menu_and_the_hub(
    cx: &mut TestAppContext,
) {
    let (docs, tests) = (helper(10, "Docs"), helper(11, "Tests"));
    let (wb, cx) = open_with(&[docs.clone(), tests.clone()], cx);
    assert_eq!(told(&wb, cx), works("2 helpers work"));
    tell_agent(&wb, cx, over(docs));
    assert_eq!(told(&wb, cx), works("1 helper works"));
    tell_agent(&wb, cx, over(tests));
    tell_activity(&wb, cx, None);
    let done = Told {
        chip: "2 done".into(),
        turns: false,
        menu: ("done".into(), SectionState::Done),
        pill: None,
        bar: None,
    };
    assert_eq!(told(&wb, cx), done);
}

#[gpui::test]
fn while_a_reply_runs_the_chat_says_that_and_not_its_helpers(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(&[helper(10, "Docs"), helper(11, "Tests")], cx);
    let mut node = reply(2, 1, NodeStatus::Streaming);
    tell_activity(&wb, cx, Some(0));
    tell(&wb, cx, Event::NodeUpdated { node: node.clone() });
    let runs = Told {
        chip: "2 agents".into(),
        turns: true,
        menu: ("working".into(), SectionState::Working),
        pill: Some("running 0:01".into()),
        bar: None,
    };
    assert_eq!(told(&wb, cx), runs);
    node.status = NodeStatus::Done;
    tell(&wb, cx, Event::NodeUpdated { node });
    assert_eq!(told(&wb, cx), works("2 helpers work"));
}

#[gpui::test]
fn the_same_is_told_after_a_reconnect(cx: &mut TestAppContext) {
    let docs = helper(10, "Docs");
    let (wb, cx) = open_with(&[docs.clone(), silent(helper(11, "Tests"))], cx);
    let before = told(&wb, cx);
    assert_eq!(before, works("2 helpers work"));
    let nodes = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.nodes.clone());
    let back = |list: &[Agent], cx: &mut VisualTestContext| {
        wb.update(cx, |t, _| {
            t.live_mut().unwrap().model.on_disconnected("gone");
        });
        settle(&wb, cx);
        super::reconnect::back(&wb, cx, &[]);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            for (call, answer) in [
                (Call::NodeList { project_id: 1 }, json!(nodes)),
                (Call::AgentList { node_id: 1 }, json!(list)),
            ] {
                l.model.on_response(&call, Ok(answer));
            }
            l.dirty = true;
        });
        settle(&wb, cx);
    };
    back(&[docs.clone(), silent(helper(11, "Tests"))], cx);
    assert_eq!(told(&wb, cx), before);
    assert!(drawn(
        cx,
        "silent: Helper Tests \u{b7} no sign for 20 minutes"
    ));
    back(&[docs, over(helper(11, "Tests"))], cx);
    assert_eq!(
        told(&wb, cx),
        works("1 helper works"),
        "one ended meanwhile"
    );
}

#[gpui::test]
fn each_helper_in_the_list_has_a_stop_that_leaves_the_others(cx: &mut TestAppContext) {
    let (docs, tests) = (helper(10, "Docs"), helper(11, "Tests"));
    let own = Agent {
        child_node_id: Some(120),
        ..agent(12, 2, "Claude's own")
    };
    let (wb, cx) = open_with(&[docs.clone(), tests, own, over(helper(13, "Ended"))], cx);
    open_list(&wb, cx, CHAT);
    let stops = |cx: &mut VisualTestContext| {
        [
            "side-stop-10",
            "side-stop-11",
            "side-stop-12",
            "side-stop-13",
        ]
        .map(|s| cx.debug_bounds(s).is_some())
    };
    assert_eq!(stops(cx), [true, true, false, false]);
    sent(&wb, cx);
    click_on(cx, "side-stop-10");
    assert_eq!(sent(&wb, cx), [Call::TurnCancel { node_id: Some(100) }]);
    let stopped = Agent {
        status: AgentStatus::Stopped,
        ..over(docs)
    };
    tell_agent(&wb, cx, stopped);
    assert_eq!(stops(cx), [false, true, false, false]);
}

#[gpui::test]
fn a_helper_of_a_reply_that_was_sent_again_still_has_its_stop(cx: &mut TestAppContext) {
    let docs = Agent {
        parent_node_id: 6,
        ..helper(10, "Docs")
    };
    let (wb, cx) = open_with(std::slice::from_ref(&docs), cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let mut first = node(5, Some(2), Role::User);
        first.content.replaced = true;
        let mut again = node(7, Some(2), Role::User);
        again.content.resend_of = Some(5);
        l.model.nodes.extend([
            first,
            node(6, Some(5), Role::Assistant),
            again,
            node(8, Some(7), Role::Assistant),
        ]);
        l.dirty = true;
    });
    settle(&wb, cx);
    assert_eq!(told(&wb, cx), works("1 helper works"));
    tell_agent(&wb, cx, silent(docs));
    assert!(drawn(
        cx,
        "silent: Helper Docs \u{b7} no sign for 20 minutes"
    ));
    open_list(&wb, cx, CHAT);
    sent(&wb, cx);
    click_on(cx, "side-stop-10");
    assert_eq!(sent(&wb, cx), [Call::TurnCancel { node_id: Some(100) }]);
}

fn drawn(cx: &mut VisualTestContext, words: &str) -> bool {
    cx.debug_bounds(sel(words.to_owned())).is_some()
}

#[gpui::test]
fn a_silent_helper_says_so_with_a_stop_until_it_gives_a_sign(cx: &mut TestAppContext) {
    let docs = helper(10, "Docs");
    let (wb, cx) = open_with(&[docs.clone(), helper(11, "Tests")], cx);
    let line = "silent: Helper Docs \u{b7} no sign for 20 minutes";
    let of_it = |cx: &mut VisualTestContext| {
        let now = wb.read_with(cx, |t, _| {
            let list = &t.live_ref().unwrap().sides[&CHAT];
            list.iter().map(|e| e.now.clone()).collect::<Vec<_>>()
        });
        (drawn(cx, line), now, told(&wb, cx).turns)
    };
    let (tool, none) = ("Read a.txt".to_owned(), "No sign for 20 minutes".to_owned());
    let works = (false, vec![tool.clone(), tool.clone()], true);
    assert_eq!(of_it(cx), works);
    tell_agent(&wb, cx, silent(docs.clone()));
    assert_eq!(of_it(cx), (true, vec![none.clone(), tool], true));
    sent(&wb, cx);
    click_on(cx, "silent-stop-agent-10");
    assert_eq!(sent(&wb, cx), [Call::TurnCancel { node_id: Some(100) }]);
    tell_agent(&wb, cx, silent(helper(11, "Tests")));
    assert_eq!(of_it(cx), (true, vec![none.clone(), none], false), "all");
    tell_agent(&wb, cx, docs.clone());
    tell_agent(&wb, cx, helper(11, "Tests"));
    assert_eq!(of_it(cx), works, "a sign takes the line away");
    tell_agent(&wb, cx, silent(docs.clone()));
    tell_agent(&wb, cx, over(silent(docs)));
    assert!(!drawn(cx, line), "it is over");
}

#[gpui::test]
fn a_silent_command_says_so_with_a_stop_until_it_gives_a_sign(cx: &mut TestAppContext) {
    let runs = shell(3, ShellStatus::Running);
    let (wb, cx) = super::shells::open_with(vec![runs.clone()], cx);
    let line = "silent: npm run s3 \u{b7} no sign for 20 minutes";
    assert!(!drawn(cx, line));
    let silent = clerse_protocol::Shell {
        quiet_since: Some(1_000),
        ..runs.clone()
    };
    tell(&wb, cx, Event::ShellUpdated { shell: silent });
    assert!(drawn(cx, line));
    sent(&wb, cx);
    click_on(cx, "silent-stop-shell-3");
    assert_eq!(sent(&wb, cx), [Call::ShellStop { shell_id: 3 }]);
    tell(&wb, cx, Event::ShellUpdated { shell: runs });
    assert!(!drawn(cx, line));
}

#[gpui::test]
fn a_very_long_name_leaves_the_stop_and_the_words_in_the_window(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(&[silent(helper(10, LONG)), silent(helper(11, "Docs"))], cx);
    let place = |cx: &mut VisualTestContext, what: &str| {
        let name = sel(what.to_owned());
        cx.debug_bounds(name).unwrap_or_else(|| panic!("{what}"))
    };
    let short = place(cx, "silent: Helper Docs \u{b7} no sign for 20 minutes");
    let long = place(
        cx,
        &format!("silent: Helper {LONG} \u{b7} no sign for 20 minutes"),
    );
    assert_eq!(
        (long.size.width, long.left()),
        (short.size.width, short.left())
    );
    assert!(long.size.height < px(24.), "one line");
    let stop = |id: i64, cx: &mut VisualTestContext| {
        place(cx, &format!("silent-stop-agent-{id}")).origin.x
    };
    assert_eq!(stop(10, cx), stop(11, cx));
    let text = place(cx, "body-1");
    assert!(long.left() > text.left() && long.right() < text.right());
    settle(&wb, cx);
}

#[gpui::test]
fn an_approval_of_a_helper_comes_up_after_the_reply_and_can_be_answered(cx: &mut TestAppContext) {
    let docs = silent(helper(10, "Docs"));
    let (wb, cx) = open_with(&[docs, helper(11, "Tests")], cx);
    let ask = PermissionRequest {
        agent_id: Some(10),
        ..permission("p1", 1)
    };
    tell(&wb, cx, Event::ControlRequest(ask));
    let asks = Told {
        chip: "1 needs permission".into(),
        turns: true,
        menu: ("waiting on you".into(), SectionState::Waiting),
        pill: Some("waiting 0 s".into()),
        bar: None,
    };
    assert_eq!(told(&wb, cx), asks);
    assert!(!drawn(
        cx,
        "silent: Helper Docs \u{b7} no sign for 20 minutes"
    ));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    draw(cx);
    sent(&wb, cx);
    cx.simulate_keystrokes("y");
    assert_eq!(
        responses(&sent(&wb, cx)),
        [("p1".to_string(), Decision::Allow)]
    );
    resolved(&wb, cx, "p1", true);
    settle(&wb, cx);
    assert_eq!(told(&wb, cx), works("2 helpers work"));
}

fn note(text: &str, shell_id: Option<i64>) -> [Node; 2] {
    let mut n = node(5, Some(2), Role::User);
    n.content.text = text.into();
    n.content.shell_id = shell_id;
    n.content.written_by = Some(WrittenBy {
        writer: Writer::Clerse,
        chat: None,
        reply: None,
    });
    let mut r = reply(6, 5, NodeStatus::Done);
    r.content.text = "The docs are written.".into();
    [n, r]
}

fn word_above(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    [n, r]: [Node; 2],
    words: &str,
) -> bool {
    for node in [n, r] {
        tell(wb, cx, Event::NodeCreated { node });
    }
    drawn(cx, &format!("note: {words}"))
}

#[gpui::test]
fn a_reply_that_the_end_of_a_helper_started_has_its_word(cx: &mut TestAppContext) {
    let docs = over(helper(10, "Docs"));
    let (wb, cx) = open_with(&[docs, over(helper(11, LONG))], cx);
    let call = "Call agent_result for its answer.";
    let cut: String = LONG.chars().take(40).collect();
    for (note_of, words) in [
        (
            format!("Agent 10 (\"Docs\") is done. {call}"),
            "Helper Docs is done".to_owned(),
        ),
        (
            format!("Agent 10 (\"Docs\") has failed. {call}"),
            "Helper Docs has failed".into(),
        ),
        (
            format!("Agent 10 (\"Docs\") was stopped. {call}"),
            "Helper Docs was stopped".into(),
        ),
        (
            "Agent 10 (\"Docs\") still runs and has given no sign for at least 15 minutes. \
             Call agent_result to see what it does."
                .into(),
            "Helper Docs has given no sign".into(),
        ),
        (
            format!("Agent 11 (\"{cut}\") is done. {call}"),
            format!("Helper {LONG} is done"),
        ),
        (
            format!("Agent 99 (\"Gone\") is done. {call}"),
            "Helper Gone is done".into(),
        ),
        ("Something new.".into(), "A note from Clerse".into()),
    ] {
        assert!(word_above(&wb, cx, note(&note_of, None), &words), "{words}");
        assert!(!drawn(cx, &format!("note: {note_of}")));
    }
}

#[gpui::test]
fn a_click_on_the_word_picks_the_reply_and_never_the_note(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(&[over(helper(10, "Docs"))], cx);
    let [n, r] = note("Agent 10 (\"Docs\") is done.", None);
    let click = |cx: &mut VisualTestContext| {
        let word = cx.debug_bounds("note: Helper Docs is done");
        cx.simulate_click(word.expect("the word").center(), Modifiers::default());
        settle(&wb, cx);
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected)
    };
    tell(&wb, cx, Event::NodeCreated { node: n });
    assert_eq!(click(cx), Some(2), "no reply below it yet");
    tell(&wb, cx, Event::NodeCreated { node: r });
    assert_eq!(click(cx), Some(6));
}

#[gpui::test]
fn a_reply_that_the_end_of_a_command_started_keeps_its_one_line(cx: &mut TestAppContext) {
    let ended = clerse_protocol::Shell {
        told: true,
        ..shell(3, ShellStatus::Done)
    };
    let (wb, cx) = super::shells::open_with(vec![ended], cx);
    let said = "[Written by Clerse, not by the user: a command has ended.]";
    assert!(!word_above(
        &wb,
        cx,
        note(said, Some(3)),
        "A note from Clerse"
    ));
    let lines = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!("a thread")
        };
        let ended = items.iter().filter_map(|it| match it {
            Item::ShellEnded { text, told, .. } => Some((text.clone(), *told)),
            _ => None,
        });
        ended.collect::<Vec<_>>()
    });
    assert_eq!(lines, [("npm run s3 finished, exit 0".to_owned(), true)]);
}

#[gpui::test]
fn a_reply_to_the_user_or_to_another_chat_has_no_word(cx: &mut TestAppContext) {
    let (wb, cx) = open_with(&[over(helper(10, "Docs"))], cx);
    let text = "Agent 10 (\"Docs\") is done. Call agent_result for its answer.";
    for by in [
        None,
        Some(WrittenBy {
            writer: Writer::Chat,
            chat: Some(7),
            reply: None,
        }),
    ] {
        let [mut n, r] = note(text, None);
        n.content.written_by = by;
        assert!(
            !word_above(&wb, cx, [n, r], "Helper Docs is done"),
            "{by:?}"
        );
    }
}

#[gpui::test]
fn the_stop_says_which_helpers_it_ends(cx: &mut TestAppContext) {
    let own = agent(12, 2, "Claude's own");
    let (docs, tests) = (helper(10, "Docs"), helper(11, "Tests"));
    let (wb, cx) = open_with(&[docs.clone(), tests.clone(), over(own.clone())], cx);
    let says = |tip: &str, cx: &mut VisualTestContext| {
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        draw(cx);
        let at = cx.debug_bounds("composer-stop").expect("the stop").center();
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        draw(cx);
        drawn(cx, &format!("text-tip: {tip}"))
    };
    assert!(says("Stop 2 helpers", cx));
    tell_agent(&wb, cx, over(docs));
    assert!(says("Stop 1 helper", cx));
    tell_agent(&wb, cx, own);
    assert!(says("Stop 1 helper and 1 agent", cx));
    let node = reply(2, 1, NodeStatus::Streaming);
    tell(&wb, cx, Event::NodeUpdated { node });
    assert!(says("Stop, also ends 1 helper and 1 agent", cx));
    tell_agent(&wb, cx, over(tests));
    assert!(says("Stop, also ends 1 agent", cx));
}
