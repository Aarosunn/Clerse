use super::*;
use clerse_protocol::{CanvasChat, CanvasChats, Driver, ProjectId, RpcError};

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

fn asks(wb: &Entity<Workbench>, cx: &mut VisualTestContext, driver: Driver, at: [i64; 2]) {
    let request = json!({"request_id": format!("r{}", at[1]), "project_id": at[0],
        "node_id": at[1], "driver": driver, "tool_name": "Write", "kind": "edit",
        "input": {"file_path": "/a.txt"}, "allow": "always"});
    let request = serde_json::from_value(request).unwrap();
    change(wb, cx, |m| {
        m.apply(Event::ControlRequest(request));
    });
}

fn always(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: WinId) -> [String; 3] {
    wb.read_with(cx, |t, _| {
        let win = t.scene.windows.iter().find(|w| w.id == id).unwrap();
        let Body::Thread { items, .. } = &win.body else {
            panic!("no thread");
        };
        let mut cards = items.iter().filter_map(|i| match i {
            Item::Permission(p) => Some(p),
            _ => None,
        });
        let card = cards.next().unwrap();
        let always = card.options.iter().find(|o| o.key == "a").unwrap();
        let short = always.short.clone().unwrap_or_default();
        let whole = always.tip.clone().unwrap_or_default();
        assert!(whole.is_empty() || card.details.contains(&whole));
        [always.label.clone(), short, whole]
    })
}

#[gpui::test]
fn always_at_a_guest_names_the_folder_that_gets_the_rule(cx: &mut TestAppContext) {
    let (wb, cx) = two_folders(cx);
    stands(&wb, cx, &[(1, 1), (20, 2)]);
    listed(&wb, cx);
    asks(&wb, cx, Driver::Claude, [1, 2]);
    asks(&wb, cx, Driver::Claude, [2, 21]);
    let reach = "any file, also outside its folder, in all its chats and by their agents, \
                 until removed in the Hub";
    let own = "always allow Write in this project";
    let words = [
        own.into(),
        "always allow Write".into(),
        format!("{own}: {reach}"),
    ];
    assert_eq!(always(&wb, cx, 1), words);
    let at = |folder: &str| {
        let label = format!("always allow Write in {folder}");
        let whole = format!("{label}: {reach}");
        [label, format!("always in {folder}"), whole]
    };
    assert_eq!(always(&wb, cx, 20), at("beta"));

    let mut renamed = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.projects[1].clone());
    renamed.name = "be\u{202e}ta".into();
    let told = ServerMsg::event(Event::ProjectUpdated { project: renamed });
    incoming(&wb, cx, Incoming::msg(told));
    draw(cx);
    assert_eq!(always(&wb, cx, 20), at("be\u{fffd}ta"));
    change(&wb, cx, |m| m.projects.truncate(1));
    assert_eq!(always(&wb, cx, 20), at("another folder"));
    assert_eq!(always(&wb, cx, 1), words);
}

#[gpui::test]
fn always_of_another_cli_names_a_guests_folder_too(cx: &mut TestAppContext) {
    let (wb, cx) = two_folders(cx);
    stands(&wb, cx, &[(1, 1), (20, 2)]);
    listed(&wb, cx);
    asks(&wb, cx, Driver::Codex, [1, 2]);
    asks(&wb, cx, Driver::Codex, [2, 21]);
    assert_eq!(always(&wb, cx, 1)[0], "always, in this project: Write");
    assert_eq!(always(&wb, cx, 20)[0], "always, in beta: Write");
}

#[gpui::test]
fn the_line_at_the_top_names_the_folder_of_the_chat_that_is_shown(cx: &mut TestAppContext) {
    let (wb, cx) = two_folders(cx);
    let top = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let names = t.scene.crumb.iter().map(|c| c.text.clone());
            names.take(2).collect::<Vec<_>>()
        })
    };
    stands(&wb, cx, &[(1, 1), (20, 2)]);
    listed(&wb, cx);
    let own = top(cx);
    assert_eq!(own.len(), 2);
    assert_ne!(own[0], "beta");
    change(&wb, cx, |m| m.select(Some(21)));
    assert_eq!(top(cx), ["beta", "the guest"]);
    change(&wb, cx, |m| m.select(Some(2)));
    assert_eq!(top(cx), own);
}

#[gpui::test]
fn the_question_about_a_folders_settings_names_a_guests_folder(cx: &mut TestAppContext) {
    let says = [
        (Driver::Claude, "has its own Claude settings"),
        (
            Driver::Antigravity,
            "has files that Antigravity reads by itself",
        ),
    ];
    for (driver, says) in says {
        let (wb, cx) = two_folders(cx);
        stands(&wb, cx, &[(1, 1), (20, 2)]);
        listed(&wb, cx);
        for (project_id, node_id) in [(1, 2), (2, 21)] {
            let send = Call::TurnSend {
                node_id,
                prompt: "go".into(),
                options: Default::default(),
                attachments: vec![],
                goes_on: true,
            };
            let record = json!({"project_id": project_id, "driver": driver, "seen": "x",
                "files": [".mcp.json"], "found": [], "problems": []});
            change(&wb, cx, |m| {
                let get = m.on_response(&send, Err(RpcError::folder_question(driver, "ask")));
                m.on_response(&get[0], Ok(record));
            });
        }
        let shown = wb.read_with(cx, |t, _| {
            [1, 20].map(|id| {
                let win = t.scene.windows.iter().find(|w| w.id == id).unwrap();
                let Body::Thread { items, .. } = &win.body else {
                    panic!("no thread");
                };
                let title = |i: &Item| match i {
                    Item::Folder(f, guests, _) => {
                        Some(crate::derive::folder_title(f.driver, guests.as_deref()))
                    }
                    _ => None,
                };
                items.iter().find_map(title).expect("the card")
            })
        });
        assert_eq!(
            shown,
            ["This folder", "beta"].map(|f| format!("{f} {says}"))
        );
    }
}
