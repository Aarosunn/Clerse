use super::*;
use crate::app::client::updates::Told;
use crate::app::client::{Incoming, pair};
use crate::state::View;
use clerse_protocol::{EventMsg, Node, Outcome, Place, Response, ServerMsg};
use serde_json::Value;

struct There {
    n: u64,
    nodes: Vec<Node>,
    missed: Vec<(i64, Event)>,
    line: Option<Box<dyn std::any::Any>>,
}

impl There {
    fn with(daemon: &Daemon) -> There {
        let mut elsewhere = said(20, None, Role::User, "elsewhere");
        elsewhere.project_id = 2;
        let mut nodes = daemon.nodes();
        nodes.extend([branch(7, false), reply(8, 7), elsewhere]);
        There {
            n: 10,
            nodes,
            missed: vec![],
            line: None,
        }
    }

    fn at(&self) -> Place {
        let run = format!("{:0>32}", 1);
        serde_json::from_value(json!({"run": run, "n": self.n})).unwrap()
    }

    fn tells(&mut self, project: i64, event: Event) {
        self.n += 1;
        self.missed.push((project, event));
    }

    fn connects(&mut self, wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
        let ((mut conn, said), line) = pair();
        conn.told = Told {
            machine: None,
            at: Some(self.at()),
        };
        self.line = Some(Box::new((said, line)));
        wb.update_in(cx, |t, w, cx| t.with_live(w, cx, |l| l.connected(conn)));
        self.settles(wb, cx);
    }

    fn settles(&mut self, wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
        let mut asked = vec![];
        loop {
            let open = wb.read_with(cx, |t, _| {
                let conn = t.live_ref().unwrap().conn.as_ref().unwrap();
                let open = conn.unanswered().map(|(id, call)| (id, call.clone()));
                open.min_by_key(|(id, _)| *id)
            });
            let Some((id, call)) = open else {
                draw(cx);
                wb.update(cx, |t, _| t.live_mut().unwrap().outbox.clear());
                return asked;
            };
            let (outcome, events) = self.says(wb, cx, &call);
            let response = Response {
                id,
                again: false,
                outcome,
            };
            incoming(wb, cx, Incoming::msg(ServerMsg::Response(response)));
            for event in events {
                incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
            }
            asked.push(call);
            assert!(asked.len() < 300, "no end of requests: {asked:?}");
        }
    }

    fn says(
        &mut self,
        wb: &Entity<Workbench>,
        cx: &mut VisualTestContext,
        call: &Call,
    ) -> (Outcome, Vec<EventMsg>) {
        let answer = match call {
            Call::ProjectList {} => {
                let project =
                    |id| json!({"id": id, "path": format!("/{id}"), "name": "w", "created_at": 0});
                json!([project(1), project(2)])
            }
            Call::AccountList {} => on_model(wb, cx, |m| json!(m.accounts)),
            Call::NodeList { project_id } => {
                let its = self.nodes.iter().filter(|n| n.project_id == *project_id);
                json!(its.collect::<Vec<_>>())
            }
            Call::CanvasChats { project_id } => json!({"project_id": project_id, "chats": []}),
            Call::EventsResume {
                common, projects, ..
            } => return self.resumes(common.is_some(), projects),
            Call::CanvasGet { .. } | Call::SettingsGet { .. } => Value::Null,
            Call::CollectionList {}
            | Call::UsageLimits {}
            | Call::AllowRuleList {}
            | Call::ScheduleList {}
            | Call::FolderList {}
            | Call::AsideList { .. }
            | Call::ViewList { .. }
            | Call::RepoList { .. }
            | Call::WipeList {} => json!([]),
            _ => {
                let none = RpcError::new(ErrorCode::NotFound, "no such thing");
                return (Outcome::Error(none), vec![]);
            }
        };
        (Outcome::Result(answer), vec![])
    }

