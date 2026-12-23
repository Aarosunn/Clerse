use crate::canvas::scene::*;
use crate::markdown::{self, paragraph};
use clerse_protocol::{Account, AccountId, Capabilities, Driver, PermissionMode, ToolKind};

pub fn names() -> &'static [&'static str] {
    &["canvas-1", "canvas-2", "canvas-3", "canvas-4", "canvas-5"]
}

pub fn kind_of(name: &str) -> ToolKind {
    match name {
        "Bash" => ToolKind::Command,
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => ToolKind::Edit,
        "Read" => ToolKind::Read,
        "Grep" | "Glob" => ToolKind::Search,
        "WebFetch" | "WebSearch" => ToolKind::Web,
        "Agent" => ToolKind::Agent,
        "AskUserQuestion" => ToolKind::Question,
        _ => ToolKind::Other,
    }
}

pub fn account(id: AccountId, name: &str) -> Account {
    let claude = [
        ("fable", "Fable 5.2"),
        ("opus", "Opus 5.5"),
        ("sonnet", "Sonnet 5.5"),
        ("haiku", "Haiku 5.5"),
    ];
    Account {
        id,
        driver: Driver::Claude,
        name: name.into(),
        bin: None,
        config_dir: None,
        cli_version: None,
        capabilities: Capabilities {
            modes: vec![PermissionMode::Auto, PermissionMode::Bypass],
            images: true,
            asides: true,
            agents: true,
            ..Default::default()
        },
        auto_asks: false,
        models: models(&claude, &["low", "medium", "high", "xhigh", "max"]),
        older_models: vec![],
    }
}

fn models(list: &[(&str, &str)], efforts: &[&str]) -> Vec<clerse_protocol::Model> {
    (list.iter())
        .map(|(id, name)| clerse_protocol::Model {
            id: (*id).into(),
            name: (*name).into(),
            efforts: efforts.iter().map(|e| (*e).into()).collect(),
        })
        .collect()
}

pub fn accounts() -> Vec<Account> {
    let four = ["low", "medium", "high", "xhigh"];
    let gemini = [
        ("gemini-4-neon", "Gemini 4 Neon"),
        ("gemini-4-hydrogen", "Gemini 4 Hydrogen"),
    ];
    let gpt = [
        ("gpt-5.6-sol", "GPT-5.6 Sol"),
        ("gpt-5.6-terra", "GPT-5.6 Terra"),
    ];
    vec![
        account(1, "Claude"),
        account(2, "Claude 2"),
        Account {
            driver: Driver::Antigravity,
            capabilities: Capabilities {
                modes: vec![PermissionMode::Auto],
                ..Default::default()
            },
            models: models(&gemini, &four),
            ..account(3, "Antigravity")
        },
        Account {
            driver: Driver::Codex,
            models: models(&gpt, &four),
            ..account(4, "Codex")
        },
    ]
}

pub fn all_names() -> Vec<&'static str> {
    let mut v = names().to_vec();
    v.extend(DEV);
    v.extend(perf::PERF);
    v.extend(MENU);
    v.extend(GALLERY);
    v
}

pub const DEV: &[&str] = &[
    "canvas-md",
    "canvas-look",
    "canvas-look-full",
    "splash",
    "canvas-turns",
    "canvas-plan",
    "canvas-progress",
    "canvas-diff",
    "canvas-diff-failed",
    "canvas-resized",
    "canvas-image",
    "canvas-cards",
    "canvas-note",
    "canvas-add-menu",
    "canvas-keys",
    "canvas-views",
    "canvas-moved",
    "canvas-section",
    "canvas-section-moved",
    "canvas-push",
    "canvas-push-after",
    "canvas-card-abroad",
    "canvas-btw",
    "canvas-modes",
    "canvas-expanded",
    "canvas-branches",
    "canvas-changed",
    "canvas-slash",
    "canvas-cleared",
    "canvas-mention",
    "canvas-plus",
    "canvas-tiles",
    "canvas-tiles-waiting",
    "canvas-codex-ask",
    "canvas-codex-ask-open",
    "canvas-claude-edit",
    "canvas-claude-run",
    // It asks to run a command that an `ask` rule of the project's settings wants asked every time.
    "canvas-claude-rule",
    "canvas-codex-run",
    "canvas-folder-question",
    "canvas-codex-secret",
    "canvas-codex",
    "canvas-tiles-column",
    "canvas-tiles-drag",
    "canvas-tiles-views",
    "canvas-agent-tabs",
    "canvas-agent-tabs-full",
    "canvas-agents-any-model",
    "canvas-shell-tabs",
    "canvas-shell-ask",
    "canvas-shell-rights",
    "canvas-other-agent",
    "canvas-description",
    "canvas-attempts",
    "canvas-docked",
    "canvas-l3b",
    "canvas-draft",
    "canvas-chips",
    "picker-accounts",
    "sent-files",
    "canvas-panes",
];

