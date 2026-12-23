//! Canned scenes with the mockups' sample data, for `clerse --fixture <name>`.

use crate::canvas::scene::*;
use crate::markdown::{self, paragraph};
use clerse_protocol::{Account, AccountId, Capabilities, Driver, PermissionMode, ToolKind};

pub fn names() -> &'static [&'static str] {
    &["canvas-1", "canvas-2", "canvas-3", "canvas-4", "canvas-5"]
}

/// What the Claude tool `name` does, for sample tool calls (the daemon says it for real ones).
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

/// A Claude account with the daemon's four models and both permission modes, that takes images, side
/// questions and agents; no other ability is given. For scenes and tests.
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

/// The UX page's four accounts (index.html `ACCTS`), whose picker the scene fixtures show.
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

/// Every valid `--fixture` name: scenes plus the theme gallery pages.
pub fn all_names() -> Vec<&'static str> {
    let mut v = names().to_vec();
    v.extend(DEV);
    v.extend(perf::PERF);
    v.extend(MENU);
    v.extend(GALLERY);
    v
}

/// Dev-only canvas fixtures (not mockups): `canvas-md` shows Markdown through the real parser;
/// `splash` is the empty canvas with the launch splash over it (main.rs turns the splash on).
pub const DEV: &[&str] = &[
    "canvas-md",
    // The look of a chat beside the UX page: your bubble, a reply, tool lines running / done /
    // failed, stopped and failed turns, a question card.
    "canvas-look",
    // The same chat in full screen as the UX page's sample conversation (`--fixture
    // canvas-look-full`; main.rs expands it and sets its turn times and edited reply): minimised
    // tools as wrenches after a sentence and on a line of their own, the Progress note after a
    // sentence, an edited reply's toggle, finished turns' times, an edit's permission card.
    "canvas-look-full",
    "splash",
    "canvas-turns",
    "canvas-plan",
    // C25u: a chat with a pinned Progress View (3 plan steps + 2 own items, one ticked).
    "canvas-progress",
    "canvas-diff",
    "canvas-diff-failed",
    // C6: canvas-1 after its chat was resized by the corner handle.
    "canvas-resized",
    "canvas-image",
    // L4a: three View cards side by side: a new file's diff, a Rust file, an empty image card.
    "canvas-cards",
    "canvas-note",
    "canvas-add-menu",
    // C4: canvas-1 with the `?` keys sheet open.
    "canvas-keys",
    // C15: canvas-1 with its chat's Views list open (open, minimised, closed).
    "canvas-views",
    // C8: canvas-1 after its chat was dragged by its head.
    "canvas-moved",
    // C9: a derived chat with a branch and a View in its section, then during a title drag.
    "canvas-section",
    "canvas-section-moved",
    // C10: two derived chats, before and after dropping the top chat onto the bottom one.
    "canvas-push",
    "canvas-push-after",
    // P3b: two chats; the Views window of the second holds a card of a branch of the first and one
    // of a closed chat.
    "canvas-card-abroad",
    // C16: canvas-1 with its chat's btw history open, one row expanded.
    "canvas-btw",
    // C23u: canvas-1 with a chat per permission mode (the head pills).
    "canvas-modes",
    // C12: canvas-1 with its chat in full screen (main.rs expands it on the first frame).
    "canvas-expanded",
    // C13: a derived chat with two sibling branches and a sub-branch, each at its corner.
    "canvas-branches",
    // C20b: canvas-1 with `/` typed in its composer (main.rs types it): the `/` list open.
    "canvas-slash",
    // C21u: canvas-1's chat with messages, a `/clear` divider, then one more message.
    "canvas-cleared",
    // C22u: canvas-1 with `@` typed in its composer (main.rs types it): the `@` file list open.
    "canvas-mention",
    // C3: canvas-1 with the composer's `+` menu open (main.rs opens it).
    "canvas-plus",
    // C21: a derived chat's section: the chat, two branches and the Views window.
    "canvas-tiles",
    // C22: that section while a branch waits on a permission request: brick outline, amber dot.
    "canvas-tiles-waiting",
    // D2: its chat asks to edit several files, with what else the answer covers.
    "canvas-codex-ask",
    // The same card after a click on its "… more lines".
    "canvas-codex-ask-open",
    // Claude asks to edit (a change longer than the card shows at first, with a line wider than
    // the card) and to run a command longer than the card is wide.
    "canvas-claude-edit",
    "canvas-claude-run",
    // It asks to run a command that an `ask` rule of the project's settings wants asked every time.
    "canvas-claude-rule",
    // D2: it asks to run a command longer than the card is wide: all of it shows.
    "canvas-codex-run",
    // P11c: its folder has its own Claude settings: the card that asks whether to use them.
    "canvas-folder-question",
    // D2: it asks for a secret: a question that can only be declined.
    "canvas-codex-secret",
    // D2: a Codex chat: a command, an edit of two files, its plan, and the question it ends with.
    "canvas-codex",
    // F3: that section with a branch put under the chat, in the left column.
    "canvas-tiles-column",
    // C34: its last branch held by its head over the chat: the landing box first beside it.
    "canvas-tiles-drag",
    // V12: its Views window held by the tab over the chat, the landing box first beside the chat.
    "canvas-tiles-views",
    // P5: a chat with agents, their list and window open (main.rs opens them on a live model);
    // the chat in full screen, where a click on its chip opens the list inside it.
    "canvas-agent-tabs",
    "canvas-agent-tabs-full",
    // D6: the same, with agents on accounts of their own.
    "canvas-agents-any-model",
    // P6: a chat with commands left running in the background, their list and window open.
    "canvas-shell-tabs",
    // The question before a branch where commands still run is deleted.
    "canvas-shell-ask",
    // F9: that chat as one of Codex's, from Bypass to Auto while two of them run.
    "canvas-shell-rights",
    // D5: a chat that Codex goes on with, not all of it told, and then Claude again.
    "canvas-other-agent",
    // C19u: canvas-1 whose chats show the description row: the main chat's empty and being
    // written (main.rs opens its field), one chat has the owner's text, one Claude's.
    "canvas-description",
    // M20: canvas-1's chat with a branch shown in place that has no message yet.
    "canvas-attempts",
    // M20: the same branch with a message, and a branch of its own there: two counters.
    "canvas-docked",
    // L3b: hidden reply (M25), edited reply (M26), denied-with-reply + question answer (M37/M38),
    // and permission card with the inline reason box open (M36).
    "canvas-l3b",
    // M67: canvas-1 with a three-line draft in the composer (main.rs types it): the box grows.
    "canvas-draft",
    // P7a: canvas-1 with a file and pictures attached (main.rs attaches them).
    "canvas-chips",
    // P7b: canvas-1 with the model picker open on its second account (main.rs opens it).
    "picker-accounts",
    // P7b: a message sent with pictures and a file (main.rs gives the pictures' bytes).
    "sent-files",
    // The window engine's other two kinds (`chat::pane`): a subagent's and a shell's window.
    "canvas-panes",
];

