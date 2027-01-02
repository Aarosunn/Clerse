use clerse_protocol::Node;

fn steps(chain: &[Node]) -> Vec<Step> {
    (chain.iter())
        .map(|n| Step {
            id: n.id,
            first: n.content.resend_of.unwrap_or(n.id),
            role: n.role,
            status: n.status,
            account_id: n.account_id,
            session_epoch: n.content.session_epoch,
            has_session: n.claude_session_id.is_some(),
        })
        .collect()
}

use super::*;
use crate::data::store::Store;
use crate::features::attachments::new_attachment;
use clerse_protocol::{NodeContent, PlanTask, TaskStatus, ToolCall, ToolKind};
use serde_json::json;

struct Fixture {
    _dir: tempfile::TempDir,
    app: std::sync::Arc<App>,
    pid: ProjectId,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("clerse.db")).unwrap();
        let proj = store.add_project("/tmp/views-test", "demo").unwrap();
        let app = App::for_test(store);
        Self {
            _dir: dir,
            app,
            pid: proj.id,
        }
    }

    fn node(&self, parent: Option<NodeId>, role: Role, content: NodeContent) -> Node {
        self.app
            .store
            .insert_node(self.pid, parent, role, NodeStatus::Done, content)
            .unwrap()
    }

    fn send_turn(
        &self,
        chain: &[Node],
        epoch_chain: &[Node],
    ) -> (Vec<(ViewId, AttachmentInput)>, Node, Node) {
        let windows: Vec<NodeId> = chain.iter().map(|n| n.id).collect();
        let linked = linked_context(&self.app, self.pid, &windows, &steps(epoch_chain)).unwrap();
        let mut refs = Vec::new();
        for (view_id, a) in &linked {
            refs.push(
                self.app
                    .store
                    .insert_attachment(self.pid, new_attachment(a.clone(), Some(*view_id)))
                    .unwrap(),
            );
        }
        let parent = chain.last().map(|n| n.id);
        let u = self.node(
            parent,
            Role::User,
            NodeContent {
                text: "msg".into(),
                attachments: refs,
                ..Default::default()
            },
        );
        let a = self.node(Some(u.id), Role::Assistant, NodeContent::default());
        (linked, u, a)
    }
}

fn link(to: NodeId) -> Patch {
    Patch {
        linked_id: Some(to),
        ..Patch::default()
    }
}

fn set_item(item: ViewItem) -> Patch {
    Patch {
        item: Some(item),
        ..Patch::default()
    }
}

fn note_item(title: &str, text: Option<&str>) -> ViewItem {
    ViewItem {
        kind: ViewKind::Note,
        title: title.into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: text.map(str::to_owned),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    }
}

fn create(
    app: &App,
    project_id: ProjectId,
    node_id: Option<NodeId>,
    linked_id: Option<NodeId>,
    state: ViewState,
    item: ViewItem,
) -> Result<View, RpcError> {
    let seen = &mut Seen::new();
    super::create(app, project_id, node_id, linked_id, state, item, seen)
}

