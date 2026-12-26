use super::*;
use clerse_protocol::{CanvasChat, CanvasChats, ProjectId};

type Bench<'a> = (Entity<Workbench>, &'a mut VisualTestContext);

fn change(wb: &Entity<Workbench>, cx: &mut VisualTestContext, f: impl FnOnce(&mut Model)) {
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            f(&mut l.model);
            l.dirty = true;
        });
    });
    cx.run_until_parked();
}

fn stands(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chats: &[(NodeId, ProjectId)]) {
    let chat = |&(chat_id, folder_id): &(NodeId, ProjectId)| CanvasChat {
        chat_id,
        folder_id,
        pinned: false,
        used_at: 0,
    };
    let canvas = CanvasChats {
        project_id: 1,
        chats: chats.iter().map(chat).collect(),
    };
    let told = ServerMsg::event(Event::CanvasChatsUpdated { canvas });
    incoming(wb, cx, Incoming::msg(told));
    draw(cx);
}

fn of_beta() -> Vec<clerse_protocol::Node> {
    let at = |id, parent, role, text: &str| {
        let mut n = said(id, parent, role, text);
        n.project_id = 2;
        n
    };
    vec![
        at(20, None, Role::User, "the guest"),
        at(21, Some(20), Role::Assistant, "its answer"),
        at(30, None, Role::User, "stays in beta"),
    ]
}

fn listed(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    change(wb, cx, |m| {
        let list = Call::NodeList { project_id: 2 };
        m.on_response(&list, Ok(json!(of_beta())));
    });
    draw(cx);
}

fn two_folders(cx: &mut TestAppContext) -> Bench<'_> {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    change(&wb, cx, |m| {
        m.projects.push(Project {
            id: 2,
            path: "/beta".into(),
            name: "beta".into(),
            ..Default::default()
        });
        m.select(Some(2));
    });
    camera_saved(&wb, cx);
    (wb, cx)
}

fn folders(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(WinId, Option<String>)> {
    wb.read_with(cx, |t, _| {
        let all = t.scene.windows.iter().filter(|w| w.is_chat());
        all.map(|w| (w.id, w.folder.clone())).collect()
    })
}

fn view(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (String, Rect) {
    draw(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    draw(cx);
    let camera = wb.read_with(cx, |t, _| format!("{:?}", t.camera));
    (camera, rect_of(wb, cx, 1))
}

#[gpui::test]
fn a_guest_carries_the_name_of_its_folder_and_moves_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = two_folders(cx);
    let before = view(&wb, cx);
    assert!(cx.debug_bounds("chats-folder").is_none());
    stands(&wb, cx, &[(1, 1), (20, 2)]);
    listed(&wb, cx);
    assert_eq!(folders(&wb, cx), [(1, None), (20, Some("beta".into()))]);
    assert_eq!(view(&wb, cx), before);
    change(&wb, cx, |m| m.select(Some(21)));
    assert!(cx.debug_bounds("chats-folder").is_some());
    assert!(cx.debug_bounds("win-folder").is_none());
    wb.update_in(cx, |t, w, cx| t.toggle_expand(20, w, cx));
    view(&wb, cx);
    assert!(cx.debug_bounds("win-folder").is_some());
    wb.update_in(cx, |t, w, cx| t.toggle_expand(20, w, cx));

    change(&wb, cx, |m| m.select(Some(2)));
    let before = view(&wb, cx);
    stands(&wb, cx, &[(1, 1)]);
    assert_eq!(folders(&wb, cx), [(1, None)]);
    assert_eq!(view(&wb, cx), before);
}

#[gpui::test]
fn words_typed_at_a_guest_wait_until_it_stands_here_again(cx: &mut TestAppContext) {
    let (wb, cx) = two_folders(cx);
    stands(&wb, cx, &[(1, 1), (20, 2)]);
    listed(&wb, cx);
    change(&wb, cx, |m| m.select(Some(21)));
    draw(cx);
    wb.update_in(cx, |t, w, cx| w.focus(&t.input.read(cx).focus.clone()));
    cx.simulate_input("not sent yet");
    assert_eq!(box_text(&wb, cx), "not sent yet");
    stands(&wb, cx, &[(1, 1)]);
    assert_eq!(box_text(&wb, cx), "");
    stands(&wb, cx, &[(1, 1), (20, 2)]);
    listed(&wb, cx);
    change(&wb, cx, |m| m.select(Some(21)));
    draw(cx);
    assert_eq!(box_text(&wb, cx), "not sent yet");
}

#[gpui::test]
fn the_list_behind_the_name_brings_a_chat_of_another_folder(cx: &mut TestAppContext) {
    let (wb, cx) = two_folders(cx);
    sent(&wb, cx);
    click_on(cx, "crumb-thread");
    let asked = sent(&wb, cx);
    assert!(asked.contains(&Call::NodeList { project_id: 2 }));
    assert_eq!(wb.read_with(cx, |t, _| t.switcher_away.shown().count()), 0);
    listed(&wb, cx);
    incoming(&wb, cx, Incoming::Nodes(0, vec![]));
    draw(cx);
    let offers = wb.read_with(cx, |t, _| {
        let all = t.switcher_away.shown();
        all.map(|c| (c.chat, c.folder.clone())).collect::<Vec<_>>()
    });
    assert_eq!(offers, [(30, "beta".into()), (20, "beta".into())]);
    click_on(cx, "switcher-row-2");
    let show = Call::CanvasShow {
        project_id: 1,
        node_id: 20,
    };
    let calls = sent_all(&wb, cx);
    assert!(calls.contains(&show), "{calls:?}");
    stands(&wb, cx, &[(1, 1), (20, 2)]);
    listed(&wb, cx);
    let at = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.live_selected());
    assert_eq!(at, Some(21));
}
