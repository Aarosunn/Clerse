use super::*;
use clerse_model::test_support::project;
use clerse_protocol::{ChatRepos, Repo};
use clerse_theme::motion::desktop_asks;

mod asked;
mod lines;
mod missing;

const PILL: &str = "folder-pill";
const ADD: &str = "folder-add";
const POPUP: &str = "folder-popup";

fn repos(paths: &[&str]) -> Vec<Repo> {
    let repo = |path: &&str| Repo {
        path: path.to_string(),
        there: true,
        not_linked: None,
    };
    paths.iter().map(repo).collect()
}

fn chat(paths: &[&str]) -> ChatRepos {
    ChatRepos {
        chat_id: 1,
        repos: repos(paths),
    }
}

fn canvas(
    nodes: Vec<clerse_protocol::Node>,
    lists: Vec<ChatRepos>,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.use_text_system(gpui_platform::headless().text_system());
    cx.update(clerse_theme::fonts::register);
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    let list = Call::RepoList { project_id: 1 };
    m.on_response(&list, Ok(json!(lists)));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    sent(&wb, cx);
    (wb, cx)
}

fn one_chat<'a>(
    paths: &[&str],
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let nodes = vec![node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    canvas(nodes, vec![chat(paths)], cx)
}

fn hears(wb: &Entity<Workbench>, cx: &mut VisualTestContext, paths: &[&str]) {
    let event = Event::ChatReposUpdated { chat: chat(paths) };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(event)));
    draw(cx);
}

fn drawn(cx: &mut VisualTestContext, sel: &'static str) -> bool {
    draw(cx);
    cx.debug_bounds(sel).is_some()
}

fn picks(wb: &Entity<Workbench>, cx: &mut VisualTestContext, folder: fn() -> PickedFolder) {
    wb.update(cx, |t, _| t.folder_picker = folder);
    click_on(cx, ADD);
}

type PickedFolder = Result<Option<String>, String>;

#[gpui::test]
fn the_pill_says_no_repo_one_name_or_how_many_and_tells_the_names(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(&[], cx);
    assert!(drawn(cx, "folder-pill: No repo"));

    hears(&wb, cx, &["/w/api"]);
    assert!(drawn(cx, "folder-pill: api"));
    assert!(!super::tips::hover_shows(cx, PILL, "folder-tip"));

    cx.simulate_mouse_move(point(px(40.), px(900.)), None, Modifiers::default());
    hears(&wb, cx, &["/w/api", "/w/web", "/w/docs"]);
    assert!(drawn(cx, "folder-pill: 3 repos"));
    assert!(super::tips::hover_shows(cx, PILL, "folder-tip"));
    for name in ["folder-tip: api", "folder-tip: web", "folder-tip: docs"] {
        assert!(drawn(cx, name), "{name}");
    }
}

#[gpui::test]
fn a_repo_is_added_and_removed_through_the_popup(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(&["/w/api"], cx);
    let list = Call::RepoList { project_id: 1 };

    click_on(cx, PILL);
    assert!(drawn(cx, POPUP));
    assert_eq!(goes_out(&wb, cx), std::slice::from_ref(&list));
    picks(&wb, cx, || Ok(Some("/w/web".into())));
    opened(cx);
    assert!(!drawn(cx, POPUP), "adding closes it");
    let add = Call::RepoAdd {
        node_id: 1,
        path: "/w/web".into(),
    };
    assert_eq!(goes_out(&wb, cx), [add]);
    assert!(
        drawn(cx, "folder-pill: api"),
        "not before the daemon says so"
    );
    hears(&wb, cx, &["/w/api", "/w/web"]);
    assert!(drawn(cx, "folder-pill: 2 repos"));

    click_on(cx, PILL);
    assert_eq!(goes_out(&wb, cx), [list]);
    click_on(cx, "folder-x: api");
    let remove = Call::RepoRemove {
        node_id: 1,
        path: "/w/api".into(),
    };
    assert_eq!(goes_out(&wb, cx), [remove]);
    hears(&wb, cx, &["/w/web"]);
    assert!(drawn(cx, POPUP), "removing keeps it open");
    assert!(drawn(cx, "folder-pill: web"));
}