pub const MENU: &[&str] = &[
    "hub-sidebar",
    "hub-sidebar-icons",
    "hub-sidebar-field",
    "hub-sidebar-focus",
    "hub-sidebar-daemon",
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
    "hub-list-filter-open",
    "hub-list-narrow",
    "hub-list-marks",
    "hub-list-keys",
    "hub-list-range",
    "hub-list-cut",
    "hub-list-refused",
    "hub-list-archived",
    "hub-list-undone",
    "hub-list-agents",
    "hub-list-drag",
    "hub-list-dropped",
    "hub-list-new",
    "hub-list-existing",
    "hub-list-restored",
    "hub-waiting",
    "hub-waiting-open",
    "hub-waiting-long",
    "hub-waiting-long-all",
    "hub-waiting-question",
    "hub-waiting-folder",
    "hub-waiting-files",
    "hub-waiting-change",
    "hub-waiting-keys",
    "hub-waiting-empty",
    "hub-settings-daemon",
    "hub-settings-permissions",
    "hub-settings-keys",
    "hub-settings-dropdown",
    "hub-settings-norules",
    "hub-settings-usage",
    "hub-settings-usage-folded",
    "hub-settings-usage-empty",
    "hub-settings-usage-accounts",
    "hub-settings-add-account",
    "hub-settings-rename-account",
    "hub-settings-cost",
    "hub-settings-cost-empty",
    "hub-settings-cost-tokens",
];

const GALLERY: [&str; 5] = [
    "gallery",
    "gallery-menu",
    "gallery-md",
    "gallery-parts",
    "gallery-motion",
];

pub fn gallery_page(name: &str) -> Option<usize> {
    GALLERY.iter().position(|g| *g == name)
}

pub fn views_rows() -> Vec<crate::viewer::CollectionRow> {
    use clerse_protocol::ViewState::{Closed, Minimised, Open};
    [
        ("auth.rs +1", Open),
        ("cargo test", Minimised),
        ("notes", Closed),
    ]
    .into_iter()
    .zip(1..)
    .map(|((name, state), view)| crate::viewer::CollectionRow {
        view,
        name: name.into(),
        state,
        place: None,
        asleep: false,
    })
    .collect()
}

pub fn mention_files() -> Vec<String> {
    [
        "crates/clerse-ui/src/views/input.rs",
        "crates/clerse-ui/src/queue.rs",
        "crates/clerse-ui/src/views/settings.rs",
        "crates/clerse-ui/tests/composer.rs",
        "crates/clerse-daemon/src/store.rs",
        "crates/clerse-daemon/src/permissions.rs",
        "crates/clerse-daemon/tests/timeouts.rs",
        "crates/clerse-protocol/src/lib.rs",
        "docs/spec/SPEC.md",
    ]
    .map(String::from)
    .into()
}

pub fn btw_rows() -> Vec<crate::btw::HistoryRow> {
    let row = |id, question: &str, answer: &str, age: &str, has_branch| crate::btw::HistoryRow {
        id,
        question: question.into(),
        answer: answer.into(),
        failed: false,
        age: age.into(),
        has_branch,
        done: true,
    };
    vec![
        row(
            3,
            "Why a Mutex here?",
            "The pool is shared by every turn, and a turn may start while another one is still writing.",
            "2 min ago",
            false,
        ),
        row(
            2,
            "What does the daemon do on a dropped socket?",
            "It keeps the turn running and replays the events the client missed once it is back. A client that never returns is noticed after a minute.",
            "14 min ago",
            true,
        ),
        row(
            1,
            "Is the order of events guaranteed?",
            "Yes, per chat: each event carries a sequence number.",
            "1 h ago",
            false,
        ),
    ]
}