/// Menu and overlay fixtures: loaded by `menu::load` (a `MenuScene`, not a [`Scene`]).
pub const MENU: &[&str] = &[
    "menu-1",
    "misc-7",
    // The live Hub's sidebar (H2b): `menu::hub`.
    "hub-sidebar",
    "hub-sidebar-icons",
    "hub-sidebar-field",
    "hub-sidebar-focus",
    // Its daemon card focused (H8b).
    "hub-sidebar-daemon",
    // Its list (H3): `menu::hub`.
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
    // The list's `?` keys sheet.
    "hub-list-keys",
    // Its marking keys (H4a): `menu::hub`.
    "hub-list-range",
    "hub-list-cut",
    "hub-list-refused",
    "hub-list-archived",
    // An archive taken back with `u` (H8b).
    "hub-list-undone",
    // The marks of more than one agent (P10): `menu::hub`.
    "hub-list-agents",
    // Dragging rows onto a collection (H4b): `menu::hub`.
    "hub-list-drag",
    "hub-list-dropped",
    // New, folder first (H8a): `menu::hub`.
    "hub-list-new",
    "hub-list-existing",
    "hub-list-restored",
    // Waiting (H6): `menu::hub`.
    "hub-waiting",
    "hub-waiting-open",
    "hub-waiting-long",
    "hub-waiting-long-all",
    "hub-waiting-question",
    "hub-waiting-files",
    "hub-waiting-change",
    "hub-waiting-keys",
    "hub-waiting-empty",
    // The settings sheet (H7a): Daemon, Permissions, and Daemon in a narrow window (shoot it at
    // SHOT_W=900).
    "hub-settings-daemon",
    "hub-settings-permissions",
    "hub-settings-keys",
    // Permissions (H7b): its choice open, and no always-allowed tool.
    "hub-settings-dropdown",
    "hub-settings-norules",
    // Usage (H7c): both bars, folded header, and empty state; several accounts (P10).
    "hub-settings-usage",
    "hub-settings-usage-folded",
    "hub-settings-usage-empty",
    "hub-settings-usage-accounts",
    "hub-settings-add-account",
    "hub-settings-rename-account",
    // Cost (H7d): 30-day Claude spend, empty state, and an agent that tells no price.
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

/// Theme gallery fixtures (drawn by `clerse_theme::gallery`, not a [`Scene`]): their page number.
pub fn gallery_page(name: &str) -> Option<usize> {
    GALLERY.iter().position(|g| *g == name)
}

/// The rows of the `canvas-views` fixture's Views list: one View in each of three states.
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

/// What the daemon would answer `project.files` for the `canvas-mention` fixture's `@`: the
/// artifact's stand-in list (`SUG_FILES`).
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

/// The rows of the `canvas-btw` fixture's history: three btws, the middle one has a branch.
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

/// What fixture `name` shows in the hand (`Workbench::show_carried`).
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
        // The Add menu is opened by main.rs; the scene is the plain canvas.
        "canvas-add-menu" => canvas_1(),
        // The keys sheet is opened by main.rs; the scene is the plain canvas.
        "canvas-keys" => canvas_1(),
        // The Views list is opened by main.rs over [`views_rows`]; the scene is the plain canvas.
        "canvas-views" => canvas_1(),
        // The btw history is opened by main.rs over [`btw_rows`]; the scene is the plain canvas.
        "canvas-btw" => canvas_1(),
        // Its chat goes full screen on the first frame (main.rs); the label is the live app's
        // (100% base), so it reads 80% there.
        "canvas-expanded" => as_live(canvas_1()),
        // main.rs types `/` into the composer; the scene is the plain canvas.
        "canvas-slash" => canvas_1(),
        // main.rs types `@` and hands the list the files of `mention_files`.
        "canvas-mention" => canvas_1(),
        // main.rs opens the composer's `+` menu; the scene is the plain canvas.
        "canvas-plus" => canvas_1(),
        // main.rs puts a three-line draft in the composer; the scene is the plain canvas.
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

/// What live mode shows before the daemon answers: no project, no windows.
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

/// A `w` x `h` picture (a PNG's base64): red grows to the right, green to the bottom.
pub fn picture(w: u32, h: u32) -> String {
    use base64::Engine;
    let px = |x, y| image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 120]);
    let mut png = std::io::Cursor::new(vec![]);
    image::RgbImage::from_fn(w, h, px)
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("a PNG in memory");
    base64::engine::general_purpose::STANDARD.encode(png.into_inner())
}

/// The bytes of [`sent_files`]' pictures, by attachment id; the last cannot be read.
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

    /// R-F2e: each canvas's main thread is a chat (`Win::chat`), so it goes full screen as
    /// canvas-1's do.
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
        // heading, paragraph, 2 lists + tasks, code, quote, rule, table: every construct is a block
        assert!(blocks.len() >= 9, "{blocks:?}");
    }

    #[test]
    fn unknown_name_is_none() {
        assert!(load("nope").is_none());
    }
}
