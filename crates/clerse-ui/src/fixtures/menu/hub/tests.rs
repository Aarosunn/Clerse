use super::*;
use crate::hub::model::{Overlay, SideItem};

fn sidebar(n: &str) -> crate::hub::model::Sidebar {
    let sc = load(n).unwrap();
    assert_eq!(sc.validate(), Ok(()), "{n}");
    sc.screen.unwrap().shell.sidebar
}

#[test]
fn the_fixtures_show_the_previews_sidebar() {
    let sb = sidebar("hub-sidebar");
    let counts: Vec<(&str, Option<u32>)> = sb
        .collections
        .iter()
        .map(|r| (r.label.as_str(), r.count))
        .collect();
    assert_eq!(
        counts,
        [
            ("Inbox", Some(3)),
            ("Clerse", Some(3)),
            ("Desktop", Some(3)),
            ("School", Some(1)),
            ("Career", Some(1)),
            ("Learning", Some(2)),
        ]
    );
    assert_eq!(sb.nav[1].count, Some(4), "Archive");
    assert_eq!(sb.waiting.count, Some(6));
    assert_eq!(sb.daemon_detail, "13 canvases, 81 chats");
    assert!(sidebar("hub-sidebar-icons").collapsed);
    assert_eq!(sidebar("hub-sidebar-daemon").focus, Some(SideItem::Daemon));
    assert_eq!(
        sidebar("hub-sidebar-field").name_field.as_deref(),
        Some("Reading")
    );
    assert_eq!(
        sidebar("hub-sidebar-focus").focus,
        Some(SideItem::Collection(1))
    );
    for n in [
        "hub-sidebar",
        "hub-sidebar-icons",
        "hub-sidebar-field",
        "hub-sidebar-focus",
    ] {
        assert!(crate::fixtures::all_names().contains(&n), "{n}");
    }
}

fn home(n: &str) -> crate::hub::model::Home {
    let sc = load(n).unwrap();
    assert_eq!(sc.validate(), Ok(()), "{n}");
    sc.screen.unwrap().main
}

/// The H6 fixtures: the six requests soonest first, the first open with its bar at 41 of
/// 60 s; the script open and capped; the keys sheet; the empty sheet.
#[test]
fn the_waiting_fixtures_show_the_previews_requests() {
    let w = |n: &str| {
        let sc = load(n).unwrap();
        assert_eq!(sc.validate(), Ok(()), "{n}");
        assert!(crate::fixtures::all_names().contains(&n), "{n}");
        match sc.overlay {
            Some(Overlay::Waiting(w)) => *w,
            o => panic!("{n}: {o:?}"),
        }
    };
    let list = w("hub-waiting");
    let rows: Vec<(&str, &str)> = list
        .rows
        .iter()
        .map(|r| (r.text.as_str(), r.clock.as_deref().unwrap()))
        .collect();
    assert_eq!(
        rows,
        [
            ("cargo clippy -p clerse-daemon -- -D warnings", "0:41"),
            (
                "cd crates/clerse-daemon && cargo test --lib permissions -- --nocapture 2>&1 \
                 | tee /tmp/perm.log | grep -E \"FAILED|panicked\" ; echo exit=$?",
                "1:06"
            ),
            ("~/.config/…/BatteryIndicator.qml", "2:30"),
            ("cd ~/Dev/Projects/Clerse", "3:10"),
            ("Where should always-allow rules live?", "3:20"),
            ("wiki.hyprland.org/…/Binds", "4:05"),
        ]
    );
    let bar = list.rows[0].open.as_ref().unwrap().bar.clone().unwrap();
    assert!((bar.fraction - 41. / 60.).abs() < 1e-4);
    assert_eq!(list.rows[0].place, "clerse / Permission timeouts");
    let waits = w("hub-waiting-question").rows.pop().unwrap();
    assert_eq!(waits.text, "Where should always-allow rules live?");
    assert_eq!((waits.clock, waits.open.unwrap().bar), (None, None));
    let open = w("hub-waiting-open");
    let o = open.rows[3].open.as_ref().unwrap();
    assert!(o.code.numbered && !o.code.expanded);
    assert_eq!(o.code.lines.len(), 10);
    assert_eq!(open.rows[3].tag.as_deref(), Some("10 lines"));
    w("hub-waiting-keys");
    assert!(load("hub-waiting-keys").unwrap().keys.is_some());
    let empty = w("hub-waiting-empty");
    assert_eq!(
        (empty.rows.len(), empty.count, empty.empty.as_deref()),
        (0, None, Some("Nothing waiting"))
    );
}