pub fn carried(name: &str) -> Option<sections::Posed> {
    match name {
        "canvas-tiles-drag" => canvas_tiles(Tiles::Drag).1,
        "canvas-tiles-views" => canvas_tiles(Tiles::Views).1,
        _ => None,
    }
}

pub fn load(name: &str) -> Option<Scene> {
    let mut scene = match name {
        "canvas-1" => canvas_1(),
        "canvas-2" => canvas_2(),
        "canvas-3" => canvas_3(),
        "canvas-4" => canvas_4(),
        "canvas-5" => canvas_5(),
        "canvas-md" => canvas_md(),
        "canvas-turns" => canvas_turns(),
        "canvas-look" => canvas_look(),
        "canvas-look-full" => canvas_look_full(),
        "canvas-cleared" => canvas_cleared(),
        "canvas-plan" => canvas_plan(),
        "canvas-progress" => canvas_progress(),
        "canvas-viewer-min" => canvas_viewer_min(),
        "canvas-diff" => canvas_diff(None),
        "canvas-image" => canvas_image(),
        "canvas-cards" => canvas_cards(),
        "canvas-note" => canvas_note(),
        "canvas-modes" => canvas_modes(),
        "canvas-panes" => canvas_panes(),
        "canvas-add-menu" => canvas_1(),
        "canvas-keys" => canvas_1(),
        "canvas-views" => canvas_1(),
        "canvas-btw" => canvas_1(),
        "canvas-expanded" => as_live(canvas_1()),
        "canvas-slash" => canvas_1(),
        "canvas-mention" => canvas_1(),
        "canvas-plus" => canvas_1(),
        "canvas-draft" => canvas_1(),
        "canvas-chips" => canvas_1(),
        "picker-accounts" => canvas_1(),
        "sent-files" => sent_files(),
        "canvas-description" => canvas_description(),
        "canvas-attempts" => canvas_attempts(false),
        "canvas-docked" => canvas_attempts(true),
        "canvas-l3b" => canvas_l3b(),
        "canvas-diff-failed" => canvas_diff(Some("Edit did not apply \u{b7} Nothing changed")),
        "canvas-resized" => canvas_resized(),
        "canvas-moved" => canvas_moved(),
        "canvas-section" => canvas_section(None),
        "canvas-section-moved" => canvas_section(Some((100., 80.))),
        "canvas-push" => canvas_push(None),
        "canvas-push-after" => canvas_push(Some((40., 220.))),
        "canvas-branches" => canvas_branches(),
        "canvas-changed" => canvas_changed(),
        "canvas-views-window" => views::views_window(views::Look::Three),
        "canvas-views-two" => views::views_window(views::Look::Two),
        "canvas-card-abroad" => canvas_card_abroad(),
        "canvas-views-stack" => views::views_window(views::Look::Stack),
        "canvas-views-lit" => views::views_window(views::Look::Lit),
        "canvas-views-loose" => views::views_window(views::Look::Loose),
        "canvas-agent-tabs" | "canvas-agent-tabs-full" => sides::scene(&sides::model()),
        "canvas-agents-any-model" => sides::scene(&sides::any_model()),
        "canvas-shell-tabs" | "canvas-shell-ask" => sides::scene(&shells::model()),
        "canvas-shell-rights" => sides::scene(&shells::old_rights()),
        "canvas-other-agent" => sides::scene(&sides::other_agent()),
        "canvas-tiles" => canvas_tiles(Tiles::Plain).0,
        "canvas-tiles-waiting" => canvas_tiles(Tiles::Waiting).0,
        "canvas-codex-ask" => canvas_tiles(Tiles::Ask).0,
        "canvas-codex-ask-open" => canvas_tiles(Tiles::AskOpen).0,
        "canvas-claude-edit" => canvas_tiles(Tiles::ClaudeEdit).0,
        "canvas-claude-run" => canvas_tiles(Tiles::ClaudeCommand).0,
        "canvas-claude-rule" => canvas_tiles(Tiles::ClaudeRule).0,
        "canvas-folder-question" => canvas_tiles(Tiles::Folder).0,
        "canvas-codex-run" => canvas_tiles(Tiles::Command).0,
        "canvas-codex-secret" => canvas_tiles(Tiles::Secret).0,
        "canvas-codex" => canvas_codex(),
        "canvas-tiles-column" => canvas_tiles(Tiles::Column).0,
        "canvas-tiles-drag" => canvas_tiles(Tiles::Drag).0,
        "canvas-tiles-views" => canvas_tiles(Tiles::Views).0,
        "splash" => splash(),
        _ => perf::load(name)?,
    };
    name_branches(&mut scene.windows);
    Some(scene)
}

