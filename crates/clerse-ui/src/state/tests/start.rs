//! The app opens the folder it is started in (ADR 0034).
use super::*;

fn add(path: &str) -> Call {
    Call::ProjectAdd {
        path: path.into(),
        collection_id: None,
    }
}

fn started(folder: &str) -> Model {
    let mut m = Model::new(folder);
    m.start_in_folder(folder.into());
    m
}

/// The daemon has these workspaces and answers the start in `path` with `opened`: the calls that
/// open it.
fn answered(m: &mut Model, path: &str, known: Value, opened: Project) -> Vec<Call> {
    let calls = m.on_connected();
    assert!(calls.contains(&add(path)), "{calls:?}");
    assert_eq!(m.on_response(&Call::ProjectList {}, Ok(known)), vec![]);
    assert_eq!(m.project, None, "no other workspace on the way");
    m.on_response(&add(path), Ok(json!(opened)))
}

fn loaded(m: &mut Model, project_id: ProjectId, nodes: Vec<Node>) {
    m.on_response(&Call::NodeList { project_id }, Ok(json!(nodes)));
    assert!(!m.ready(), "its canvas is still to come");
    m.on_response(&Call::CanvasGet { project_id }, Ok(json!(null)));
    assert!(m.ready());
}

#[test]
fn a_known_folder_opens_its_canvas() {
    let mut m = started("/tmp/b");
    let list = json!([project(1, "a"), project(2, "b")]);
    let calls = answered(&mut m, "/tmp/b", list, project(2, "b"));
    assert!(calls.contains(&Call::EventsSubscribe { project_id: 2 }));
    assert!(!calls.contains(&Call::NodeList { project_id: 1 }));
    let mut n = node(7, None, Role::User);
    n.project_id = 2;
    loaded(&mut m, 2, vec![n]);
    assert_eq!((m.view, m.project), (View::Canvas, Some(2)));
    assert_eq!((m.selected, m.mode), (Some(7), Mode::Normal));
    assert_eq!(m.projects.len(), 2);
    // A connection that comes back opens the workspace that is open, not the folder again.
    m.on_disconnected("test");
    assert!(!m.on_connected().contains(&add("/tmp/b")));
}

#[test]
fn a_new_folder_is_added_and_its_text_box_has_the_keys() {
    let mut m = started("/tmp/new");
    answered(
        &mut m,
        "/tmp/new",
        json!([project(1, "a")]),
        project(2, "new"),
    );
    loaded(&mut m, 2, vec![]);
    assert_eq!((m.view, m.project), (View::Canvas, Some(2)));
    assert_eq!(m.mode, Mode::Insert);
    let ids: Vec<_> = m.projects.iter().map(|p| p.id).collect();
    assert_eq!(ids, [1, 2]);
}

#[test]
fn two_apps_in_two_folders_open_one_each() {
    let (mut a, mut b) = (started("/tmp/a"), started("/tmp/b"));
    answered(&mut a, "/tmp/a", json!([]), project(1, "a"));
    answered(&mut b, "/tmp/b", json!([project(1, "a")]), project(2, "b"));
    // What the other one added is news here, not a reason to go there.
    a.apply(Event::ProjectUpdated {
        project: project(2, "b"),
    });
    loaded(&mut a, 1, vec![]);
    loaded(&mut b, 2, vec![]);
    assert_eq!((a.project, b.project), (Some(1), Some(2)));
    assert_eq!((a.projects.len(), b.projects.len()), (2, 2));
}

#[test]
fn a_folder_removed_since_the_start_leads_home_which_says_so() {
    let mut m = started("/tmp/gone");
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
    let gone = RpcError::new(ErrorCode::BadRequest, "/tmp/gone: no such folder");
    let calls = m.on_response(&add("/tmp/gone"), Err(gone));
    assert!(m.ready());
    assert_eq!((m.view, m.mode), (View::Menu, Mode::Normal));
    let toast = m.menu.toast_text().unwrap();
    assert!(toast.contains("/tmp/gone: no such folder"), "{toast}");
    // Home loads as it does when it opens.
    assert!(calls.contains(&Call::CollectionList {}));
    let calls = m.on_response(&Call::ProjectList {}, Ok(json!([project(1, "a")])));
    assert!(calls.contains(&Call::NodeList { project_id: 1 }));
}

/// No daemon, or one that goes before it answers: the folder is asked for again.
#[test]
fn the_folder_is_opened_once_a_daemon_is_there() {
    let mut m = started("/tmp/a");
    assert!(!m.ready());
    m.on_unreachable(NoDaemon::Down("no room".into()));
    assert!(m.ready(), "the canvas says why");
    assert_eq!(m.view, View::Canvas);
    m.on_connected();
    m.on_lost(1, &add("/tmp/a"));
    m.on_disconnected("test");
    answered(&mut m, "/tmp/a", json!([]), project(1, "a"));
    loaded(&mut m, 1, vec![]);
    assert_eq!(m.project, Some(1));
}

/// The splash was skipped and Home opened before the answer: it stays, with every workspace.
#[test]
fn home_opened_meanwhile_stays() {
    let mut m = started("/tmp/b");
    m.on_connected();
    m.key("tab");
    let list = json!([project(1, "a"), project(2, "b")]);
    let calls = m.on_response(&Call::ProjectList {}, Ok(list));
    assert!(calls.contains(&Call::NodeList { project_id: 1 }));
    m.on_response(&add("/tmp/b"), Ok(json!(project(2, "b"))));
    loaded(&mut m, 2, vec![]);
    assert_eq!((m.view, m.project), (View::Menu, Some(2)));
    assert_eq!(m.mode, Mode::Normal);
}