#[gpui::test]
fn escape_and_a_click_elsewhere_close_the_popup(cx: &mut TestAppContext) {
    let (_, cx) = one_chat(&["/w/api"], cx);
    click_on(cx, PILL);
    cx.simulate_keystrokes("escape");
    opened(cx);
    assert!(!drawn(cx, POPUP), "Escape");

    click_on(cx, PILL);
    assert!(drawn(cx, POPUP));
    click(cx, point(px(40.), px(900.)));
    opened(cx);
    assert!(!drawn(cx, POPUP), "a click elsewhere");
}

#[gpui::test]
fn the_popup_opens_in_one_frame_with_motion_off(cx: &mut TestAppContext) {
    desktop_asks(true);
    let (wb, cx) = one_chat(&["/w/api"], cx);
    click_on(cx, PILL);
    let whole = cx.debug_bounds(POPUP).expect("open").size.height;
    opened(cx);
    assert_eq!(cx.debug_bounds(POPUP).unwrap().size.height, whole);
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    assert!((f32::from(whole) / zoom - 90.).abs() < 1.5, "{whole}");
}

#[gpui::test]
fn what_is_picked_in_the_empty_box_goes_with_the_first_message(cx: &mut TestAppContext) {
    let (wb, cx) = canvas(vec![], vec![], cx);
    assert!(drawn(cx, "folder-pill: w"), "the workspace's folder");

    click_on(cx, PILL);
    picks(&wb, cx, || Ok(Some("/x/api".into())));
    assert!(drawn(cx, "folder-pill: 2 repos"));
    click_on(cx, PILL);
    click_on(cx, "folder-x: w");
    assert!(drawn(cx, "folder-pill: api"));
    assert_eq!(goes_out(&wb, cx), [], "there is no chat yet");

    cx.simulate_keystrokes("escape");
    opened(cx);
    click_on(cx, "composer-box");
    cx.simulate_input("hi");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let calls = goes_out(&wb, cx);
    let repos: Vec<_> = (calls.iter())
        .filter_map(|call| match call {
            Call::BranchCreate { repos, .. } => Some(repos.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(repos, [Some(vec!["/x/api".to_string()])], "{calls:?}");
}

#[gpui::test]
fn a_folder_picked_after_the_workspace_changed_is_not_added(cx: &mut TestAppContext) {
    let (wb, cx) = canvas(vec![], vec![], cx);
    let other = [project(1, "w"), project(7, "other")];
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&Call::ProjectList {}, Ok(json!(other)));
        });
    });
    click_on(cx, PILL);
    picks(&wb, cx, || Err("no yazi".into()));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.open_project(7);
        });
    });
    cx.simulate_path_prompt_response(|_| Some(vec!["/x/api".into()]));
    cx.run_until_parked();
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.open_project(1);
            let nodes = Call::NodeList { project_id: 1 };
            l.model.on_response(&nodes, Ok(json!([])));
        });
    });
    assert!(drawn(cx, "folder-pill: w"), "nothing was picked");
}

#[gpui::test]
fn a_change_in_the_chats_box_shows_in_its_branch(cx: &mut TestAppContext) {
    let nodes = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        heads_branch(node(3, Some(2), Role::User)),
    ];
    let (wb, cx) = canvas(nodes, vec![chat(&["/w/api", "/w/web"])], cx);
    hears(&wb, cx, &["/w/web"]);
    wb.update_in(cx, |t, w, cx| t.fold(Some(1), w, cx));
    opened(cx);
    assert!(drawn(cx, "folder-pill: web"), "the branch's box");
    assert!(!drawn(cx, "folder-pill: 2 repos"));
    click_on(cx, PILL);
    click_on(cx, "folder-x: web");
    let remove = Call::RepoRemove {
        node_id: 3,
        path: "/w/web".into(),
    };
    assert!(goes_out(&wb, cx).contains(&remove), "a branch changes it");
}