    fn resumes(
        &mut self,
        common: bool,
        projects: &[clerse_protocol::ReadUpTo],
    ) -> (Outcome, Vec<EventMsg>) {
        let asked = |p: i64| (common && p == 0) || projects.iter().any(|a| a.project_id == p);
        let told: Vec<_> = self.missed.extract_if(.., |(p, _)| asked(*p)).collect();
        let n = Some(self.n);
        let told = told
            .into_iter()
            .map(|(_, event)| EventMsg { n, ..event.into() });
        let told: Vec<_> = told.collect();
        let each = projects
            .iter()
            .map(|p| json!({"project_id": p.project_id, "is": "missed"}));
        let mut answer = json!({
            "at": self.at(), "missed": told.len(), "permissions": [],
            "projects": each.collect::<Vec<_>>(),
        });
        if common {
            answer["common"] = json!("missed");
        }
        (Outcome::Result(answer), told)
    }

    fn opens(&mut self, wb: &Entity<Workbench>, cx: &mut VisualTestContext, project: i64) {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.view = View::Canvas;
                let calls = l.model.open_project(project);
                l.send_all(calls);
            });
        });
        self.settles(wb, cx);
    }

    fn opens_the_hub(&mut self, wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.view = View::Menu;
                let calls = l.model.menu_refresh();
                l.send_all(calls);
            });
        });
        self.settles(wb, cx)
    }

    fn is_without(&mut self, gone: &[NodeId]) {
        self.nodes.retain(|n| !gone.contains(&n.id));
    }

    fn chat_1_is_erased(&mut self, daemon: &Daemon) -> Event {
        let (after, event) = chat_1_erased(daemon);
        self.nodes.retain(|n| n.project_id == 2);
        self.nodes.extend(after.nodes());
        event
    }
}

fn hides_reply(wb: &Entity<Workbench>, cx: &mut VisualTestContext, node_id: NodeId) {
    let hide = |hidden| Call::ReplyUpdate {
        node_id,
        hidden: Some(hidden),
        display_text: None,
    };
    on_model(wb, cx, |m| {
        m.act("hide reply", vec![hide(false)], vec![hide(true)])
    });
}

#[gpui::test]
fn an_edit_in_a_branch_deleted_while_its_canvas_was_closed_goes_with_its_chat(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("unsent");
    let (wb, cx, daemon) = family(cx);
    let _heard = Heard::keeping(&wb, cx, &root);
    let mut there = There::with(&daemon);
    there.connects(&wb, cx);
    half_edits(&wb, cx, 7);
    hides_reply(&wb, cx, 8);
    assert!(cx.simulate_close(), "it is on the disk");
    assert!(on_disk(&root).contains("half an edit"));
    there.opens(&wb, cx, 2);

    there.is_without(&[7, 8]);
    for node_id in [7, 8] {
        there.tells(1, Event::NodeDeleted { node_id });
    }
    let asked = there.opens_the_hub(&wb, cx);
    assert!(!asked.contains(&NODES), "{asked:?}");
    assert!(there.missed.is_empty(), "{asked:?}");
    assert_eq!(edits(&wb, cx), [7], "nobody erased its chat yet");

    let erased = there.chat_1_is_erased(&daemon);
    tell(&wb, cx, erased);
    there.settles(&wb, cx);
    assert!(edits(&wb, cx).is_empty());
    assert!(!on_disk(&root).contains("half an edit"));
    there.opens(&wb, cx, 1);
    assert_eq!(presses(&wb, cx, "u"), [], "no step about it is left");
}

#[gpui::test]
fn a_chat_erased_on_a_closed_canvas_is_heard_beside_a_wipe_on_the_open_one(
    cx: &mut TestAppContext,
) {
    let (wb, cx, daemon) = family(cx);
    let mut there = There::with(&daemon);
    there.connects(&wb, cx);
    half_edits(&wb, cx, 1);
    there.opens(&wb, cx, 2);
    incoming(&wb, cx, Incoming::Closed("socket closed".into()));

    let mut heir = heir(21, false);
    heir.project_id = 2;
    there.is_without(&[20]);
    there.nodes.push(heir);
    there.tells(
        0,
        Event::ChatWiped {
            wipe_id: 2,
            project_id: 2,
            node_id: 20,
            heir_id: 21,
            undone: false,
            chats: vec![21],
            canvases: vec![2],
        },
    );
    let erased = there.chat_1_is_erased(&daemon);
    there.tells(0, erased);
    there.connects(&wb, cx);
    assert!(there.missed.is_empty());
    assert!(edits(&wb, cx).is_empty());
}