/// The H3 fixtures draw the preview's list: its groups, its "Last active" texts, a waiting
/// and two running pills (counted from the fixture's clock), and each other state.
#[test]
fn the_list_fixtures_show_the_previews_list() {
    let h = home("hub-list");
    let groups: Vec<(String, u32)> = h
        .table
        .groups
        .iter()
        .filter_map(|g| g.header.clone())
        .collect();
    assert_eq!(
        groups,
        [
            ("Today".to_string(), 6),
            ("This week".into(), 3),
            ("Earlier".into(), 4)
        ]
    );
    let rows: Vec<(&str, &str, &str, Option<&str>)> = h
        .table
        .rows()
        .map(|r| {
            (
                r.name.as_str(),
                r.collection.as_str(),
                r.last_active.as_str(),
                r.status.as_ref().map(|s| s.1.as_str()),
            )
        })
        .collect();
    assert_eq!(
        rows[0],
        ("clerse", "Clerse", "4 min ago", Some("waiting 30 s"))
    );
    assert_eq!(rows[1].3, Some("running 12:00"));
    assert_eq!(rows[2].3, Some("running 20:00"));
    let last: Vec<&str> = rows.iter().map(|r| r.2).collect();
    assert_eq!(
        last,
        [
            "4 min ago",
            "12 min ago",
            "20 min ago",
            "1 h ago",
            "3 h ago",
            "today 9:12",
            "yesterday",
            "yesterday",
            "2 days ago",
            "Nov 25",
            "Nov 24",
            "Nov 20",
            "Nov 19"
        ]
    );
    let c = home("hub-list-collection");
    assert_eq!(
        (c.title.as_str(), c.folder, c.table.collection),
        ("Clerse", true, false)
    );
    assert_eq!(c.table.rows().count(), 3);
    let a = home("hub-list-archive");
    assert_eq!((a.title.as_str(), a.table.rows().count()), ("Archive", 4));
    let e = home("hub-list-empty");
    assert_eq!(e.empty.unwrap().message, "No canvases yet");
    let f = home("hub-list-filter");
    let names: Vec<&str> = f.table.rows().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        ["eecs482-p3-pager", "eecs482-p4-fs", "gitoxide-worktrees"]
    );
    let m = home("hub-list-marks");
    let looks: Vec<(bool, bool, bool)> = m
        .table
        .rows()
        .take(4)
        .map(|r| (r.cut, r.marked, r.cursor))
        .collect();
    assert_eq!(
        looks,
        [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (false, false, true)
        ]
    );
    for n in [
        "hub-list",
        "hub-list-collection",
        "hub-list-archive",
        "hub-list-empty",
        "hub-list-no-daemon",
        "hub-list-no-daemon-file",
        "hub-list-no-daemon-copy",
        "hub-list-no-daemon-rows",
        "hub-list-put-aside",
        "hub-list-starting",
        "hub-list-old-daemon",
        "hub-list-old-daemon-rows",
        "hub-list-newer-daemon",
        "hub-list-old-window",
        "hub-list-filter",
        "hub-list-narrow",
        "hub-list-marks",
    ] {
        assert!(crate::fixtures::all_names().contains(&n), "{n}");
        assert_eq!(load(n).unwrap().validate(), Ok(()), "{n}");
    }
}

/// The H4a fixtures reach the preview's states (`docs/artifact/index.html`): its position,
/// extras and toast, and the rows marked or cut. When every `d d` target is refused the marks
/// stay; when some are archived they clear. Where the preview's cursor keeps its row number
/// after `d d` ("6 of 11"), ours stays on its canvas ("4 of 11").
#[test]
fn the_marking_fixtures_reach_the_previews_states() {
    let state = |n: &str| {
        let sc = load(n).unwrap();
        assert_eq!(sc.validate(), Ok(()), "{n}");
        assert!(crate::fixtures::all_names().contains(&n), "{n}");
        let st = sc.screen.unwrap().shell.status;
        (st.position, st.extra, sc.toast.map(|t| t.text))
    };
    let s = |t: &str| t.to_string();
    assert_eq!(
        state("hub-list-range"),
        (s("5 of 13"), s("Range · 4 marked"), None)
    );
    assert_eq!(
        state("hub-list-cut"),
        (
            s("5 of 13"),
            s("4 cut"),
            Some(s("Cut 4 canvases: go to a collection and press p"))
        )
    );
    assert_eq!(
        state("hub-list-refused"),
        (
            s("4 of 13"),
            s("3 marked"),
            Some(s("Chat is running, can't archive"))
        )
    );
    assert_eq!(
        state("hub-list-archived"),
        (
            s("4 of 11"),
            s(""),
            Some(s("Archived 2 canvases, 1 running kept"))
        )
    );
    assert_eq!(
        state("hub-list-undone"),
        (s("5 of 13"), s(""), Some(s("Undid: archive 1 canvas")))
    );
    assert_eq!(state("hub-list-drag"), (s("6 of 13"), s("2 marked"), None));
    assert_eq!(
        state("hub-list-dropped"),
        (s("6 of 13"), s(""), Some(s("Moved 2 canvases to Learning")))
    );
    let rows = |n: &str, f: fn(&crate::hub::model::WsRow) -> bool| -> Vec<String> {
        home(n)
            .table
            .rows()
            .filter(|r| f(r))
            .map(|r| r.name.clone())
            .collect()
    };
    assert_eq!(
        rows("hub-list-range", |r| r.marked),
        [
            "quickshell-bar",
            "eecs482-p3-pager",
            "nvim-config",
            "dotfiles"
        ]
    );
    assert_eq!(
        rows("hub-list-cut", |r| r.cut),
        [
            "quickshell-bar",
            "eecs482-p3-pager",
            "nvim-config",
            "dotfiles"
        ]
    );
    let archived = rows("hub-list-archived", |_| true);
    assert!(
        !archived
            .iter()
            .any(|n| n == "nvim-config" || n == "dotfiles")
    );
}