#[test]
fn self_made_tab_is_skipped_on_own_chain_sent_on_other_chat_and_after_clear() {
    let f = Fixture::new();
    let root1 = f.node(None, Role::User, NodeContent::default());
    let tool = ToolCall {
        id: "toolu_1".into(),
        name: "Bash".into(),
        input: json!({"command": "ls"}),
        result: Some("Cargo.toml\nsrc".into()),
        ..Default::default()
    };
    let a1 = f.node(
        Some(root1.id),
        Role::Assistant,
        NodeContent {
            tools: vec![tool],
            ..Default::default()
        },
    );
    let root2 = f.node(None, Role::User, NodeContent::default());
    let b1 = f.node(Some(root2.id), Role::Assistant, NodeContent::default());

    let tool_tab = ViewItem {
        kind: ViewKind::Output,
        title: "ls".into(),
        node_id: Some(a1.id),
        tool_use_id: Some("toolu_1".into()),
        path: None,
        text: None,
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    let views = [tool_tab, note_item("idea", Some("keep me"))].map(|item| {
        create(
            &f.app,
            f.pid,
            Some(a1.id),
            Some(root1.id),
            ViewState::Open,
            item,
        )
        .unwrap()
    });

    let chain1 = vec![root1.clone(), a1.clone()];
    let out = linked_context(&f.app, f.pid, &[root1.id, a1.id], &steps(&chain1)).unwrap();
    let names: Vec<_> = out.iter().map(|(_, a)| a.name.as_str()).collect();
    assert_eq!(names, ["idea"]);

    let after_clear = linked_context(&f.app, f.pid, &[root1.id, a1.id], &[]).unwrap();
    let names: Vec<_> = after_clear.iter().map(|(_, a)| a.name.as_str()).collect();
    assert_eq!(names, ["ls", "idea"]);

    for v in &views {
        update(&f.app, v.id, link(root2.id), &mut Seen::new()).unwrap();
    }
    let chain2 = vec![root2.clone(), b1.clone()];
    let out2 = linked_context(&f.app, f.pid, &[root2.id, b1.id], &steps(&chain2)).unwrap();
    let names: Vec<_> = out2.iter().map(|(_, a)| a.name.as_str()).collect();
    assert_eq!(names, ["ls", "idea"]);
    assert_eq!(out2[0].1.data, "Cargo.toml\nsrc");
}

#[test]
fn progress_item_signature_includes_plan_items_and_user_items() {
    let f = Fixture::new();
    let root1 = f.node(None, Role::User, NodeContent::default());
    let a1 = f.node(Some(root1.id), Role::Assistant, NodeContent::default());
    let root2 = f.node(None, Role::User, NodeContent::default());
    let b1 = f.node(Some(root2.id), Role::Assistant, NodeContent::default());

    let progress_item = |text: Option<&str>| ViewItem {
        kind: ViewKind::Progress,
        title: "progress".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: text.map(str::to_owned),
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };
    let v = create(
        &f.app,
        f.pid,
        Some(a1.id),
        Some(root2.id),
        ViewState::Open,
        progress_item(Some("")),
    )
    .unwrap();

    let mut chain2 = vec![root2.clone(), b1.clone()];
    assert!(
        linked_context(&f.app, f.pid, &[root2.id, b1.id], &steps(&chain2))
            .unwrap()
            .is_empty()
    );

    f.app
        .store
        .update_plan(a1.id, |tasks, _| {
            tasks.push(PlanTask {
                id: "1".into(),
                subject: "Write tests".into(),
                description: String::new(),
                active_form: None,
                status: TaskStatus::Pending,
            });
            true
        })
        .unwrap();
    let (sent1, u2, a2) = f.send_turn(&chain2, &chain2);
    assert_eq!(sent1.len(), 1);
    assert_eq!(sent1[0].1.kind, AttachmentKind::Note);
    assert!(
        sent1[0].1.data.contains("Write tests"),
        "{}",
        sent1[0].1.data
    );
    assert!(sent1[0].1.data.contains("[ ]"), "{}", sent1[0].1.data);
    chain2.extend([u2, a2]);

    let (sent2, u3, a3) = f.send_turn(&chain2, &chain2);
    assert!(sent2.is_empty());
    chain2.extend([u3, a3]);

    f.app
        .store
        .update_plan(a1.id, |tasks, _| {
            tasks[0].status = TaskStatus::Completed;
            true
        })
        .unwrap();
    let (sent3, u4, a4) = f.send_turn(&chain2, &chain2);
    assert_eq!(sent3.len(), 1);
    assert!(sent3[0].1.data.contains("[x]"), "{}", sent3[0].1.data);
    chain2.extend([u4, a4]);

    let (sent4, u5, a5) = f.send_turn(&chain2, &chain2);
    assert!(sent4.is_empty());
    chain2.extend([u5, a5]);

    update(
        &f.app,
        v.id,
        set_item(progress_item(Some("- [ ] check edge case\n"))),
        &mut Seen::new(),
    )
    .unwrap();
    let (sent5, u6, a6) = f.send_turn(&chain2, &chain2);
    assert_eq!(sent5.len(), 1);
    assert!(
        sent5[0].1.data.contains("check edge case"),
        "{}",
        sent5[0].1.data
    );
    chain2.extend([u6, a6]);
    let (sent6, _, _) = f.send_turn(&chain2, &chain2);
    assert!(sent6.is_empty());
}

#[test]
fn progress_item_is_skipped_on_its_own_chat_and_does_not_fall_back_to_linked_id() {
    let f = Fixture::new();
    let root1 = f.node(None, Role::User, NodeContent::default());
    let a1 = f.node(Some(root1.id), Role::Assistant, NodeContent::default());
    let root2 = f.node(None, Role::User, NodeContent::default());
    let b1 = f.node(Some(root2.id), Role::Assistant, NodeContent::default());

    f.app
        .store
        .update_plan(a1.id, |tasks, _| {
            tasks.push(PlanTask {
                id: "1".into(),
                subject: "Own plan item".into(),
                description: String::new(),
                active_form: None,
                status: TaskStatus::InProgress,
            });
            true
        })
        .unwrap();

    let progress_item = ViewItem {
        kind: ViewKind::Progress,
        title: "progress".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: None,
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };

    let v_own = create(
        &f.app,
        f.pid,
        Some(root1.id),
        Some(root1.id),
        ViewState::Open,
        progress_item.clone(),
    )
    .unwrap();

    let chain1 = vec![root1.clone(), a1.clone()];
    let out1 = linked_context(&f.app, f.pid, &[root1.id, a1.id], &steps(&chain1)).unwrap();
    assert!(
        out1.is_empty(),
        "chat 1 should not receive its own Progress tab: {out1:?}"
    );

    let out_after_clear = linked_context(&f.app, f.pid, &[root1.id, a1.id], &[]).unwrap();
    assert!(
        out_after_clear.is_empty(),
        "chat 1 should not receive its own Progress tab after clear: {out_after_clear:?}"
    );

    update(&f.app, v_own.id, link(root2.id), &mut Seen::new()).unwrap();
    let chain2 = vec![root2.clone(), b1.clone()];
    let out2 = linked_context(&f.app, f.pid, &[root2.id, b1.id], &steps(&chain2)).unwrap();
    assert_eq!(out2.len(), 1);
    assert!(out2[0].1.data.contains("Own plan item"));

    create(
        &f.app,
        f.pid,
        None,
        Some(root1.id),
        ViewState::Open,
        progress_item,
    )
    .unwrap();
    let out_unowned = linked_context(&f.app, f.pid, &[root1.id, a1.id], &steps(&chain1)).unwrap();
    assert!(
        out_unowned.is_empty(),
        "unowned Progress tab must not fall back to linked_id: {out_unowned:?}"
    );
}

#[test]
fn empty_tabs_and_deleted_tool_tabs_are_skipped() {
    let f = Fixture::new();
    let root1 = f.node(None, Role::User, NodeContent::default());
    let tool = ToolCall {
        id: "toolu_del".into(),
        name: "Read".into(),
        input: json!({"file_path": "a.rs"}),
        result: Some("fn main() {}".into()),
        ..Default::default()
    };
    let a1 = f.node(
        Some(root1.id),
        Role::Assistant,
        NodeContent {
            tools: vec![tool],
            ..Default::default()
        },
    );
    let root2 = f.node(None, Role::User, NodeContent::default());
    let b1 = f.node(Some(root2.id), Role::Assistant, NodeContent::default());

    let items = [
        note_item("blank-note", Some("  \n")),
        note_item("none-note", None),
        ViewItem {
            kind: ViewKind::File,
            title: "empty-file-none".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: None,
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
        },
        ViewItem {
            kind: ViewKind::File,
            title: "empty-file-str".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: Some(String::new()),
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
        },
        ViewItem {
            kind: ViewKind::Image,
            title: "empty-image".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: None,
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
        },
        ViewItem {
            kind: ViewKind::File,
            title: "deleted-tool".into(),
            node_id: Some(a1.id),
            tool_use_id: Some("toolu_del".into()),
            path: None,
            text: None,
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
        },
        ViewItem {
            kind: ViewKind::File,
            title: "real.rs".into(),
            node_id: None,
            tool_use_id: None,
            path: Some("real.rs".into()),
            text: Some("pub fn ok() {}".into()),
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
        },
    ];
    for item in items {
        create(
            &f.app,
            f.pid,
            Some(root2.id),
            Some(root2.id),
            ViewState::Open,
            item,
        )
        .unwrap();
    }

    f.app.store.soft_delete_node(a1.id).unwrap();

    let chain2 = vec![root2.clone(), b1.clone()];
    let out = linked_context(&f.app, f.pid, &[root2.id, b1.id], &steps(&chain2)).unwrap();
    let names: Vec<_> = out.iter().map(|(_, a)| a.name.as_str()).collect();
    assert_eq!(names, ["real.rs"]);
}

#[test]
fn branch_only_link_is_not_sent_to_main_or_sibling_branch() {
    let f = Fixture::new();
    let root = f.node(None, Role::User, NodeContent::default());
    let a1 = f.node(Some(root.id), Role::Assistant, NodeContent::default());
    let main_u = f.node(Some(a1.id), Role::User, NodeContent::default());
    let main_a = f.node(Some(main_u.id), Role::Assistant, NodeContent::default());
    let br_b_u = f.node(Some(a1.id), Role::User, NodeContent::default());
    let br_b_a = f.node(Some(br_b_u.id), Role::Assistant, NodeContent::default());
    let br_c_u = f.node(Some(a1.id), Role::User, NodeContent::default());
    let br_c_a = f.node(Some(br_c_u.id), Role::Assistant, NodeContent::default());

    create(
        &f.app,
        f.pid,
        Some(br_b_a.id),
        Some(br_b_u.id),
        ViewState::Open,
        note_item("branch-note", Some("only for B")),
    )
    .unwrap();
    create(
        &f.app,
        f.pid,
        Some(br_b_a.id),
        None,
        ViewState::Open,
        note_item("unlinked-branch-note", Some("for nobody")),
    )
    .unwrap();

    let main_chain = vec![root.clone(), a1.clone(), main_u, main_a];
    let main_wins: Vec<_> = main_chain.iter().map(|n| n.id).collect();
    assert!(
        linked_context(&f.app, f.pid, &main_wins, &steps(&main_chain))
            .unwrap()
            .is_empty()
    );

    let br_c_chain = vec![root.clone(), a1.clone(), br_c_u, br_c_a];
    let br_c_wins: Vec<_> = br_c_chain.iter().map(|n| n.id).collect();
    assert!(
        linked_context(&f.app, f.pid, &br_c_wins, &steps(&br_c_chain))
            .unwrap()
            .is_empty()
    );

    let br_b_chain = vec![root, a1, br_b_u, br_b_a];
    let br_b_wins: Vec<_> = br_b_chain.iter().map(|n| n.id).collect();
    let out_b = linked_context(&f.app, f.pid, &br_b_wins, &steps(&br_b_chain)).unwrap();
    let names: Vec<_> = out_b.iter().map(|(_, a)| a.name.as_str()).collect();
    assert_eq!(names, ["branch-note"]);
}

#[test]
fn changed_tab_is_resent_once_and_seen_state_survives_unlink_relink() {
    let f = Fixture::new();
    let root = f.node(None, Role::User, NodeContent::default());
    let a1 = f.node(Some(root.id), Role::Assistant, NodeContent::default());
    let v = create(
        &f.app,
        f.pid,
        Some(a1.id),
        Some(root.id),
        ViewState::Open,
        note_item("idea", Some("v1")),
    )
    .unwrap();

    let mut chain = vec![root.clone(), a1];
    let (sent1, u2, a2) = f.send_turn(&chain, &chain);
    assert_eq!(sent1.len(), 1);
    assert_eq!(sent1[0].1.data, "v1");
    chain.extend([u2, a2]);

    update(
        &f.app,
        v.id,
        Patch {
            unlink: true,
            ..Patch::default()
        },
        &mut Seen::new(),
    )
    .unwrap();
    update(&f.app, v.id, link(root.id), &mut Seen::new()).unwrap();
    let (sent2, u3, a3) = f.send_turn(&chain, &chain);
    assert!(sent2.is_empty());
    chain.extend([u3, a3]);

    update(
        &f.app,
        v.id,
        set_item(note_item("idea", Some("v2"))),
        &mut Seen::new(),
    )
    .unwrap();
    let (sent3, u4, a4) = f.send_turn(&chain, &chain);
    assert_eq!(sent3.len(), 1);
    assert_eq!(sent3[0].1.data, "v2");
    chain.extend([u4, a4]);

    let (sent4, u5, a5) = f.send_turn(&chain, &chain);
    assert!(sent4.is_empty());
    chain.extend([u5, a5]);

    update(
        &f.app,
        v.id,
        set_item(note_item("idea", Some("v1"))),
        &mut Seen::new(),
    )
    .unwrap();
    let (sent5, u6, a6) = f.send_turn(&chain, &chain);
    assert_eq!(sent5.len(), 1);
    assert_eq!(sent5[0].1.data, "v1");
    chain.extend([u6, a6]);

    let (sent6, _, _) = f.send_turn(&chain, &chain);
    assert!(sent6.is_empty());
}

#[test]
fn branch_window_progress_item_linked_to_main_window_is_sent_to_main() {
    let f = Fixture::new();
    let root = f.node(None, Role::User, NodeContent::default());
    let a1 = f.node(Some(root.id), Role::Assistant, NodeContent::default());
    let main_u = f.node(Some(a1.id), Role::User, NodeContent::default());
    let main_a = f.node(Some(main_u.id), Role::Assistant, NodeContent::default());
    let br_b_u = f.node(Some(a1.id), Role::User, NodeContent::default());
    let br_b_a = f.node(Some(br_b_u.id), Role::Assistant, NodeContent::default());

    f.app
        .store
        .update_plan(br_b_a.id, |tasks, _| {
            tasks.push(PlanTask {
                id: "1".into(),
                subject: "Branch B plan item".into(),
                description: String::new(),
                active_form: None,
                status: TaskStatus::InProgress,
            });
            true
        })
        .unwrap();

    let progress_item = ViewItem {
        kind: ViewKind::Progress,
        title: "branch-progress".into(),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: None,
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    };

    create(
        &f.app,
        f.pid,
        Some(br_b_a.id),
        Some(root.id),
        ViewState::Open,
        progress_item,
    )
    .unwrap();

    let main_chain = vec![root.clone(), a1.clone(), main_u, main_a];
    let main_wins: Vec<_> = main_chain.iter().map(|n| n.id).collect();
    let out_main = linked_context(&f.app, f.pid, &main_wins, &steps(&main_chain)).unwrap();
    assert_eq!(out_main.len(), 1);
    assert!(
        out_main[0].1.data.contains("Branch B plan item"),
        "main window must receive branch B's linked Progress tab: {:?}",
        out_main[0].1.data
    );

    let br_b_u_id = br_b_u.id;
    let br_b_chain = vec![root, a1, br_b_u, br_b_a];
    let br_b_wins: Vec<_> = br_b_chain.iter().map(|n| n.id).collect();
    let card = f.app.store.list_views(f.pid).unwrap()[0].id;
    update(&f.app, card, link(br_b_u_id), &mut Seen::new()).unwrap();
    let out_b = linked_context(&f.app, f.pid, &br_b_wins, &steps(&br_b_chain)).unwrap();
    assert!(
        out_b.is_empty(),
        "branch B must still skip its own Progress tab: {out_b:?}"
    );
}

#[test]
fn a_draft_branchs_first_turn_receives_the_main_windows_progress_linked_to_it() {
    let f = Fixture::new();
    let root = f.node(None, Role::User, NodeContent::default());
    let a1 = f.node(Some(root.id), Role::Assistant, NodeContent::default());
    let main_u = f.node(Some(a1.id), Role::User, NodeContent::default());
    let main_a = f.node(Some(main_u.id), Role::Assistant, NodeContent::default());
    let draft = f.node(Some(a1.id), Role::User, NodeContent::default());
    crate::features::mode::mark_window_head(&f.app.store, draft.id, Default::default()).unwrap();
    f.app
        .store
        .update_plan(main_a.id, |tasks, _| {
            tasks.push(PlanTask {
                id: "1".into(),
                subject: "Main plan item".into(),
                description: String::new(),
                active_form: None,
                status: TaskStatus::InProgress,
            });
            true
        })
        .unwrap();
    create(
        &f.app,
        f.pid,
        Some(main_a.id),
        Some(draft.id),
        ViewState::Open,
        ViewItem {
            kind: ViewKind::Progress,
            title: "main-progress".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: None,
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
        },
    )
    .unwrap();
    let chain = vec![root.clone(), a1.clone()];
    let windows = [root.id, a1.id, draft.id];
    let out = linked_context(&f.app, f.pid, &windows, &steps(&chain)).unwrap();
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].1.data.contains("Main plan item"), "{:?}", out[0].1);
}

