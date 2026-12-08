//! menu-1, misc-6 and misc-7 as data, transcribed from design/menu/*.png and design/misc/*.png
//! (menu-2, menu-3, misc-5 and canvas-3 mockups removed 2026-12-07; in git history). The H1 port
//! batch took out what menu.js does not have: the misc-5 palette and menu-4 Organize fixtures,
//! and menu-1's Suggested cards, filter chips and details card.
//! The shell and the workspace rows are built once; each screen applies its own differences
//! (current sidebar row, view switch, status line) on top.

use crate::canvas::scene::{Dot, Span};
use crate::hub::model::*;

pub fn load(name: &str) -> Option<MenuScene> {
    // "<name>-collapsed": the same screen with the sidebar collapsed (shots; not in the gallery).
    if let Some(base) = name.strip_suffix("-collapsed") {
        let mut sc = load(base)?;
        sc.screen.as_mut()?.shell.sidebar.collapsed = true;
        return Some(sc);
    }
    if let Some(sc) = hub::load(name) {
        return Some(sc);
    }
    let screen = |shell, main, side| MenuScene {
        backdrop: Backdrop::None,
        screen: Some(Screen { shell, main, side }),
        overlay: None,
        toast: None,
    };
    let overlay = |backdrop, o| MenuScene {
        backdrop,
        screen: None,
        overlay: Some(o),
        toast: None,
    };
    Some(match name {
        "menu-1" => screen(
            shell(
                Some("Recent"),
                status("Recent", "1 of 13", "Sorted by last active", &MENU1_HINTS),
            ),
            Main::Home(home()),
            None,
        ),
        "misc-6" => {
            // H2b review: Waiting is never the current row (hub-spec 2), so no row is here.
            let mut sh = shell(
                None,
                status(
                    "Waiting on you",
                    "1 of 4",
                    "Sorted by time left",
                    &[("j k", "move"), ("y a n", "decide"), ("↵", "open")],
                ),
            );
            sh.top.search_placeholder = s("Search requests");
            // The inbox shows 4 where the other screens show 1.
            if let Some(n) = sh
                .sidebar
                .nav
                .iter_mut()
                .find(|n| n.label == "Waiting on you")
            {
                n.count = Some(4);
            }
            screen(sh, Main::Inbox(inbox()), Some(Side::Request(request())))
        }
        "misc-7" => overlay(Backdrop::Menu1, Overlay::Settings(Box::new(settings()))),
        _ => return None,
    })
}

// ---- small constructors -----------------------------------------------------------------------

fn s(x: &str) -> String {
    x.to_string()
}

fn t(x: &str) -> Span {
    Span::plain(x)
}

fn c(x: &str) -> Span {
    Span::plain(x).code()
}

fn btn(key: &str, label: &str, style: BtnStyle) -> Btn {
    Btn {
        key: s(key),
        label: s(label),
        style,
    }
}

fn hint(keys: &str, label: &str) -> Hint {
    Hint {
        keys: s(keys),
        label: s(label),
    }
}

fn head(label: &str, count: u32) -> Head {
    Head {
        label: s(label),
        count: Some(count),
        unit: None,
    }
}

fn head_unit(label: &str, count: u32, unit: &str) -> Head {
    Head {
        unit: Some(s(unit)),
        ..head(label, count)
    }
}

fn counted(label: &str, count: u32, glyph: Option<Glyph>, selected: bool) -> Chip {
    Chip {
        label: s(label),
        count: Some(count),
        glyph,
        selected,
    }
}

fn file(glyph: Glyph, name: &str, hint: Option<&str>, meta: RowMeta) -> FileRow {
    FileRow {
        glyph,
        name: s(name),
        hint: hint.map(s),
        meta,
    }
}

fn nav(glyph: Glyph, label: &str, count: Option<u32>) -> NavRow {
    NavRow {
        glyph,
        label: s(label),
        count,
        alert: false,
        current: false,
    }
}

fn status(location: &str, position: &str, extra: &str, hints: &[(&str, &str)]) -> StatusLine {
    StatusLine {
        location: s(location),
        position: s(position),
        extra: s(extra),
        hints: hints.iter().map(|(k, l)| hint(k, l)).collect(),
    }
}

const MENU1_HINTS: [(&str, &str); 4] = [
    ("j k", "move"),
    ("↵", "open"),
    ("space", "mark"),
    ("/", "filter"),
];

// ---- shell ------------------------------------------------------------------------------------