#[gpui::test]
fn seven_repos_scroll_under_the_wheel(cx: &mut TestAppContext) {
    let paths = [
        "/w/one", "/w/two", "/w/three", "/w/four", "/w/five", "/w/six", "/w/seven",
    ];
    let (wb, cx) = one_chat(&paths, cx);
    click_on(cx, PILL);
    opened(cx);
    let list = cx.debug_bounds("folder-list").expect("open");
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    assert!((f32::from(list.size.height) / zoom - 167.5).abs() < 1.5);
    let seventh = |cx: &mut VisualTestContext| cx.debug_bounds("folder-row: seven").unwrap();
    assert!(
        seventh(cx).top() >= list.bottom() - px(1.),
        "below the fold"
    );
    let camera = wb.read_with(cx, |t, _| t.camera);
    cx.simulate_mouse_move(list.center(), None, Modifiers::default());
    cx.simulate_event(gpui::ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-300.))),
        ..Default::default()
    });
    draw(cx);
    assert!(seventh(cx).bottom() <= list.bottom() + px(1.));
    assert_eq!(wb.read_with(cx, |t, _| t.camera), camera, "no pan");
}

#[gpui::test]
fn at_the_least_width_the_row_neither_wraps_nor_overlaps(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(&["/w/a-very-long-repository-name-that-cannot-fit"], cx);
    let narrow = crate::canvas::layout::CHAT_MIN_W;
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.layout = Some(clerse_protocol::CanvasLayout {
            sections: vec![
                crate::canvas::section::Home::new((narrow, 300.), false).layout(1, (0., 0.)),
            ],
            ..Default::default()
        });
        l.dirty = true;
        cx.notify();
    });
    let mut accounts = crate::fixtures::accounts();
    accounts[0].name = "Work account of the Berlin team".into();
    let named = ServerMsg::event(Event::AccountsUpdated { accounts });
    incoming(&wb, cx, Incoming::msg(named));
    opened(cx);
    assert_eq!(wb.read_with(cx, |t, _| t.scene.windows[0].rect.w), narrow);
    let mut at = |s: &'static str| cx.debug_bounds(s).expect(s);
    let row = [
        "composer-attach",
        PILL,
        "composer-context",
        "composer-model",
        "composer-send",
    ];
    let row = row.map(&mut at);
    for pair in row.windows(2) {
        assert!(pair[0].right() <= pair[1].left(), "{pair:?}");
        assert!(pair[1].top() < pair[0].bottom(), "one line: {pair:?}");
    }
    assert!(row[4].right() < at("composer-box").right());
}

#[gpui::test]
fn each_chats_pill_shows_and_changes_its_own_list(cx: &mut TestAppContext) {
    let nodes = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(20, None, Role::User),
        node(21, Some(20), Role::Assistant),
    ];
    let lists = vec![
        chat(&["/w/api"]),
        ChatRepos {
            chat_id: 20,
            repos: repos(&["/w/web"]),
        },
    ];
    let (wb, cx) = canvas(nodes, lists, cx);
    wb.update(cx, |t, cx| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = 0.4;
        t.camera.pan = point(200., 100.);
        cx.notify();
    });
    for (pill, x, node_id, path) in [
        ("folder-pill: web", "folder-x: web", 20, "/w/web"),
        ("folder-pill: api", "folder-x: api", 1, "/w/api"),
    ] {
        click_on(cx, pill);
        click_on(cx, x);
        let remove = Call::RepoRemove {
            node_id,
            path: path.into(),
        };
        assert!(goes_out(&wb, cx).contains(&remove), "{pill}");
        cx.simulate_keystrokes("escape");
        opened(cx);
    }
}

#[gpui::test]
fn a_folder_picked_after_a_chat_has_come_is_not_kept_for_later(cx: &mut TestAppContext) {
    let (wb, cx) = canvas(vec![], vec![], cx);
    click_on(cx, PILL);
    picks(&wb, cx, || Err("no yazi".into()));
    let nodes = Call::NodeList { project_id: 1 };
    let answer = |cx: &mut VisualTestContext, here: serde_json::Value| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.on_response(&nodes, Ok(here));
            });
        });
        cx.run_until_parked();
    };
    answer(cx, json!([node(1, None, Role::User)]));
    cx.simulate_path_prompt_response(|_| Some(vec!["/x/api".into()]));
    cx.run_until_parked();
    answer(cx, json!([]));
    assert!(drawn(cx, "folder-pill: w"), "nothing was picked");
}