mod blank_note {
    use super::*;

    fn tab(kind: ViewKind, text: Option<&str>) -> ViewItem {
        ViewItem {
            kind,
            title: "t".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: text.map(str::to_owned),
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
        }
    }

    fn view(item: ViewItem) -> View {
        View {
            id: 1,
            project_id: 1,
            node_id: None,
            linked_id: None,
            state: ViewState::Open,
            item,
            place: None,
            calls: vec![],
            plan: vec![],
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn a_blank_note_is_not_rendered_but_a_written_one_is() {
        let f = Fixture::new();
        for blank in [None, Some(""), Some("  \n")] {
            let v = view(tab(ViewKind::Note, blank));
            assert!(
                render(&f.app, &v, &[], None).unwrap().is_none(),
                "{blank:?}"
            );
        }
        let v = view(tab(ViewKind::Note, Some("try x")));
        let out = render(&f.app, &v, &[], None).unwrap().unwrap();
        assert_eq!(out.kind, AttachmentKind::Note);
        assert_eq!(out.data, "try x");
    }
}

fn file_edit(path: &str, call: &str, a1: NodeId) -> ViewItem {
    ViewItem {
        kind: ViewKind::Diff,
        title: path.rsplit('/').next().unwrap().into(),
        node_id: Some(a1),
        tool_use_id: Some(call.into()),
        path: Some(path.into()),
        text: None,
        media_type: None,
        data: None,
        versions: vec![],
        data_bytes: None,
    }
}

#[test]
fn a_linked_diff_sends_every_edit_it_shows() {
    let f = Fixture::new();
    let edit = |id: &str, new: &str, is_error| ToolCall {
        id: id.into(),
        name: "Edit".into(),
        kind: clerse_protocol::ToolKind::Edit,
        input: json!({"file_path": "/p/a.rs", "old_string": "x", "new_string": new}),
        result: Some("ok".into()),
        is_error,
        ..Default::default()
    };
    let root = f.node(None, Role::User, NodeContent::default());
    let tools = vec![
        edit("t1", "one", false),
        edit("t2", "two", true),
        edit("t3", "three", false),
    ];
    let content = NodeContent {
        tools,
        ..Default::default()
    };
    let a1 = f.node(Some(root.id), Role::Assistant, content);
    let text = tool_text(&f.app, &file_edit("/p/a.rs", "t3", a1.id))
        .unwrap()
        .unwrap();
    let has = ["one", "two", "three"].map(|s| text.contains(&format!("\"{s}\"")));
    assert_eq!(has, [true, false, true], "{text}");
}

#[test]
fn two_edits_of_one_file_leave_one_view_with_the_newer_diff() {
    let f = Fixture::new();
    let root = f.node(None, Role::User, NodeContent::default());
    let a1 = f.node(Some(root.id), Role::Assistant, NodeContent::default());
    let open =
        |item: ViewItem| create(&f.app, f.pid, Some(a1.id), None, ViewState::Open, item).unwrap();
    let first = open(file_edit("/p/a.rs", "t1", a1.id));
    let second = open(file_edit("/p/a.rs", "t2", a1.id));
    assert_eq!(second.id, first.id);
    assert_eq!(second.item.tool_use_id.as_deref(), Some("t2"));
    let other = open(file_edit("/q/a.rs", "t3", a1.id));
    assert_ne!(other.id, first.id);
    let state = |s| Patch {
        state: Some(s),
        ..Patch::default()
    };
    update(
        &f.app,
        first.id,
        state(ViewState::Minimised),
        &mut Seen::new(),
    )
    .unwrap();
    let back = open(file_edit("/p/a.rs", "t2", a1.id));
    assert_eq!((back.id, back.state), (first.id, ViewState::Open));
    update(&f.app, first.id, state(ViewState::Closed), &mut Seen::new()).unwrap();
    assert_ne!(open(file_edit("/p/a.rs", "t2", a1.id)).id, first.id);
    assert_eq!(f.app.store.list_views(f.pid).unwrap().len(), 3);
}

#[test]
fn a_branch_has_its_own_view_of_a_file_and_notes_never_share_one() {
    let f = Fixture::new();
    let root = f.node(None, Role::User, NodeContent::default());
    let a1 = f.node(Some(root.id), Role::Assistant, NodeContent::default());
    let main_u = f.node(Some(a1.id), Role::User, NodeContent::default());
    let br_u = f.node(Some(a1.id), Role::User, NodeContent::default());
    let open = |at: NodeId, item: ViewItem| {
        create(&f.app, f.pid, Some(at), None, ViewState::Open, item)
            .unwrap()
            .id
    };
    let main = open(main_u.id, file_edit("/p/a.rs", "t1", a1.id));
    assert_ne!(open(br_u.id, file_edit("/p/a.rs", "t1", a1.id)), main);
    let note = || note_item("note", Some(""));
    assert_ne!(open(main_u.id, note()), open(main_u.id, note()));
}

#[test]
fn an_empty_image_view_is_filled_later_and_a_loose_one_can_be_tiled_again() {
    let f = Fixture::new();
    let empty = ViewItem {
        kind: ViewKind::Image,
        ..note_item("image", None)
    };
    let new = || create(&f.app, f.pid, None, None, ViewState::Open, empty.clone()).unwrap();
    let v = new();
    assert_ne!(new().id, v.id, "each empty card is its own");
    let filled = ViewItem {
        media_type: Some("image/png".into()),
        data: Some("aGk=".into()),
        ..empty.clone()
    };
    let v = update(&f.app, v.id, set_item(filled.clone()), &mut Seen::new()).unwrap();
    assert_eq!(v.item, filled);
    let place = ViewPlace {
        x: -5.,
        y: 10.,
        w: 460.,
        h: 320.,
    };
    let loose = Patch {
        place: Some(place),
        ..Patch::default()
    };
    update(&f.app, v.id, loose, &mut Seen::new()).unwrap();
    assert_eq!(
        f.app.store.get_view(v.id).unwrap().unwrap().place,
        Some(place)
    );
    let flat = Patch {
        place: Some(ViewPlace { w: 0., ..place }),
        ..Patch::default()
    };
    assert!(update(&f.app, v.id, flat, &mut Seen::new()).is_err());
    let tile = Patch {
        tile: true,
        ..Patch::default()
    };
    assert_eq!(
        update(&f.app, v.id, tile, &mut Seen::new()).unwrap().place,
        None
    );
}

#[test]
fn a_view_that_cannot_be_read_is_an_error_and_not_left_out() {
    let f = Fixture::new();
    let asked = f.node(None, Role::User, NodeContent::default());
    let reply = f.node(Some(asked.id), Role::Assistant, NodeContent::default());
    let here = f.node(None, Role::User, NodeContent::default());
    let db = rusqlite::Connection::open(f._dir.path().join("clerse.db")).unwrap();
    let card = |kind, text: Option<&str>| {
        let item = ViewItem {
            kind,
            title: "card".into(),
            node_id: Some(reply.id),
            text: text.map(str::to_owned),
            ..serde_json::from_value(json!({"kind": "note", "title": ""})).unwrap()
        };
        let (at, to) = (Some(reply.id), Some(here.id));
        (f.app
            .store
            .insert_view(f.pid, at, to, ViewState::Open, item))
        .unwrap()
    };
    let linked = || linked_context(&f.app, f.pid, &[here.id], &[]);
    let unread = format!("UPDATE nodes SET parent_id = 'x' WHERE id = {}", reply.id);
    let read = format!(
        "UPDATE nodes SET parent_id = {} WHERE id = {}",
        asked.id, reply.id
    );
    db.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    for (kind, text, sent) in [
        (ViewKind::Progress, Some("- [ ] mine"), 1),
        (ViewKind::Output, None, 0),
    ] {
        let view = card(kind, text);
        assert_eq!(linked().unwrap().len(), sent, "{kind:?}");
        db.execute_batch(&unread).unwrap();
        assert!(linked().is_err(), "{kind:?}");
        db.execute_batch(&read).unwrap();
        f.app.store.soft_delete_view(view.id).unwrap();
    }
}

#[test]
fn a_view_of_an_agents_call_brings_the_call() {
    let f = Fixture::new();
    let starts = f.node(None, Role::Assistant, NodeContent::default());
    let agent = serde_json::from_value(json!({
        "id": 0, "project_id": f.pid, "chat_id": starts.id, "parent_node_id": starts.id,
        "tool_call_id": "a", "description": "Reader", "status": "running", "started_at": 1,
    }));
    let agent = f.app.store.save_agent(&agent.unwrap(), None).unwrap();
    let call = |agent_id| NodeContent {
        agent_id,
        tools: serde_json::from_value(json!([{"id": "t", "name": "Bash", "input": {}}])).unwrap(),
        ..Default::default()
    };
    let view = |node: &Node| {
        let item = ViewItem {
            kind: ViewKind::Output,
            node_id: Some(node.id),
            tool_use_id: Some("t".into()),
            ..serde_json::from_value(json!({"kind": "note", "title": "card"})).unwrap()
        };
        let (at, open) = (Some(starts.id), ViewState::Open);
        create(&f.app, f.pid, at, None, open, item).unwrap()
    };
    let chats = f.node(Some(starts.id), Role::Assistant, call(None));
    assert_eq!(view(&chats).calls, [], "it is in `node.list`");
    let mut said = f.node(None, Role::Assistant, call(Some(agent.id)));
    let made = view(&said);
    let stored = || f.app.store.get_view(made.id).unwrap().unwrap();
    assert_eq!(
        made.calls.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["t"]
    );
    assert_eq!(stored(), made);

    said.status = NodeStatus::Streaming;
    said.content.tools[0].result = Some("two files".into());
    f.app.store.save_node(&said).unwrap();
    let mut events = f.app.events.subscribe();
    crate::features::agents::settle(&f.app, starts.id, clerse_protocol::AgentStatus::Done);
    let mut told = vec![];
    while let Ok((_, e)) = events.try_recv() {
        if let Event::ViewUpdated { view } = &e.event {
            told.push(view.calls[0].result.clone());
        }
    }
    assert_eq!(told, [Some("two files".to_owned())]);
}

impl Fixture {
    fn turn(&self, parent: Option<NodeId>, content: NodeContent) -> [NodeId; 2] {
        let asks = self.node(parent, Role::User, content).id;
        let says = self.node(Some(asks), Role::Assistant, NodeContent::default());
        [asks, says.id]
    }

    fn plans(&self, node: NodeId, step: &str) {
        let task = json!({"id": "1", "subject": step, "status": "pending"});
        let set = self.app.store.update_plan(node, |tasks, _| {
            *tasks = vec![serde_json::from_value(task).unwrap()];
            true
        });
        set.unwrap();
    }

    fn deleted_at(&self, node: NodeId, at: i64) {
        assert!(self.app.store.soft_delete_node(node).unwrap());
        let sql = "UPDATE nodes SET deleted_at = ?2 WHERE COALESCE(resend_of, id) = ?1";
        let db = rusqlite::Connection::open(self._dir.path().join("clerse.db")).unwrap();
        let changed = db.execute(sql, [node, at]).unwrap();
        assert!(changed > 0);
    }

    fn progress(
        &self,
        node: NodeId,
        shows: Option<NodeId>,
        linked: Option<NodeId>,
        mine: &str,
    ) -> ViewId {
        let item = json!({"kind": "progress", "title": "p", "node_id": shows, "text": mine});
        let item = serde_json::from_value(item).unwrap();
        (self.app.store)
            .insert_view(self.pid, Some(node), linked, ViewState::Open, item)
            .unwrap()
            .id
    }

    fn steps_told(&self, card: ViewId) -> Vec<String> {
        let views = self.app.store.list_views(self.pid).unwrap();
        let view = json!(views.iter().find(|v| v.id == card).unwrap());
        let one = json!(self.app.store.get_view(card).unwrap().unwrap());
        assert_eq!(view, one, "listed and read alone");
        let steps = view["plan"].as_array().cloned().unwrap_or_default();
        steps
            .iter()
            .map(|t| t["subject"].as_str().unwrap().to_owned())
            .collect()
    }

    fn sent_to(&self, chat: NodeId) -> Vec<String> {
        let linked = linked_context(&self.app, self.pid, &[chat], &[]).unwrap();
        linked.into_iter().map(|(_, a)| a.data).collect()
    }
}

fn branch_at(message: NodeId) -> NodeContent {
    NodeContent {
        branch_head: true,
        branch_of: Some(message),
        ..Default::default()
    }
}

#[test]
fn a_progress_card_handed_to_another_chat_shows_the_plan_of_its_own_message() {
    for (old_plan, told, sent) in [
        (true, vec!["old"], "- [ ] #1 old\n- [ ] mine"),
        (false, vec![], "- [ ] mine"),
    ] {
        let f = Fixture::new();
        let [old, says] = f.turn(None, NodeContent::default());
        if old_plan {
            f.plans(says, "old");
        }
        let [_, newer] = f.turn(Some(says), NodeContent::default());
        f.plans(newer, "newer");
        let [new, answer] = f.turn(None, NodeContent::default());
        f.plans(answer, "new");
        let card = f.progress(new, Some(says), Some(new), "- [ ] mine\n");
        for when in ["visible", "hidden", "erased"] {
            match when {
                "hidden" => f.deleted_at(old, 1),
                "erased" => assert!(f.app.store.erase_chat(old).unwrap().is_some()),
                _ => {}
            }
            assert_eq!(f.steps_told(card), told, "{when}");
            assert_eq!(f.sent_to(new), [sent], "{when}");
        }
    }
}

#[test]
fn a_chat_gets_its_own_progress_card_beside_one_that_shows_another_plan() {
    let f = Fixture::new();
    let [old, says] = f.turn(None, NodeContent::default());
    let [new, _] = f.turn(None, NodeContent::default());
    let [gone, _] = f.turn(Some(new), NodeContent::default());
    let handed = f.progress(new, Some(says), None, "");
    let of_a_deleted_message = f.progress(gone, None, None, "");
    f.deleted_at(gone, 1);
    f.deleted_at(old, 2);
    let open = || {
        let item = json!({"kind": "progress", "title": "p"});
        let item = serde_json::from_value(item).unwrap();
        create(&f.app, f.pid, Some(new), None, ViewState::Open, item)
            .unwrap()
            .id
    };
    let own = open();
    assert!(![handed, of_a_deleted_message].contains(&own));
    assert_eq!(open(), own, "the same card again");
}

#[test]
fn a_progress_card_keeps_the_plan_it_showed_last_when_its_branch_or_chat_goes() {
    let f = Fixture::new();
    let [head, first] = f.turn(None, NodeContent::default());
    f.plans(first, "first");
    let [branch, _] = f.turn(Some(first), NodeContent::default());
    let [other, _] = f.turn(None, NodeContent::default());
    let card = f.progress(branch, None, Some(other), "");
    let [_, shown] = f.turn(Some(first), NodeContent::default());
    f.plans(shown, "shown");
    let [deleted_before, says] = f.turn(Some(first), NodeContent::default());
    f.plans(says, "deleted before");
    assert_eq!(f.steps_told(card), [""; 0], "`plan.get` has it");

    f.deleted_at(deleted_before, 1);
    f.deleted_at(branch, 2);
    let now = || (f.steps_told(card), f.sent_to(other));
    let as_shown = (vec!["shown".to_owned()], vec!["- [ ] #1 shown".to_owned()]);
    assert_eq!(now(), as_shown, "its branch is deleted");
    let [_, newer] = f.turn(Some(shown), NodeContent::default());
    f.plans(newer, "newer");
    assert_eq!(now(), as_shown, "the chat went on");
    f.deleted_at(head, 3);
    assert_eq!(now(), as_shown, "its chat is hidden");
    assert!(f.app.store.erase_chat(head).unwrap().is_some());
    assert_eq!(now(), as_shown, "its chat is erased");
}

#[test]
fn a_hidden_progress_card_keeps_its_plan_when_a_branch_deleted_before_it_comes_back() {
    let f = Fixture::new();
    let [head, first] = f.turn(None, NodeContent::default());
    f.plans(first, "first");
    let [branch, shown] = f.turn(Some(first), NodeContent::default());
    f.plans(shown, "shown");
    let [newest, says] = f.turn(Some(first), NodeContent::default());
    f.plans(says, "newest");
    let card = f.progress(branch, None, None, "");
    let [below, away] = [(); 2].map(|()| f.progress(shown, None, None, ""));
    let s = &f.app.store;
    s.soft_delete_node(newest).unwrap();
    s.soft_delete_view(away).unwrap();
    s.soft_delete_node(branch).unwrap();
    s.restore_node(newest).unwrap();
    assert_eq!(f.steps_told(card), ["shown"], "the other branch is back");
    s.restore_view(away).unwrap();
    assert_eq!(f.steps_told(away), ["shown"], "deleted before its branch");
    s.soft_delete_node(shown).unwrap();
    assert_eq!(f.steps_told(below), ["shown"], "deleted once more");
    s.soft_delete_node(head).unwrap();
    assert_eq!(f.steps_told(card), ["shown"], "its chat is hidden");
    assert!(s.erase_chat(head).unwrap().is_some());
    assert_eq!(f.steps_told(card), ["shown"], "its chat is erased");

    let [_, first] = f.turn(None, NodeContent::default());
    let [branch, says] = f.turn(Some(first), NodeContent::default());
    f.plans(says, "once");
    let card = f.progress(branch, None, None, "");
    s.soft_delete_node(branch).unwrap();
    s.restore_node(branch).unwrap();
    let [_, says] = f.turn(Some(says), NodeContent::default());
    f.plans(says, "then");
    s.soft_delete_node(branch).unwrap();
    assert_eq!(f.steps_told(card), ["then"], "deleted a second time");
}

#[test]
fn a_linked_progress_card_sends_the_newest_plan_of_its_whole_chat() {
    let f = Fixture::new();
    let [head, first] = f.turn(None, NodeContent::default());
    let [_, main] = f.turn(Some(first), NodeContent::default());
    f.plans(main, "main");
    let [other, _] = f.turn(None, NodeContent::default());
    f.progress(head, None, Some(other), "");
    assert_eq!(f.sent_to(other), ["- [ ] #1 main"]);
    let [_, in_branch] = f.turn(Some(first), NodeContent::default());
    f.plans(in_branch, "branch");
    assert_eq!(f.sent_to(other), ["- [ ] #1 branch"]);
    let [at_first, says] = f.turn(None, branch_at(head));
    f.plans(says, "at the first message");
    assert_eq!(f.sent_to(other), ["- [ ] #1 at the first message"]);
    f.app.store.soft_delete_node(at_first).unwrap();
    f.node(Some(first), Role::User, NodeContent::default());
    assert_eq!(f.sent_to(other), ["- [ ] #1 branch"], "no reply yet");
}

#[test]
fn a_changed_plan_is_told_with_the_cards_that_bring_it() {
    let f = Fixture::new();
    let [_, says] = f.turn(None, NodeContent::default());
    f.plans(says, "old");
    let [gone, _] = f.turn(Some(says), NodeContent::default());
    let [new, answer] = f.turn(None, NodeContent::default());
    f.plans(answer, "new");
    let pinned = f.progress(new, Some(says), None, "");
    let below = f.progress(new, Some(gone), None, "");
    let hidden = f.progress(gone, None, None, "");
    f.progress(new, Some(answer), None, "");
    f.progress(says, None, None, "");
    let deleted = f.progress(new, Some(says), None, "");
    f.app.store.soft_delete_view(deleted).unwrap();
    f.deleted_at(gone, 1);
    let mut events = f.app.events.subscribe();
    let step = |text: &str| crate::drivers::event::PlanStep {
        text: text.into(),
        status: TaskStatus::Completed,
    };
    crate::features::plan::replace(&f.app, f.pid, says, vec![step("done")]);
    let told = std::iter::from_fn(|| events.try_recv().ok()).filter_map(|(_, e)| {
        let event = json!(e.event);
        let view = &event["view"];
        Some((view["id"].as_i64()?, view["plan"][0]["subject"].clone()))
    });
    let told: Vec<_> = told.collect();
    assert_eq!(told, [pinned, below, hidden].map(|id| (id, json!("done"))));
}

#[test]
fn a_chat_is_sent_the_card_of_its_own_message_once_that_is_deleted() {
    let f = Fixture::new();
    let [head, says] = f.turn(None, NodeContent::default());
    let [gone, reply] = f.turn(Some(says), NodeContent::default());
    f.plans(reply, "gone");
    f.progress(gone, None, Some(head), "");
    assert_eq!(f.sent_to(head), [""; 0], "it knows its own plan");
    f.deleted_at(gone, 1);
    assert_eq!(f.sent_to(head), ["- [ ] #1 gone"]);
}

#[test]
fn the_last_plan_of_a_hidden_chat_counts_its_retries_and_branches_at_the_first_message() {
    let f = Fixture::new();
    let [head, _] = f.turn(None, NodeContent::default());
    let retry = NodeContent {
        resend_of: Some(head),
        ..Default::default()
    };
    let card = f.progress(head, None, None, "");
    let [_, retried] = f.turn(None, retry);
    f.plans(retried, "retried");
    f.deleted_at(head, 1);
    assert_eq!(f.steps_told(card), ["retried"]);

    let [head, _] = f.turn(None, NodeContent::default());
    let [gone, _] = f.turn(None, branch_at(head));
    let [nested, says] = f.turn(None, branch_at(gone));
    f.plans(says, "nested");
    let [_, newest] = f.turn(None, branch_at(head));
    f.plans(newest, "newest");
    let of_gone = f.progress(gone, None, None, "");
    let of_nested = f.progress(nested, None, None, "");
    f.deleted_at(gone, 2);
    f.deleted_at(nested, 3);
    assert_eq!(f.steps_told(of_gone), ["newest"], "it was in the chat");
    assert_eq!(f.steps_told(of_nested), ["nested"], "it stood alone");
}

#[test]
fn a_hidden_progress_card_has_no_plan_from_before_a_clear() {
    let f = Fixture::new();
    let [head, says] = f.turn(None, NodeContent::default());
    f.plans(says, "before");
    let card = f.progress(head, None, None, "");
    let cleared = NodeContent {
        session_epoch: 1,
        ..Default::default()
    };
    f.turn(Some(says), cleared);
    f.deleted_at(head, 1);
    assert_eq!(f.steps_told(card), [""; 0]);
}

#[test]
fn the_last_word_on_a_deleted_view_is_its_delete() {
    let f = Fixture::new();
    let reply = f.node(None, Role::Assistant, NodeContent::default());
    let ids: Vec<ViewId> = (0..2000)
        .map(|_| {
            let item = ViewItem {
                kind: ViewKind::Output,
                node_id: Some(reply.id),
                tool_use_id: Some("t".into()),
                ..serde_json::from_value(json!({"kind": "note", "title": "card"})).unwrap()
            };
            let made = (f.app.store).insert_view(f.pid, None, None, ViewState::Open, item);
            made.unwrap().id
        })
        .collect();
    let deleted = &ids[ids.len() - 20..];
    let mut events = f.app.events.subscribe();
    std::thread::scope(|s| {
        s.spawn(|| announce_calls(&f.app, f.pid, &HashSet::from([reply.id])));
        std::thread::sleep(std::time::Duration::from_millis(5));
        for id in deleted {
            delete(&f.app, *id).unwrap();
        }
    });
    let mut last = HashMap::new();
    loop {
        match events.try_recv().map(|(_, event)| event) {
            Ok(event) => match &event.event {
                Event::ViewDeleted { view_id } => drop(last.insert(*view_id, false)),
                Event::ViewUpdated { view } => drop(last.insert(view.id, true)),
                _ => {}
            },
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {}
            Err(_) => break,
        }
    }
    let back: Vec<_> = deleted
        .iter()
        .filter(|id| last.get(id) == Some(&true))
        .collect();
    assert!(back.is_empty(), "{back:?}");
}

#[test]
fn a_diff_of_an_agents_edits_brings_all_of_them() {
    let f = Fixture::new();
    let starts = f.node(None, Role::Assistant, NodeContent::default());
    let agent = serde_json::from_value(json!({
        "id": 0, "project_id": f.pid, "chat_id": starts.id, "parent_node_id": starts.id,
        "tool_call_id": "a", "description": "Writer", "status": "running", "started_at": 1,
    }));
    let agent = f.app.store.save_agent(&agent.unwrap(), None).unwrap();
    let edit = |id: &str| {
        json!({"id": id, "name": "Edit", "kind": "edit", "result": "ok",
            "input": {"file_path": "/p/a.rs", "old_string": id, "new_string": "x"}})
    };
    let said = NodeContent {
        agent_id: Some(agent.id),
        tools: serde_json::from_value(json!([edit("one"), edit("two")])).unwrap(),
        ..Default::default()
    };
    let said = f.node(None, Role::Assistant, said);
    let item = ViewItem {
        kind: ViewKind::Diff,
        node_id: Some(said.id),
        tool_use_id: Some("two".into()),
        ..serde_json::from_value(json!({"kind": "note", "title": "a.rs"})).unwrap()
    };
    let (at, open) = (Some(starts.id), ViewState::Open);
    let made = create(&f.app, f.pid, at, None, open, item).unwrap();
    assert_eq!(made.calls, said.content.tools);
}

fn figure(text: &str, versions: &[&str]) -> ViewItem {
    serde_json::from_value(json!({
        "kind": "figure", "title": "f", "text": text, "versions": versions,
    }))
    .unwrap()
}

#[test]
fn the_oldest_versions_of_a_figure_go_and_the_edit_is_never_refused() {
    let f = Fixture::new();
    let open = ViewState::Open;
    let mut seen = Seen::new();
    let first = figure("now", &["before"]);
    let id = super::create(&f.app, f.pid, None, None, open, first, &mut seen);
    let id = id.unwrap().id;
    let mut edit = |item| {
        let patch = Patch {
            item: Some(item),
            ..Default::default()
        };
        update(&f.app, id, patch, &mut seen).unwrap();
        f.app.store.get_view(id).unwrap().unwrap().item.versions
    };
    let names: Vec<String> = (0..60).map(|n| n.to_string()).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    assert_eq!(edit(figure("new", &names)), names[10..]);

    let half = "x".repeat(MAX_TEXT_BYTES as usize / 2);
    let (old, less) = (half.as_str(), &half[1..]);
    assert_eq!(edit(figure(old, &["first", old, "a"])), ["a"]);
    assert_eq!(edit(figure(old, &["first", less, "a"])), [less, "a"]);
    let whole = "x".repeat(MAX_TEXT_BYTES as usize);
    assert!(edit(figure(&whole, &["first", "a"])).is_empty());

    let kept = edit(figure("new", &["a"]));
    let patch = Patch {
        state: Some(ViewState::Minimised),
        ..Default::default()
    };
    let moved = update(&f.app, id, patch, &mut Seen::new()).unwrap();
    assert_eq!(moved.item.versions, kept);
}

#[test]
fn a_figure_needs_its_text_and_nothing_else_has_versions() {
    let f = Fixture::new();
    let refused = |item| {
        let made = create(&f.app, f.pid, None, None, ViewState::Open, item);
        made.unwrap_err().code
    };
    assert_eq!(refused(figure(" ", &[])), ErrorCode::BadRequest);
    let without = ViewItem {
        text: None,
        ..figure("", &[])
    };
    assert_eq!(refused(without), ErrorCode::BadRequest);
    let note = ViewItem {
        kind: ViewKind::Note,
        ..figure("t", &["before"])
    };
    assert_eq!(refused(note), ErrorCode::BadRequest);
}

#[test]
fn a_figure_stays_a_figure_and_no_other_card_becomes_one() {
    let f = Fixture::new();
    let (a_figure, a_note) = (figure("t", &[]), note_item("f", Some("t")));
    for (is, becomes) in [(&a_figure, &a_note), (&a_note, &a_figure)] {
        let mut seen = Seen::new();
        let open = ViewState::Open;
        let card = super::create(&f.app, f.pid, None, None, open, is.clone(), &mut seen);
        let card = card.unwrap();
        let changed = update(&f.app, card.id, set_item(becomes.clone()), &mut seen);
        assert_eq!(changed.unwrap_err().code, ErrorCode::BadRequest);
        assert_eq!(f.app.store.get_view(card.id).unwrap(), Some(card));
    }
}

#[test]
fn a_linked_figure_goes_with_the_message_as_its_newest_text() {
    let f = Fixture::new();
    let head = f.node(None, Role::User, NodeContent::default());
    let (link, open) = (Some(head.id), ViewState::Open);
    let of = || create(&f.app, f.pid, None, link, open, figure("same", &["old"]));
    let two = [of().unwrap().id, of().unwrap().id];
    assert_ne!(two[0], two[1], "each block is a card of its own");
    let (linked, ..) = f.send_turn(&[head], &[]);
    let sent: Vec<_> = linked
        .iter()
        .map(|(id, a)| (*id, a.kind, &*a.data))
        .collect();
    assert_eq!(sent, two.map(|id| (id, AttachmentKind::Note, "same")));
}

#[test]
fn a_figure_of_the_session_goes_along_once_its_text_was_changed() {
    let f = Fixture::new();
    let content = NodeContent {
        text: "Here:\n```ui\nfirst\n```\nor\n```ui\nsecond\n```".into(),
        ..Default::default()
    };
    let head = f.node(None, Role::User, NodeContent::default());
    let reply = f.node(Some(head.id), Role::Assistant, content);
    let made_at = Some(reply.id);
    let of = |text: &str, versions: &[&str]| ViewItem {
        node_id: made_at,
        ..figure(text, versions)
    };
    let (link, open) = (Some(head.id), ViewState::Open);
    let card = create(&f.app, f.pid, None, link, open, of("first", &[]));
    let id = card.unwrap().id;
    let mut chain = vec![head, reply];
    let mut say = |text: &str, versions: &[&str]| {
        let written = f.app.view_changes().get(&id).copied().unwrap_or(0);
        let mut seen = Seen::from([(id, written)]);
        update(&f.app, id, set_item(of(text, versions)), &mut seen).unwrap();
        let (linked, user, reply) = f.send_turn(&chain, &chain);
        chain.extend([user, reply]);
        let sent = linked.into_iter().map(|(_, a)| a.data);
        sent.collect::<Vec<_>>()
    };
    assert_eq!(say("first", &[]), [""; 0], "the reply holds it");
    assert_eq!(say("second", &["first"]), ["second"]);
    assert_eq!(say("second", &["first"]), [""; 0], "it was sent");
    assert_eq!(
        say("first", &["first", "second"]),
        ["first"],
        "changed back"
    );
}

struct ReadFile {
    f: Fixture,
    chain: Vec<Node>,
    card: ViewId,
}

fn read(id: &str, result: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: "Read".into(),
        kind: ToolKind::Read,
        input: json!({"file_path": "/w/a.md"}),
        result: Some(result.into()),
        ..Default::default()
    }
}

impl ReadFile {
    fn new(reads: Vec<ToolCall>) -> Self {
        let f = Fixture::new();
        let head = f.node(None, Role::User, NodeContent::default());
        let content = NodeContent {
            tools: reads,
            ..Default::default()
        };
        let reply = f.node(Some(head.id), Role::Assistant, content);
        let (link, open) = (Some(head.id), ViewState::Open);
        let item = file_shown(&reply, None);
        let card = create(&f.app, f.pid, None, link, open, item).unwrap().id;
        let chain = vec![head, reply];
        Self { f, chain, card }
    }