fn splash() -> Scene {
    Scene {
        crumb: vec![crumb("clerse", false, true)],
        sections: vec![],
        windows: vec![],
        links: vec![],
        selected: None,
        views_lit: false,
        zoom_percent: 100,
        inbox: 0,
        minimap: true,
        sample_data: false,
        focus: false,
        expanded: None,
    }
}

pub fn picture(w: u32, h: u32) -> String {
    use base64::Engine;
    let px = |x, y| image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 120]);
    let mut png = std::io::Cursor::new(vec![]);
    image::RgbImage::from_fn(w, h, px)
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("a PNG in memory");
    base64::engine::general_purpose::STANDARD.encode(png.into_inner())
}

pub fn sent_pictures() -> [(clerse_protocol::AttachmentId, String); 3] {
    [
        (1, picture(640, 360)),
        (2, picture(200, 900)),
        (3, "no picture".into()),
    ]
}

mod canvas;
use canvas::*;
mod cards;
use cards::*;
mod chats;
use chats::*;
mod derived;
use derived::*;
pub mod menu;
mod parts;
pub(crate) use parts::*;
mod perf;
pub mod sections;
use sections::*;
pub mod shells;
pub mod sides;
mod views;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_1_is_valid() {
        let s = load("canvas-1").unwrap();
        assert_eq!(s.validate(), Ok(()));
        assert_eq!(s.windows.len(), 10);
    }

    #[test]
    fn canvases_2_to_5_have_their_windows_and_links() {
        for (n, w, l) in [
            ("canvas-2", 14, 2),
            ("canvas-3", 10, 0),
            ("canvas-4", 6, 5),
            ("canvas-5", 9, 2),
        ] {
            let s = load(n).expect(n);
            assert_eq!(s.validate(), Ok(()), "{n}");
            assert_eq!((s.windows.len(), s.links.len()), (w, l), "{n}");
        }
        assert_eq!(names().len(), 5);
    }

    #[test]
    fn each_canvas_main_thread_is_a_chat() {
        for n in ["canvas-1", "canvas-2", "canvas-3", "canvas-4", "canvas-5"] {
            let s = load(n).expect(n);
            let main = (s.windows.iter())
                .find(|w| w.id == 1 && w.kind == WinKind::Thread)
                .expect(n);
            assert!(main.is_chat(), "{n}");
        }
    }

    #[test]
    fn stacks_and_focus_are_recorded() {
        let s = load("canvas-2").unwrap();
        assert_eq!(s.windows.iter().filter(|w| w.stack == Some(1)).count(), 3);
        let f = load("canvas-5").unwrap();
        assert!(f.focus && f.windows.iter().filter(|w| w.dimmed).count() == 8);
    }

    #[test]
    fn every_name_loads_and_validates() {
        for n in names() {
            assert_eq!(load(n).expect(n).validate(), Ok(()), "{n}");
        }
    }

    #[test]
    fn gallery_names_are_listed_and_map_to_pages() {
        assert_eq!(gallery_page("gallery"), Some(0));
        assert_eq!(gallery_page("gallery-menu"), Some(1));
        assert_eq!(gallery_page("canvas-1"), None);
        for n in ["canvas-1", "gallery", "gallery-menu"] {
            assert!(all_names().contains(&n), "{n}");
        }
    }

    #[test]
    fn canvas_md_is_valid_and_parsed() {
        let s = load("canvas-md").unwrap();
        assert_eq!(s.validate(), Ok(()));
        assert!(all_names().contains(&"canvas-md"));
        let Body::Thread { items, .. } = &s
            .windows
            .iter()
            .find(|w| Some(w.id) == s.selected)
            .unwrap()
            .body
        else {
            panic!()
        };
        let Item::Assistant { blocks, .. } = &items[1] else {
            panic!()
        };
        assert!(blocks.len() >= 9, "{blocks:?}");
    }

    #[test]
    fn unknown_name_is_none() {
        assert!(load("nope").is_none());
    }
}
