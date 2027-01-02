use super::held::answer;
use super::unsent::{finds, left};
use super::*;
use clerse_protocol::{CanvasLayout, Node};
use clerse_theme::components::AttemptsHit;
use std::path::Path;

const ON_THE_BRANCH: Shown = (Some((1, 2)), Some(6));
const ON_ITS_OWN_LINE: Shown = (Some((0, 2)), Some(4));

type Shown = (Option<(usize, usize)>, Option<NodeId>);
type App<'a> = (Entity<Workbench>, &'a mut VisualTestContext);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Forks {
    TheFirstMessage,
    TheSecondMessage,
}

fn chat(from: NodeId, project_id: i64, forks: Forks) -> Vec<Node> {
    let (parent, branch_of) = match forks {
        Forks::TheFirstMessage => (None, 1),
        Forks::TheSecondMessage => (Some(2), 3),
    };
    let mut branch = heads_branch(said(5, parent, Role::User, "Try a table"));
    branch.content.branch_of = Some(branch_of);
    branch.content.docked = true;
    let nodes = [
        said(1, None, Role::User, "Make the timeout configurable"),
        said(2, Some(1), Role::Assistant, "A clamped field"),
        said(3, Some(2), Role::User, "Deny when the timer fires"),
        said(4, Some(3), Role::Assistant, "Done"),
        branch,
        said(6, Some(5), Role::Assistant, "Bash 30 s"),
    ];
    let moved = nodes.map(|mut n| {
        n.content.branch_of = n.content.branch_of.map(|b| b + from);
        Node {
            id: n.id + from,
            project_id,
            parent_id: n.parent_id.map(|p| p + from),
            ..n
        }
    });
    moved.into()
}

fn read(wb: &Entity<Workbench>, cx: &mut VisualTestContext, project_id: i64, nodes: &[Node]) {
    answer(wb, cx, &Call::NodeList { project_id }, Ok(json!(nodes)));
}

fn canvas(wb: &Entity<Workbench>, cx: &mut VisualTestContext, project_id: i64) {
    let layout = CanvasLayout {
        selected: Some(1),
        ..CanvasLayout::default()
    };
    answer(wb, cx, &Call::CanvasGet { project_id }, Ok(json!(layout)));
}

fn start<'a>(prefs: &Path, cx: &'a mut TestAppContext) -> App<'a> {
    cx.update(crate::app::bind_keys);
    let mut m = Model::new("/tmp/a");
    m.load_prefs(prefs.into());
    m.on_connected();
    let projects =
        [(1, "a"), (2, "b")].map(|(id, name)| clerse_model::test_support::project(id, name));
    m.on_response(&Call::ProjectList {}, Ok(json!(projects)));
    m.open_project(1);
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    draw(cx);
    (wb, cx)
}

fn opened<'a>(prefs: &Path, nodes: &[Node], cx: &'a mut TestAppContext) -> App<'a> {
    let (wb, cx) = start(prefs, cx);
    read(&wb, cx, 1, nodes);
    canvas(&wb, cx, 1);
    (wb, cx)
}

fn step(t: &mut Workbench, chat: WinId, hit: AttemptsHit, cx: &mut gpui::Context<Workbench>) {
    let counters = &t.live_ref().unwrap().counters_of;
    let of_chat = counters.keys().find(|(win, _)| *win == chat);
    let (win, item) = *of_chat.expect("the chat has a counter");
    t.step_version(win, item, 0, hit, cx);
}

fn turn(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chat: WinId, hit: AttemptsHit) {
    wb.update(cx, |t, cx| step(t, chat, hit, cx));
    draw(cx);
}

fn shown(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chat: WinId) -> Shown {
    draw(cx);
    wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == chat);
        let Some(Body::Thread { items, .. }) = w.map(|w| &w.body) else {
            return (None, None);
        };
        let pill = items.iter().find_map(|i| match i {
            Item::User { attempts, .. } => attempts.first().map(|a| (a.index, a.count)),
            _ => None,
        });
        let l = t.live_ref().unwrap();
        let writes_to = l.daemon_window.get(&chat).map(|w| w.tip);
        (pill, writes_to)
    })
}

fn box_text(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string())
}

#[gpui::test]
fn a_chat_opens_again_on_the_line_it_showed_with_its_draft(cx: &mut TestAppContext) {
    for forks in [Forks::TheFirstMessage, Forks::TheSecondMessage] {
        for canvas_first in [false, true] {
            let case = format!("{forks:?}, the canvas came first: {canvas_first}");
            let dir = tempfile::tempdir().unwrap();
            let prefs = dir.path().join("ui-prefs.json");
            let nodes = chat(0, 1, forks);
            let typed = {
                let (wb, cx) = opened(&prefs, &nodes, cx);
                turn(&wb, cx, 1, AttemptsHit::Next);
                assert_eq!(shown(&wb, cx, 1), ON_THE_BRANCH, "{case}");
                wb.update(cx, |t, cx| {
                    t.click_window(1, None, cx);
                    (t.input).update(cx, |i, _| i.fill("for the branch".into()));
                });
                draw(cx);
                left(&wb, cx)
            };
            {
                let (wb, cx) = start(&prefs, cx);
                if canvas_first {
                    canvas(&wb, cx, 1);
                }
                read(&wb, cx, 1, &nodes);
                if !canvas_first {
                    canvas(&wb, cx, 1);
                }
                finds(&wb, cx, typed);
                assert_eq!(shown(&wb, cx, 1), ON_THE_BRANCH, "{case}");
                assert_eq!(box_text(&wb, cx), "for the branch", "{case}");
                turn(&wb, cx, 1, AttemptsHit::Prev);
            }
            let (wb, cx) = opened(&prefs, &nodes, cx);
            assert_eq!(shown(&wb, cx, 1), ON_ITS_OWN_LINE, "{case}, turned back");
        }
    }
}

#[gpui::test]
fn a_chat_shows_its_branch_after_a_look_at_another_workspace(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let nodes = chat(0, 1, Forks::TheSecondMessage);
    let (wb, cx) = opened(&dir.path().join("ui-prefs.json"), &nodes, cx);
    turn(&wb, cx, 1, AttemptsHit::Next);
    let go = |cx: &mut VisualTestContext, project, nodes: &[Node]| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let calls = l.model.open_project(project);
                l.send_all(calls);
            });
        });
        read(&wb, cx, project, nodes);
        canvas(&wb, cx, project);
    };
    go(cx, 2, &chat(20, 2, Forks::TheSecondMessage));
    assert_eq!(shown(&wb, cx, 21), (Some((0, 2)), Some(24)));
    go(cx, 1, &nodes);
    assert_eq!(shown(&wb, cx, 1), ON_THE_BRANCH);
}

#[gpui::test]
fn two_open_apps_keep_what_each_of_them_turned(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let prefs = dir.path().join("ui-prefs.json");
    let mut nodes = chat(0, 1, Forks::TheSecondMessage);
    nodes.extend(chat(20, 1, Forks::TheSecondMessage));
    let apps = [1, 21].map(|chat| (opened(&prefs, &nodes, cx).0, chat));
    for (wb, chat) in &apps {
        wb.update(cx, |t, cx| step(t, *chat, AttemptsHit::Next, cx));
    }
    let (wb, cx) = opened(&prefs, &nodes, cx);
    assert_eq!(shown(&wb, cx, 1), ON_THE_BRANCH);
    assert_eq!(shown(&wb, cx, 21), (Some((1, 2)), Some(26)));
}
