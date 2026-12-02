use super::*;

// ---- palette --------------------------------------------------------------------------------

#[test]
fn every_palette_command_does_something() {
    let l = live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))]);
    for (i, c) in COMMANDS.iter().enumerate() {
        // Start away from a screen command's target, so the move shows.
        let start = match c.cmd {
            Cmd::Screen(MenuScreen::Home) => MenuScreen::Inbox,
            _ => MenuScreen::Home,
        };
        let mut st = MenuState::new(start);
        key(&mut st, &l, ":");
        st.row = i;
        let before = st.clone();
        let act = key(&mut st, &l, "enter");
        // (Home's list keys change the sort or open a filter: `ui`.)
        let changed =
            st.screen != before.screen || st.layer == Layer::Settings || st.ui != before.ui;
        assert!(act.is_some() || changed, "{}", c.label);
        assert_ne!(st.layer, Layer::Palette, "{}", c.label);
    }
}

#[test]
fn palette_filters_runs_and_shows_only_real_commands() {
    let l = live(vec![(project(1, "p", 0), vec![])]);
    let mut st = MenuState::default();
    keys(&mut st, &l, &[":", "z", "o", "o", "m"]);
    let sc = scene(&l, &st);
    assert_eq!(sc.validate(), Ok(()));
    assert_eq!(sc.backdrop, Backdrop::Live);
    let Some(Overlay::Palette(p)) = &sc.overlay else {
        panic!()
    };
    let labels: Vec<_> = p
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        .map(|r| r.label.as_str())
        .collect();
    assert_eq!(labels, ["Zoom in", "Zoom out", "Reset zoom"]);
    assert_eq!(p.matches, 3);
    // The screen behind has no cursor: the palette holds it.
    assert_eq!(sc.cursors(), ["Zoom in"]);
    keys(&mut st, &l, &["down"]);
    assert_eq!(key(&mut st, &l, "enter"), Some(Action::Run(&["-"])));
    assert_eq!(st.layer, Layer::None);
    // Nothing the daemon cannot do: no slash commands, attach, or the unbound `g b`.
    let all: Vec<&str> = COMMANDS.iter().map(|c| c.label).collect();
    for banned in ["/review", "Attach", "Browse files", "branch map", "Rerun"] {
        assert!(all.iter().all(|l| !l.contains(banned)), "{banned}");
    }
    assert!(COMMANDS.iter().all(|c| c.caps != ["g", "b"]));
}

#[test]
fn a_resolved_request_is_never_answered_by_a_key_meant_for_it() {
    let mut l = live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))]);
    let mut second = req("r2", 1, 2, "Bash", json!({"command": "b"}));
    second.deadline_ms += 1;
    l.pending = vec![req("r1", 1, 2, "Bash", json!({"command": "a"})), second];
    // The palette's "Waiting on you" pins the request under the cursor.
    let mut st = MenuState::default();
    keys(&mut st, &l, &[":", "w", "a", "i", "t", "enter"]);
    assert_eq!(
        (st.screen, st.request.as_deref()),
        (MenuScreen::Inbox, Some("r1"))
    );
    // r1 times out before y lands: y answers nothing and pins r2, the one now shown.
    l.pending.remove(0);
    assert_eq!(key(&mut st, &l, "y"), None);
    assert!(st.held.is_empty());
    assert_eq!(st.request.as_deref(), Some("r2"));
    // A reason typed for r2 is dropped if r2 resolves before Enter.
    keys(&mut st, &l, &["N", "n", "o"]);
    l.pending.clear();
    l.pending
        .push(req("r3", 1, 2, "Bash", json!({"command": "c"})));
    assert_eq!(key(&mut st, &l, "enter"), None);
    assert!(st.held.is_empty());
}

#[test]
fn changes_list_only_finished_edits() {
    let mut ns = turn(1, None, "go", NOW);
    ns[1].content.tools = vec![
        tool(
            "Edit",
            json!({"file_path": "/r/done.rs", "old_string": "a", "new_string": "b"}),
            Some("ok"),
        ),
        // The Write waiting for this approval: no result yet.
        tool(
            "Write",
            json!({"file_path": "/r/new.rs", "content": "x"}),
            None,
        ),
    ];
    let l = Live {
        pending: vec![req("r", 1, 2, "Write", json!({"file_path": "/r/new.rs"}))],
        ..live(vec![(project(1, "p", 0), ns)])
    };
    let s = screen_of(&l, &MenuState::new(MenuScreen::Inbox));
    let Some(Side::Request(r)) = s.side else {
        panic!()
    };
    let names: Vec<_> = r.changes.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["/r/done.rs"]);
}