    fn sent_with(&mut self, reply: usize, text: &str) -> Vec<String> {
        let item = file_shown(&self.chain[reply], Some(text));
        update(&self.f.app, self.card, set_item(item), &mut Seen::new()).unwrap();
        let (linked, user, reply) = self.f.send_turn(&self.chain, &self.chain);
        self.chain.extend([user, reply]);
        linked.into_iter().map(|(_, a)| a.data).collect()
    }
}

fn file_shown(reply: &Node, text: Option<&str>) -> ViewItem {
    let last = reply.content.tools.last().unwrap();
    ViewItem {
        kind: ViewKind::File,
        node_id: Some(reply.id),
        tool_use_id: text.is_none().then(|| last.id.clone()),
        path: Some("/w/a.md".into()),
        ..note_item("a.md", text)
    }
}

#[test]
fn a_file_the_session_read_goes_along_once_its_text_was_changed() {
    let reads = vec![read("r1", "1\tfirst\n2\t"), read("r2", "1\told\n2\t")];
    let mut c = ReadFile::new(reads);
    let (untouched, ..) = c.f.send_turn(&c.chain, &c.chain);
    assert_eq!(untouched, [], "it shows the call itself");
    assert_eq!(c.sent_with(1, "old\n"), [""; 0], "the reply read it");
    assert_eq!(c.sent_with(1, "first\n"), ["first\n"], "read before that");
    assert_eq!(c.sent_with(1, "first\n"), [""; 0], "it was sent");
    assert_eq!(c.sent_with(1, "old\n"), ["old\n"], "changed back");
    assert_eq!(c.sent_with(1, "old\n"), [""; 0], "it was sent");
    let (after_wipe, ..) = c.f.send_turn(&c.chain, &[]);
    let after_wipe: Vec<_> = after_wipe.iter().map(|(_, a)| &*a.data).collect();
    assert_eq!(after_wipe, ["old\n"], "the new session has none");
}

#[test]
fn a_long_file_is_compared_with_all_that_the_session_read_of_it() {
    let start = format!("1\told\n{}", clerse_protocol::CUT_MARK);
    let long = ToolCall {
        has_more: true,
        ..read("r1", &start)
    };
    let mut c = ReadFile::new(vec![long]);
    let whole = clerse_protocol::ToolOutput {
        text: "1\told\n2\tend".into(),
        files: vec![],
    };
    let store = &c.f.app.store;
    store.keep_output(c.chain[1].id, "r1", &whole).unwrap();
    assert_eq!(c.sent_with(1, "old\nend"), [""; 0]);
    assert_eq!(c.sent_with(1, "old\nmy end"), ["old\nmy end"]);
}

#[test]
fn a_file_read_again_after_it_was_sent_is_compared_with_the_newer_read() {
    let mut c = ReadFile::new(vec![read("r1", "1\told")]);
    assert_eq!(c.sent_with(1, "mine"), ["mine"]);
    let content = NodeContent {
        tools: vec![read("r2", "1\ttheirs")],
        ..Default::default()
    };
    let asked =
        c.f.node(Some(c.chain[3].id), Role::User, NodeContent::default());
    let again = c.f.node(Some(asked.id), Role::Assistant, content);
    c.chain.extend([asked, again]);
    assert_eq!(c.sent_with(5, "theirs"), [""; 0], "the newer reply read it");
    assert_eq!(c.sent_with(5, "mine"), ["mine"], "changed since that read");
}

#[test]
fn a_window_that_never_read_a_figure_cannot_write_over_it() {
    let f = Fixture::new();
    let made = |item| create(&f.app, f.pid, None, None, ViewState::Open, item).unwrap();
    let note = |text: &str| ViewItem {
        kind: ViewKind::Note,
        ..figure(text, &[])
    };
    let write = |id, item| update(&f.app, id, set_item(item), &mut Seen::new());
    let kept = write(made(figure("before", &[])).id, figure("now", &["before"]));
    let kept = kept.expect("still as it was made: all who have it have this");
    for item in [figure("stale", &[]), note("stale")] {
        assert_eq!(write(kept.id, item).unwrap_err().code, ErrorCode::Conflict);
    }
    let stored = f.app.store.get_view(kept.id).unwrap().unwrap();
    assert_eq!(stored.item, kept.item);
    let deleted = made(figure("gone", &[]));
    delete(&f.app, deleted.id).unwrap();
    for id in [deleted.id, 999] {
        let gone = write(id, figure("x", &[])).unwrap_err();
        assert_eq!(gone.code, ErrorCode::NotFound);
    }
    write(made(note("a")).id, note("b")).unwrap();
}

#[test]
fn a_window_that_never_read_a_progress_card_writes_only_over_what_it_was_made_with() {
    let f = Fixture::new();
    let progress = |text: &str| ViewItem {
        kind: ViewKind::Progress,
        ..note_item("progress", Some(text))
    };
    let write = |id, text| update(&f.app, id, set_item(progress(text)), &mut Seen::new());
    let made = create(&f.app, f.pid, None, None, ViewState::Open, progress("a")).unwrap();
    assert_eq!(write(made.id, "b").unwrap().item, progress("b"));
    assert_eq!(write(made.id, "c").unwrap_err().code, ErrorCode::Conflict);
    let stored = f.app.store.get_view(made.id).unwrap().unwrap();
    assert_eq!(stored.item, progress("b"));
}

#[test]
fn a_restored_figure_can_be_changed_by_the_window_that_restored_it() {
    let f = Fixture::new();
    let open = ViewState::Open;
    let card = create(&f.app, f.pid, None, None, open, figure("a", &[])).unwrap();
    let changed = set_item(figure("b", &["a"]));
    update(&f.app, card.id, changed, &mut Seen::new()).unwrap();
    delete(&f.app, card.id).unwrap();
    let mut seen = Seen::new();
    restore(&f.app, card.id, &mut seen).unwrap();
    let changed = set_item(figure("c", &["a", "b"]));
    update(&f.app, card.id, changed, &mut seen).unwrap();
}

#[test]
fn a_window_that_knew_a_purged_card_cannot_write_over_the_next_one() {
    let f = Fixture::new();
    let (open, mut old) = (ViewState::Open, Seen::new());
    for changes in [0, 2] {
        let first = super::create(
            &f.app,
            f.pid,
            None,
            None,
            open,
            figure("old", &[]),
            &mut old,
        );
        let id = first.unwrap().id;
        for _ in 0..changes {
            update(&f.app, id, set_item(figure("older", &[])), &mut old).unwrap();
        }
        delete(&f.app, id).unwrap();
        f.app.store.purge_deleted(i64::MAX).unwrap();
        let mut maker = Seen::new();
        let item = figure("new", &[]);
        let new = super::create(&f.app, f.pid, None, None, open, item, &mut maker).unwrap();
        assert_ne!(new.id, id, "a purged id is not given again");
        let stale = update(&f.app, id, set_item(figure("older", &[])), &mut old);
        assert_eq!(stale.unwrap_err().code, ErrorCode::NotFound);
        update(&f.app, new.id, set_item(figure("newer", &[])), &mut maker).unwrap();
        delete(&f.app, new.id).unwrap();
        f.app.store.purge_deleted(i64::MAX).unwrap();
    }
}

#[test]
fn a_card_made_again_counts_as_changed_only_with_another_item() {
    let f = Fixture::new();
    let output = |text: &str| ViewItem {
        kind: ViewKind::Output,
        ..figure(text, &[])
    };
    let made = |text: &str, seen: &mut Seen| {
        let open = ViewState::Open;
        super::create(&f.app, f.pid, None, None, open, output(text), seen).unwrap()
    };
    let (mut a, mut b) = (Seen::new(), Seen::new());
    let id = made("one", &mut a).id;
    assert_eq!(made("one", &mut b).id, id);
    update(&f.app, id, set_item(output("two")), &mut a).unwrap();
    assert_eq!(made("three", &mut b).id, id);
    let stale = update(&f.app, id, set_item(output("four")), &mut a);
    assert_eq!(stale.unwrap_err().code, ErrorCode::Conflict);
    update(&f.app, id, set_item(output("five")), &mut b).unwrap();
}

#[test]
fn an_edit_from_before_an_erase_is_refused() {
    let f = Fixture::new();
    let head = f.node(None, Role::User, NodeContent::default());
    let (on, open) = (Some(head.id), ViewState::Open);
    let card = create(&f.app, f.pid, on, None, open, figure("new", &["old"]));
    let card = card.unwrap();
    let mut listed = Seen::new();
    list(&f.app, f.pid, &mut listed).unwrap();
    f.app.store.soft_delete_node(head.id).unwrap();
    assert!(f.app.store.erase_chat(head.id).unwrap().is_some());
    for mut seen in [listed, Seen::new()] {
        let stale = update(&f.app, card.id, set_item(card.item.clone()), &mut seen);
        assert_eq!(stale.unwrap_err().code, ErrorCode::Conflict);
    }
    let mut now = Seen::new();
    let views = list(&f.app, f.pid, &mut now).unwrap();
    let kept = views.iter().find(|v| v.id == card.id).unwrap();
    assert!(kept.item.versions.is_empty());
    update(&f.app, card.id, set_item(kept.item.clone()), &mut now).unwrap();

    let restarted = &mut Seen::new();
    f.app.view_changes().clear();
    let stale = update(&f.app, card.id, set_item(card.item), restarted);
    assert_eq!(stale.unwrap_err().code, ErrorCode::Conflict);
}

#[test]
fn a_figure_can_be_changed_when_its_reply_is_deleted() {
    let f = Fixture::new();
    let head = f.node(None, Role::User, NodeContent::default());
    let reply = f.node(Some(head.id), Role::Assistant, NodeContent::default());
    let of = |text: &str, reply: &Node| ViewItem {
        node_id: Some(reply.id),
        ..figure(text, &[])
    };
    let open = ViewState::Open;
    let mut seen = Seen::new();
    let first = of("a", &reply);
    let card = super::create(&f.app, f.pid, None, None, open, first, &mut seen).unwrap();
    f.app.store.soft_delete_node(head.id).unwrap();
    let changed = update(&f.app, card.id, set_item(of("b", &reply)), &mut seen).unwrap();
    assert_eq!(changed.item.text.as_deref(), Some("b"));
    let other = f.node(None, Role::User, NodeContent::default());
    f.app.store.soft_delete_node(other.id).unwrap();
    let moved = update(&f.app, card.id, set_item(of("b", &other)), &mut seen);
    assert_eq!(moved.unwrap_err().code, ErrorCode::NotFound);
}