/// The top bar and sidebar every menu screen shares. `current` is the label of the grey-pill row
/// (a nav row or a collection).
fn shell(current: Option<&str>, status: StatusLine) -> Shell {
    let mut waiting = nav(Glyph::Alert, "Waiting on you", Some(1));
    waiting.alert = true;
    let mut sidebar = Sidebar {
        new_label: s("New"),
        // menu.js `NAV`: Recent (no count) and Archive (H1 cut Home, Starred, Running, Trash).
        nav: vec![
            nav(Glyph::Clock, "Recent", None),
            nav(Glyph::Archive, "Archive", Some(4)),
        ],
        collections_header: s("Collections"),
        collections: [
            ("Clerse", 3),
            ("Desktop", 3),
            ("School", 1),
            ("Career", 1),
            ("Learning", 2),
            ("Unsorted", 3),
        ]
        .iter()
        .map(|(n, k)| nav(Glyph::Folder, n, Some(*k)))
        .collect(),
        add_collection: s("New collection"),
        name_field: None,
        waiting,
        canvas_label: s("Canvas"),
        canvas_off: false,
        collapsed: false,
        wide_anyway: false,
        focus: None,
        daemon: s("Daemon running"),
        daemon_detail: s("13 workspaces, 81 chats"),
    };
    for n in sidebar
        .nav
        .iter_mut()
        .chain(sidebar.collections.iter_mut())
        .chain(std::iter::once(&mut sidebar.waiting))
    {
        n.current = Some(n.label.as_str()) == current;
    }
    // The current collection's folder is drawn open.
    for n in sidebar.collections.iter_mut().filter(|n| n.current) {
        n.glyph = Glyph::FolderOpen;
    }
    Shell {
        // The `/` filter (the ctrl-k palette went in H1).
        top: TopBar {
            search_placeholder: s("Search Recent"),
            filter: None,
            search_key: Some(s("/")),
            live: 4,
        },
        sidebar,
        status,
    }
}

mod hub;
mod screens;
use screens::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::all_names;

    const NAMES: [&str; 3] = ["menu-1", "misc-6", "misc-7"];

    fn scene(n: &str) -> MenuScene {
        load(n).unwrap_or_else(|| panic!("{n}"))
    }

    fn main_of(n: &str) -> Main {
        scene(n).screen.unwrap().main
    }

    #[test]
    fn all_validate_and_are_listed() {
        for n in NAMES {
            assert_eq!(scene(n).validate(), Ok(()), "{n}");
            assert!(all_names().contains(&n), "{n}");
        }
        assert!(load("menu-9").is_none());
    }

    #[test]
    fn the_cursor_is_the_one_the_mockup_shows() {
        for (n, want) in [
            ("menu-1", "clerse"),
            ("misc-6", "cargo clippy -p clerse-daemon -- -D warnings"),
            ("misc-7", "Approval timeout"),
        ] {
            assert_eq!(scene(n).cursors(), [want], "{n}");
        }
    }

    #[test]
    fn overlays_name_their_backdrop() {
        assert_eq!(scene("misc-7").backdrop, Backdrop::Menu1);
        assert_eq!(scene("menu-1").backdrop, Backdrop::None);
    }

    #[test]
    fn thirteen_workspaces_in_the_home_table() {
        let Main::Home(h) = main_of("menu-1") else {
            panic!()
        };
        assert_eq!(h.table.rows().count(), 13);
        assert_eq!(h.table_head.count, Some(13));
    }

    #[test]
    fn sidebar_collection_counts_match_the_workspace_table() {
        let sc = scene("menu-1");
        let Main::Home(h) = &sc.screen.as_ref().unwrap().main else {
            panic!()
        };
        for col in &sc.screen.as_ref().unwrap().shell.sidebar.collections {
            let n = h.table.rows().filter(|r| r.collection == col.label).count();
            assert_eq!(Some(n as u32), col.count, "{}", col.label);
        }
    }

    #[test]
    fn inbox_counts() {
        let Main::Inbox(i) = main_of("misc-6") else {
            panic!()
        };
        assert_eq!((i.pending.len(), i.decided.len()), (4, 6));
        let sc = scene("misc-6");
        let Some(Side::Request(r)) = sc.screen.unwrap().side else {
            panic!()
        };
        assert_eq!((r.changes.len(), r.earlier.len()), (2, 3));
        assert!((r.fraction - 0.683).abs() < 0.01);
    }

    #[test]
    fn settings_slider_sits_at_sixty() {
        let Some(Overlay::Settings(s)) = scene("misc-7").overlay else {
            panic!()
        };
        let Page::Permissions(p) = s.page else {
            panic!()
        };
        assert!((p.timeout.fraction() - 0.4545).abs() < 0.001);
        assert_eq!(p.toggles.iter().filter(|t| t.on).count(), 3);
    }

    #[test]
    fn validate_rejects_a_second_cursor() {
        let mut sc = scene("menu-1");
        let Some(Screen {
            main: Main::Home(h),
            ..
        }) = &mut sc.screen
        else {
            panic!()
        };
        h.table.groups[0].rows[1].cursor = true;
        assert!(sc.validate().is_err());
    }
}
