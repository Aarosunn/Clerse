use super::*;
use clerse_protocol::{CLAUDE_TERMINAL_ONLY, ProjectFiles};
use clerse_theme::components::{self as ui, SuggestKind};
use clerse_theme::tokens;

fn slash_rows(commands: &[SlashCommand]) -> Vec<Row> {
    super::slash_rows(&as_the_daemon_sends(commands), Driver::Claude, "Claude")
}

fn as_the_daemon_sends(commands: &[SlashCommand]) -> Vec<SlashCommand> {
    let needs_terminal = |c: &&SlashCommand| CLAUDE_TERMINAL_ONLY.contains(&c.name.as_str());
    let mut out: Vec<_> = (commands.iter())
        .filter(|c| c.terminal_only || !needs_terminal(c))
        .cloned()
        .collect();
    for name in CLAUDE_TERMINAL_ONLY {
        if !out.iter().any(|c| c.name == name) {
            out.push(SlashCommand::terminal_only(name));
        }
    }
    out
}

fn cmd(name: &str) -> SlashCommand {
    SlashCommand {
        name: name.into(),
        description: None,
        argument_hint: None,
        is_skill: false,
        terminal_only: false,
    }
}

fn names(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|r| r.name.as_str()).collect()
}

fn shown_names(m: &SlashMenu) -> Vec<&str> {
    m.shown.iter().map(|s| s.row.name.as_str()).collect()
}

#[test]
fn a_codex_chat_lists_compact_and_clerses_own() {
    let rows = super::slash_rows(&[], Driver::Codex, "Codex");
    let mut want = vec!["clear", "wipe", "wipe-now", "compact"];
    want.extend(NATIVES);
    want.extend(["terminal", "remote-control"]);
    assert_eq!(names(&rows), want);
    assert_eq!(rows[3].note, "sent to Codex");
}

#[test]
fn an_antigravity_chat_does_not_list_compact_and_explains_it_when_typed() {
    let rows = super::slash_rows(&[], Driver::Antigravity, "Antigravity");
    let mut m = SlashMenu::default();
    m.update("/", 1, &rows, 1);
    assert_eq!(
        shown_names(&m),
        [&["clear", "wipe", "wipe-now"], &NATIVES[..]].concat()
    );
    for name in shown_names(&m) {
        let own = Native::from_name(name).unwrap();
        assert_eq!(run(&format!("/{name}"), &rows), Run::Native(own));
    }
    m.update("/compact", 8, &rows, 1);
    assert!(!m.shows(), "nothing to offer");
    let why = "/compact is not available with Antigravity";
    for typed in [
        "/compact",
        " /compact ",
        "/compact keep the tests",
        "/compact\nnow",
    ] {
        assert_eq!(run(typed, &rows), Run::Explain(why.into()), "{typed:?}");
    }
    for sent in ["/compacted", "compact", "about /compact", "/foo", "/vim"] {
        assert_eq!(run(sent, &rows), Run::Send, "{sent:?}");
    }
}

#[test]
fn codex_takes_compact_only_without_words() {
    let rows = super::slash_rows(&[], Driver::Codex, "Codex");
    let why = "Codex takes /compact only without words behind it";
    for typed in ["/compact keep the tests", " /compact now ", "/compact\nnow"] {
        assert_eq!(run(typed, &rows), Run::Explain(why.into()), "{typed:?}");
    }
    for sent in ["/compact", " /compact\n", "/compacted", "about /compact"] {
        assert_eq!(run(sent, &rows), Run::Send, "{sent:?}");
    }
    let claude = slash_rows(&[]);
    assert_eq!(run("/compact keep the tests", &claude), Run::Send);
    let mut m = SlashMenu::default();
    let (typed, handled) = ("/compact now", Some(Outcome::Handled));
    assert_eq!(m.key("enter", typed, &rows), handled, "it stays in the box");
    assert_eq!(m.message().as_deref(), Some(why));
}

#[test]
fn terminal_is_clerses_for_claude_and_missing_with_the_others() {
    let claude = slash_rows(&[]);
    let row = claude
        .iter()
        .find(|r| r.name == "terminal")
        .expect("listed");
    assert_eq!(row.note, "copies a line that opens this chat in a terminal");
    for typed in ["/terminal", " /terminal "] {
        assert!(matches!(run(typed, &claude), Run::Native(_)), "{typed:?}");
    }
    for (driver, who) in [
        (Driver::Codex, "Codex"),
        (Driver::Antigravity, "Antigravity"),
    ] {
        let rows = super::slash_rows(&[], driver, who);
        let mut m = SlashMenu::default();
        m.update("/", 1, &rows, 1);
        assert!(!shown_names(&m).contains(&"terminal"), "{who}");
        let why = format!("/terminal is not available with {who}");
        assert_eq!(run("/terminal", &rows), Run::Explain(why), "{who}");
    }
}

#[test]
fn terminal_with_words_behind_it_is_sent_as_typed() {
    let claude = slash_rows(&[]);
    let codex = super::slash_rows(&[], Driver::Codex, "Codex");
    let antigravity = super::slash_rows(&[], Driver::Antigravity, "Antigravity");
    for rows in [claude, codex, antigravity] {
        for sent in ["/terminal now", "/terminal\nnow", "/terminals"] {
            assert_eq!(run(sent, &rows), Run::Send, "{sent:?}");
        }
    }
}

#[test]
fn a_command_of_the_chat_named_as_a_short_name_goes_before_it() {
    let own = slash_rows(&[]);
    for typed in ["/remote-control", "/rc", " /rc "] {
        assert_eq!(run(typed, &own), Run::Native(Native::RemoteControl));
    }
    for sent in ["/rc now", "/remote-control now", "/rcs"] {
        assert_eq!(run(sent, &own), Run::Send, "{sent:?}");
    }
    let rows = slash_rows(&[cmd("rc")]);
    assert_eq!(run("/rc", &rows), Run::Send);
    let labels: Vec<_> = rank(&rows, "rc").into_iter().map(|s| s.label).collect();
    assert_eq!(labels, ["/rc", "/remote-control"]);
}

fn terminal_only() -> impl Iterator<Item = &'static str> {
    (CLAUDE_TERMINAL_ONLY.into_iter()).filter(|name| *name != "resume")
}

const NATIVES: [&str; 5] = ["model", "effort", "context", "usage", "resume"];

#[test]
fn before_any_process_the_list_is_clear_compact_the_shortcuts_then_terminal_only() {
    let rows = slash_rows(&[]);
    let mut want = vec!["clear", "wipe", "wipe-now", "compact"];
    want.extend(NATIVES);
    want.extend(["terminal", "remote-control"]);
    want.extend(terminal_only());
    assert_eq!(names(&rows), want);
    assert_eq!(rows[3].note, "sent to Claude");
    assert_eq!(rows[7].note, "opens Settings › Usage");
    assert_eq!(rows[8].note, "opens a Claude Code session");
    assert!(
        rows[11..]
            .iter()
            .all(|r| r.kind == RowKind::TerminalOnly && r.note == "not supported in Clerse")
    );
}

#[test]
fn the_chats_commands_go_between_compact_and_the_shortcuts_each_name_once() {
    let mut skill = cmd("simplify");
    skill.is_skill = true;
    skill.description = Some("Review changed code".into());
    let mut focus = cmd("focus");
    focus.terminal_only = true;
    let mut compact = cmd("compact");
    compact.description = Some("Clear history but keep a summary".into());
    let commands = [
        skill,
        cmd("clear"),
        cmd("cost"),
        compact,
        cmd("model"),
        cmd("verify"),
        cmd("config"),
        focus,
        cmd("context"),
    ];
    let rows = slash_rows(&commands);
    let mut want = vec!["clear", "wipe", "wipe-now", "compact", "simplify", "verify"];
    want.extend(NATIVES);
    want.extend(["terminal", "remote-control", "focus"]);
    want.extend(terminal_only());
    assert_eq!(names(&rows), want, "/cost absent, natives and config once");
    assert_eq!(rows[3].note, "Clear history but keep a summary");
    assert_eq!(rows[4].note, "Review changed code");
    assert_eq!(rows[5].note, "sent to Claude");
    assert_eq!(rows[4].kind, RowKind::Pass);
    let config = rows.iter().find(|r| r.name == "config").unwrap();
    assert_eq!(config.kind, RowKind::TerminalOnly);
}

#[test]
fn a_query_is_a_leading_slash_word_before_the_caret() {
    assert_eq!(query("/pl", 3).map(|q| q.q), Some("pl".into()));
    assert_eq!(query("/", 1).map(|q| q.q), Some("".into()));
    assert_eq!(query("/plan x", 7), None, "a space ends the word");
    assert_eq!(query("/plan x", 5).map(|q| q.q), Some("plan".into()));
    assert_eq!(query("x /pl", 5), None, "only at the start");
    assert_eq!(query("/a:b-c_d", 8).map(|q| q.q), Some("a:b-c_d".into()));
    assert_eq!(query("/é", 3), None);
    assert_eq!(query("/é", 2), None, "not on a char boundary");
}

#[test]
fn prefix_matches_rank_before_substring_matches_in_list_order() {
    let rows = slash_rows(&[cmd("explain"), cmd("planner"), cmd("replay")]);
    let shown = rank(&rows, "PL");
    let got: Vec<_> = shown.iter().map(|s| s.row.name.as_str()).collect();
    assert_eq!(got, ["planner", "plan", "explain", "replay"]);
    assert_eq!(shown[0].label, "/planner");
    assert_eq!(shown[0].matched, 1..3);
    assert_eq!(shown[2].matched, 3..5, "/explain: the lit 'pl'");
    assert!(rank(&rows, "zzz").is_empty());
    assert_eq!(rank(&rows, "")[0].matched, 0..0);
    assert_eq!(rank(&rows, "").len(), rows.len());
}

#[test]
fn enter_runs_the_command_whose_name_is_typed_in_full() {
    let rows = slash_rows(&[cmd("usage-credits")]);
    let labels = |q| rank(&rows, q).into_iter().map(|s| s.label);
    assert!(labels("usa").eq(["/usage-credits", "/usage"]));
    assert!(labels("usage").eq(["/usage", "/usage-credits"]));
    assert!(labels("USAGE").eq(["/usage", "/usage-credits"]));
    let typed = |downs: usize| {
        let mut m = SlashMenu::default();
        m.update("/usag", 5, &rows, 1);
        for _ in 0..downs {
            m.key("down", "/usag", &rows);
        }
        m.update("/usage", 6, &rows, 1);
        m
    };
    let usage = Some(Outcome::Native(Native::Usage));
    for downs in [0, 1] {
        for key in ["enter", "tab"] {
            let got = typed(downs).key(key, "/usage", &rows);
            assert_eq!(got, usage, "{downs} {key}");
        }
    }
    let mut m = typed(0);
    m.key("down", "/usage", &rows);
    m.refresh(&rows, 2);
    let Some(Outcome::Fill { text, .. }) = m.key("enter", "/usage", &rows) else {
        panic!("an arrow chooses another row")
    };
    assert_eq!(text, "/usage-credits ");
}

#[test]
fn the_lit_row_survives_a_refilter_clamped_and_resets_on_reopen() {
    let rows = slash_rows(&[]);
    let mut m = SlashMenu::default();
    m.update("/", 1, &rows, 1);
    assert!(m.is_open());
    assert_eq!((m.cursor, m.opened), (Some(0), 1));
    for _ in 0..4 {
        m.key("down", "/", &rows);
    }
    assert_eq!(m.cursor, Some(4));
    m.update("/ex", 3, &rows, 1);
    assert_eq!(shown_names(&m), ["exit", "context"]);
    assert_eq!(m.cursor, Some(1));
    m.update("/exq", 4, &rows, 1);
    assert!(!m.is_open());
    m.update("/ex", 3, &rows, 1);
    assert_eq!((m.cursor, m.opened), (Some(0), 2));
    m.key("down", "/ex", &rows);
    m.update("/ex", 3, &rows, 1);
    assert_eq!(m.cursor, Some(1));
}

#[test]
fn up_and_down_wrap_and_esc_closes_until_the_text_changes() {
    let rows = slash_rows(&[]);
    let mut m = SlashMenu::default();
    m.update("/pl", 3, &rows, 1);
    assert_eq!(shown_names(&m), ["plan"]);
    m.update("/", 1, &rows, 1);
    let n = m.shown.len();
    assert_eq!(m.key("up", "/", &rows), Some(Outcome::Handled));
    assert_eq!(m.cursor, Some(n - 1));
    m.key("down", "/", &rows);
    assert_eq!(m.cursor, Some(0));
    assert_eq!(m.key("left", "/", &rows), None, "not the list's key");
    assert_eq!(m.key("escape", "/", &rows), Some(Outcome::Handled));
    assert!(!m.is_open());
    m.update("/", 1, &rows, 1);
    assert!(!m.is_open(), "Esc holds until the text changes");
    assert_eq!(m.key("down", "/", &rows), None, "shut: history's key");
    m.update("/c", 2, &rows, 1);
    assert!(m.is_open());
    m.blur();
    assert!(!m.shows());
    m.update("/c", 2, &rows, 1);
    assert!(m.is_open());
}

#[test]
fn enter_on_a_whole_command_runs_natives_explains_terminal_only_and_sends_the_rest() {
    let rows = slash_rows(&[cmd("simplify")]);
    assert_eq!(run("/model", &rows), Run::Native(Native::Model));
    assert_eq!(run("  /usage ", &rows), Run::Native(Native::Usage));
    assert_eq!(
        run("/vim", &rows),
        Run::Explain("/vim is not supported in Clerse (it only works in the terminal)".into())
    );
    for sent in ["/foo", "/simplify", "/cost", "/model now", "model", "/", ""] {
        assert_eq!(run(sent, &rows), Run::Send, "{sent:?}");
    }
    let mut m = SlashMenu::default();
    assert_eq!(
        m.key("enter", "/model", &rows),
        Some(Outcome::Native(Native::Model))
    );
    assert_eq!(m.key("enter", "/foo", &rows), None);
    m.update("/vim", 4, &rows, 1);
    m.key("escape", "/vim", &rows);
    assert_eq!(m.key("enter", "/vim", &rows), Some(Outcome::Handled));
    assert_eq!(m.message().as_deref(), Some(not_supported("vim").as_str()));
    assert!(m.shows() && !m.is_open());
    m.update("/vim", 4, &rows, 1);
    assert!(m.message().is_some());
    m.update("/vi", 3, &rows, 1);
    assert!(m.message().is_none() && m.is_open());
}

#[test]
fn the_rows_scroll_to_keep_the_lit_row_whole_and_the_view_draws_rows_or_the_message() {
    let rows = slash_rows(&[]);
    let mut m = SlashMenu::default();
    assert_eq!(m.view(), None);
    m.update("/", 1, &rows, 1);
    for _ in 0..6 {
        m.key("down", "/", &rows);
    }
    assert_eq!(m.scroll.at(), 41.);
    let Some(SuggestView {
        body:
            SuggestBody::Rows {
                rows: drawn,
                cursor,
                scroll,
            },
        opened: 1,
    }) = m.view()
    else {
        panic!("{:?}", m.view())
    };
    assert_eq!(
        (cursor, scroll.at(), drawn.len()),
        (Some(6), 41., rows.len())
    );
    assert_eq!(drawn[0].label.as_ref(), "/clear");
    assert_eq!(drawn.last().unwrap().kind, SuggestKind::Dimmed);
    assert_eq!(drawn[0].kind, SuggestKind::Choice);
    m.key("down", "/", &rows);
    m.key("up", "/", &rows);
    m.key("up", "/", &rows);
    assert_eq!(
        m.scroll.at(),
        71.,
        "row 7 pulled it down; moving up inside the view keeps it"
    );
    m.update("/v", 2, &rows, 1);
    m.key("enter", "/v", &rows);
    let Some(SuggestView {
        body: SuggestBody::Message(text),
        ..
    }) = m.view()
    else {
        panic!("{:?}", m.view())
    };
    assert_eq!(text.as_ref(), not_supported("vim"));
}

#[test]
fn picking_a_pass_through_fills_slash_name_and_a_space_keeping_what_followed() {
    let rows = slash_rows(&[cmd("simplify")]);
    let mut m = SlashMenu::default();
    m.update("/sim tail", 4, &rows, 1);
    assert_eq!(shown_names(&m), ["simplify"]);
    assert_eq!(
        m.key("tab", "/sim tail", &rows),
        Some(Outcome::Fill {
            text: "/simplify  tail".into(),
            caret: 10
        })
    );
    assert!(!m.is_open());
    m.update("/mo", 3, &rows, 1);
    assert_eq!(m.pick(0, "/mo", &rows), Outcome::Native(Native::Model));
    assert!(!m.shows());
    m.update("/vi", 3, &rows, 1);
    assert_eq!(m.key("enter", "/vi", &rows), Some(Outcome::Handled));
    assert_eq!(m.message().as_deref(), Some(not_supported("vim").as_str()));
    assert_eq!(m.pick(9, "/vi", &rows), Outcome::Handled, "no such row");
}

fn paths(m: &SlashMenu) -> Vec<&str> {
    m.shown.iter().map(|s| s.label.as_str()).collect()
}

fn strs(v: &[&str]) -> ProjectFiles {
    ProjectFiles {
        files: v.iter().map(std::string::ToString::to_string).collect(),
        ..Default::default()
    }
}

#[test]
fn an_at_word_is_a_file_query_anywhere_and_a_slash_word_only_at_the_start() {
    let at = |t: &str, c| query(t, c).map(|q| (q.kind, q.from, q.q));
    assert_eq!(at("@cr", 3), Some((Kind::File, 0, "cr".into())));
    assert_eq!(at("see @cr", 7), Some((Kind::File, 4, "cr".into())));
    assert_eq!(at("/plan @cr", 9), Some((Kind::File, 6, "cr".into())));
    assert_eq!(at("/pl", 3), Some((Kind::Slash, 0, "pl".into())));
    assert_eq!(at("me@host", 7), None);
}

#[test]
fn typing_an_at_word_wants_its_files_once_and_the_answer_opens_the_list_in_the_daemons_order() {
    let mut m = SlashMenu::default();
    m.update("see @cr", 7, &[], 1);
    assert!(!m.is_open(), "nothing to show before an answer");
    assert_eq!(m.wants_files(), Some("cr"));
    assert!(!m.take_ask("c"), "not the letters now typed");
    assert!(m.take_ask("cr"));
    assert!(!m.take_ask("cr"), "asked once");
    assert_eq!(m.wants_files(), None);
    m.offer_files("cr", strs(&["src/zcr.rs", "crates/a.rs", "docs/cr.md"]));
    assert_eq!(paths(&m), ["src/zcr.rs", "crates/a.rs", "docs/cr.md"]);
    assert_eq!(
        (m.kind(), m.cursor, m.opened),
        (Some(Kind::File), Some(0), 1)
    );
    assert_eq!(
        m.shown
            .iter()
            .map(|s| s.matched.clone())
            .collect::<Vec<_>>(),
        [5..7, 0..2, 5..7],
        "the typed letters lit where each path has them"
    );
    let Some(SuggestView {
        body: SuggestBody::Rows { rows, .. },
        ..
    }) = m.view()
    else {
        panic!("{:?}", m.view())
    };
    assert!(
        rows.iter()
            .all(|r| r.note.is_none() && r.kind == SuggestKind::Choice)
    );
    m.update("see @cra", 8, &[], 1);
    assert!(m.is_open());
    assert_eq!(m.wants_files(), Some("cra"));
    assert!(m.take_ask("cra"));
    m.update("see @cra", 8, &[], 1);
    assert_eq!(m.wants_files(), None);
}

#[test]
fn a_late_files_answer_never_replaces_a_message_the_box_says() {
    let mut m = SlashMenu::default();
    m.update("@cr", 3, &[], 1);
    m.say("a turn is running".into());
    m.offer_files("cr", strs(&["crates/a.rs"]));
    assert_eq!(m.message().as_deref(), Some("a turn is running"));
    assert!(!m.is_open());
}

#[test]
fn an_answer_for_other_letters_is_dropped_and_never_replaces_a_newer_list() {
    let mut m = SlashMenu::default();
    m.update("@c", 2, &[], 1);
    m.update("@cr", 3, &[], 1);
    m.offer_files("cr", strs(&["crates/a.rs"]));
    m.offer_files("c", strs(&["a.c", "b.c"]));
    assert_eq!(paths(&m), ["crates/a.rs"]);
    m.update("@cr and", 7, &[], 1);
    m.offer_files("cr", strs(&["x"]));
    assert!(!m.is_open());
    m.update("@cr", 3, &[], 1);
    m.offer_files("cr", strs(&["x"]));
    m.key("escape", "@cr", &[]);
    m.offer_files("cr", strs(&["y"]));
    assert!(!m.is_open(), "Esc holds: a second answer opens nothing");
}

#[test]
fn the_lit_row_stays_clamped_on_a_new_answer_and_an_empty_answer_shuts_the_list() {
    let mut m = SlashMenu::default();
    m.update("@s", 2, &[], 1);
    m.offer_files("s", strs(&["a", "b", "c"]));
    m.key("down", "@s", &[]);
    m.key("down", "@s", &[]);
    assert_eq!(m.cursor, Some(2));
    m.update("@sr", 3, &[], 1);
    m.offer_files("sr", strs(&["a", "b"]));
    assert_eq!(
        (m.cursor, m.opened),
        (Some(1), 1),
        "clamped, the same opening"
    );
    m.update("@srz", 4, &[], 1);
    m.offer_files("srz", strs(&[]));
    assert!(!m.shows());
    m.update("@sr", 3, &[], 1);
    m.offer_files("sr", strs(&["a", "b"]));
    assert_eq!((m.cursor, m.opened), (Some(0), 2));
}

#[test]
fn up_down_wrap_and_esc_closes_blur_closes_on_the_file_list_too() {
    let mut m = SlashMenu::default();
    m.update("@", 1, &[], 1);
    m.offer_files("", strs(&["a", "b", "c"]));
    assert_eq!(m.key("up", "@", &[]), Some(Outcome::Handled));
    assert_eq!(m.cursor, Some(2));
    assert_eq!(m.key("down", "@", &[]), Some(Outcome::Handled));
    assert_eq!(m.cursor, Some(0));
    assert_eq!(m.key("escape", "@", &[]), Some(Outcome::Handled));
    assert!(!m.is_open());
    m.update("@a", 2, &[], 1);
    m.offer_files("a", strs(&["a"]));
    m.blur();
    assert!(!m.shows());
}

#[test]
fn picking_a_file_replaces_the_at_word_up_to_the_caret_and_leaves_the_caret_after_it() {
    let mut m = SlashMenu::default();
    let text = "see @cr and more";
    m.update(text, 7, &[], 1);
    m.offer_files("cr", strs(&["src/a.rs", "crates/b.rs"]));
    m.key("down", text, &[]);
    assert_eq!(
        m.key("enter", text, &[]),
        Some(Outcome::Fill {
            text: "see @crates/b.rs  and more".into(),
            caret: 17
        })
    );
    assert!(!m.shows());
    m.update("@", 1, &[], 1);
    m.offer_files("", strs(&["a b.rs"]));
    assert_eq!(
        m.pick(0, "@", &[]),
        Outcome::Fill {
            text: "@a b.rs ".into(),
            caret: 8
        }
    );
    assert_eq!(m.pick(0, "@", &[]), Outcome::Handled, "shut: no row");
}

#[test]
fn cached_query_reuses_arc_rows_and_refresh_cached_skips_unchanged_rev() {
    let rows_v1 = slash_rows(&[cmd("simplify"), cmd("superpowers:tdd")]);
    let mut m = SlashMenu::default();
    let v0 = m.version();

    m.update("hello", 5, &rows_v1, 1);
    assert_eq!(m.version(), v0);

    m.update("/", 1, &rows_v1, 1);
    assert_ne!(m.version(), v0);
    let first_ptr = match m.view().unwrap().body {
        SuggestBody::Rows { rows, .. } => Arc::as_ptr(&rows) as *const SuggestRow,
        _ => panic!("expected rows"),
    };

    m.update("/s", 2, &rows_v1, 1);
    m.update("/", 1, &rows_v1, 1);
    let second_ptr = match m.view().unwrap().body {
        SuggestBody::Rows { rows, .. } => Arc::as_ptr(&rows) as *const SuggestRow,
        _ => panic!("expected rows"),
    };
    assert_eq!(first_ptr, second_ptr, "re-entering `/` reuses cached rows");

    let v_before_noop = m.version();
    assert!(!m.refresh(&rows_v1, 1));
    assert_eq!(m.version(), v_before_noop);

    let rows_v2 = slash_rows(&[cmd("simplify"), cmd("superpowers:tdd"), cmd("verify")]);
    assert!(m.refresh(&rows_v2, 2));
    assert_ne!(m.version(), v_before_noop);
    assert!(shown_names(&m).contains(&"verify"));
}

#[test]
fn the_lit_command_stays_lit_when_others_arrive() {
    let few = slash_rows(&[]);
    let all = slash_rows(&[cmd("deep-research"), cmd("simplify")]);
    let lit = |m: &SlashMenu| m.shown[m.cursor.unwrap()].label.clone();
    let mut m = SlashMenu::default();
    m.update("/", 1, &few, 1);
    while !lit(&m).contains("model") {
        m.key("down", "/", &few);
    }
    let (was, at) = (lit(&m), m.cursor.unwrap());
    assert!(m.refresh(&all, 2));
    assert_eq!(lit(&m), was);
    assert_eq!(m.cursor, Some(at + 2));
}

const DRAWN_NOW: i64 = 1_798_192_800_000;

struct ListAbove {
    rows: Vec<SuggestRow>,
    text_box_w: f32,
}

impl gpui::Render for ListAbove {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement, Styled};
        let text_box = Bounds::new(gpui::point(0., 300.), gpui::size(self.text_box_w, 40.));
        let content_w = ui::suggest_content_w(&self.rows);
        let rows = self.rows.len();
        let g = suggest_geom(text_box, content_w, rows, SUGGEST_ROW_H, SUGGEST_MAX_ROWS);
        let nothing = std::rc::Rc::new(|_, _: &mut _, _: &mut _| {});
        let scroll = SuggestScroll::default();
        let list = ui::suggest_list(
            g,
            &self.rows,
            Some(0),
            &scroll,
            (false, ui::AgentLook::Claude),
            "list",
            nothing,
        );
        gpui::div()
            .absolute()
            .left(gpui::px(g.origin().x))
            .top(gpui::px(g.origin().y))
            .child(list)
    }
}

fn draw_sessions<'a>(
    titles: &[(&str, u32)],
    words: &str,
    text_box_w: f32,
    cx: &'a mut gpui::TestAppContext,
) -> &'a mut gpui::VisualTestContext {
    cx.use_text_system(gpui_platform::headless().text_system());
    cx.update(clerse_theme::fonts::register);
    let sessions: Vec<_> = (titles.iter())
        .map(|(title, messages)| clerse_protocol::Session {
            session_id: title.to_string(),
            account_id: 1,
            title: Some(title.to_string()),
            last_used: DRAWN_NOW - 59 * 60_000,
            messages: *messages,
        })
        .collect();
    let rows = (sessions::rows(&sessions, words, DRAWN_NOW).into_iter())
        .map(|r| r.drawn)
        .collect();
    let (_, cx) = cx.add_window_view(|_, _| ListAbove { rows, text_box_w });
    cx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(400.)));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    cx
}

fn part(cx: &mut gpui::VisualTestContext, name: &str, i: usize) -> (f32, f32) {
    let name: &'static str = Box::leak(format!("suggest-{name}-{i}").into_boxed_str());
    let b = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"));
    (b.left().into(), b.right().into())
}

fn letters(cx: &mut gpui::VisualTestContext, name: &str, i: usize) -> Vec<gpui::DrawnGlyph> {
    let (left, right) = part(cx, name, i);
    let row: &'static str = Box::leak(format!("suggest-row-{i}").into_boxed_str());
    let (row, scale) = (
        cx.debug_bounds(row).unwrap(),
        cx.update(|w, _| w.scale_factor()),
    );
    let mut drawn = cx.glyphs();
    drawn.retain(|g| {
        let at = g.at.map(|v| v / scale);
        (left - 0.5..right).contains(&at.x)
            && (f32::from(row.top())..f32::from(row.bottom())).contains(&at.y)
    });
    drawn.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    drawn
}

fn is_set_in(
    cx: &mut gpui::VisualTestContext,
    letters: &[gpui::DrawnGlyph],
    family: SharedString,
    size: f32,
) -> bool {
    let (font, scale) = cx.update(|w, _| {
        (
            w.text_system().resolve_font(&gpui::font(family)),
            w.scale_factor(),
        )
    });
    letters
        .iter()
        .all(|g| g.glyph.0 == font && (g.size / scale - size).abs() < 0.01)
}

const LONG: &str = "Why the tape replay drops its last lines when the daemon restarts, and a fix";

#[gpui::test]
fn only_the_title_of_a_session_gets_shorter_in_a_narrow_list(cx: &mut gpui::TestAppContext) {
    for (text_box_w, list_w) in [(760., 480.), (500., 390.), (380., 300.)] {
        let cx = draw_sessions(
            &[(LONG, 12), ("Fix", 1234), ("\u{2026}", 1)],
            "",
            text_box_w,
            cx,
        );
        let right = text_box_w - 34. - 6. - 9.;
        for i in [0, 1] {
            let near = |(a, b): (f32, f32), (c, d): (f32, f32)| {
                assert!(
                    (a - c).abs() <= 0.5 && (b - d).abs() <= 0.5,
                    "{a} {b}, {c} {d}"
                );
            };
            let messages = right - 85.8;
            near(part(cx, "messages", i), (messages, right));
            let used = messages - 14. - 74.;
            near(part(cx, "note", i), (used, messages - 14.));
            let title = text_box_w - 34. - list_w + 6. + 9.;
            near(part(cx, "label", i), (title, used - 14.));
        }
        let title = letters(cx, "label", 0);
        let dots = letters(cx, "label", 2);
        let end = |letters: &[gpui::DrawnGlyph]| letters.last().unwrap().glyph;
        assert_eq!(end(&title), end(&dots), "{text_box_w}: cut at its end");
        assert!(title.len() > 5, "{text_box_w}");
        assert!(title.iter().all(|g| g.whole), "{text_box_w}");
        assert!(is_set_in(cx, &title, tokens::ui_font(), 13.));
        let count = letters(cx, "messages", 1);
        assert_eq!(count.len(), "1234messages".len(), "{text_box_w}");
        assert!(count.iter().all(|g| g.whole), "{text_box_w}");
        assert!(is_set_in(cx, &count, tokens::mono_font(), 11.));
        let used = letters(cx, "note", 1);
        assert_eq!(used.len(), "59minago".len(), "{text_box_w}");
        assert!(is_set_in(cx, &used, tokens::mono_font(), 11.));
    }
}

#[gpui::test]
fn the_found_letters_of_a_session_are_lit(cx: &mut gpui::TestAppContext) {
    let lit = format!("{:?}", tokens::color(tokens::ACCENT_TEXT));
    let mut lit_letters = |words: &str| {
        let cx = draw_sessions(&[("Fix the parser", 1)], words, 760., cx);
        let is_lit = |line: &&String| line.contains("sprite") && line.contains(&lit);
        cx.scene().iter().filter(is_lit).count()
    };
    assert_eq!(lit_letters(""), 0);
    assert_eq!(lit_letters("PARSER"), "parser".len());
}

fn some_sessions(titles: &[&str]) -> Vec<clerse_protocol::Session> {
    (titles.iter())
        .map(|title| clerse_protocol::Session {
            session_id: format!("id of {title}"),
            account_id: 7,
            title: Some(title.to_string()),
            last_used: DRAWN_NOW - 5 * 60_000,
            messages: 2,
        })
        .collect()
}

fn resume_menu(typed: &str, titles: &[&str]) -> SlashMenu {
    let mut m = SlashMenu::default();
    m.update(typed, typed.len(), &[], 1);
    m.offer_sessions(Ok(some_sessions(titles)), DRAWN_NOW);
    m
}

#[test]
fn a_chat_says_how_long_ago_it_was_used_when_the_list_opened() {
    let others = || sessions::OtherChats {
        list: vec![sessions::OtherChat {
            chat: 7,
            title: "Fix the parser".into(),
            last_used: DRAWN_NOW - 5 * 60_000,
            messages: 2,
            sessions: vec![],
        }],
        own_sessions: vec![],
    };
    let mut m = SlashMenu::default();
    for (later_ms, note) in [(0, "5 min ago"), (3_600_000, "1 h ago")] {
        m.know_others(others(), DRAWN_NOW + later_ms);
        m.update("/wipe ", 6, &[], 1);
        let Some(SuggestBody::Rows { rows, .. }) = m.view().map(|v| v.body) else {
            panic!("no rows")
        };
        assert_eq!(rows[0].note.as_deref(), Some(note));
        m.update("", 0, &[], 1);
    }
}

#[test]
fn a_session_says_how_long_ago_it_was_used_when_the_list_came() {
    let m = resume_menu("/resume pars", &["Tidy", "Fix the parser"]);
    let row = SuggestRow {
        chat: None,
        label: "Fix the parser".into(),
        matched: 8..12,
        note: Some("5 min ago".into()),
        kind: SuggestKind::Session {
            messages: "2 messages".into(),
        },
    };
    let Some(SuggestView {
        body: SuggestBody::Rows { rows, .. },
        opened,
    }) = m.view()
    else {
        panic!("{:?}", m.view())
    };
    assert_eq!((&rows[..], opened), (&[row][..], 1));
}

#[test]
fn the_list_of_sessions_comes_up_once_while_the_words_change() {
    let mut m = resume_menu("/resume ", &["Fix", "Tidy"]);
    for (typed, opened) in [("/resume f", 1), ("/resume fx", 1), ("/resume f", 1)] {
        m.update(typed, typed.len(), &[], 1);
        assert!(m.shows(), "{typed}");
        assert_eq!(m.opened, opened, "{typed}");
    }
    m.key("escape", "/resume f", &[]);
    assert!(!m.shows());
    m.update("/resume fi", 10, &[], 1);
    assert!(m.wants_sessions(), "it opens anew");
    m.offer_sessions(Ok(some_sessions(&["Fix"])), DRAWN_NOW);
    assert_eq!(m.opened, 2);
}

#[test]
fn a_title_that_reads_like_the_text_in_the_box_is_a_session_all_the_same() {
    let text = "/resume it";
    let mut m = resume_menu(text, &[text]);
    let picked = m.key("enter", text, &slash_rows(&[]));
    assert!(
        matches!(picked, Some(Outcome::OpenSession { .. })),
        "{picked:?}"
    );
}

#[test]
fn a_picked_session_takes_what_stands_before_the_caret_with_it() {
    let text = "/resume fix\nand then";
    let mut m = SlashMenu::default();
    m.update(text, 11, &[], 1);
    m.offer_sessions(Ok(some_sessions(&["Fix"])), DRAWN_NOW);
    let open = Outcome::OpenSession {
        account_id: 7,
        session_id: "id of Fix".into(),
        typed: "/resume fix".into(),
        rest: "\nand then".into(),
    };
    assert_eq!(m.pick(0, text, &[]), open);
    assert!(!m.shows());
    assert_eq!(m.pick(0, text, &[]), Outcome::Handled, "a second click");
}

#[test]
fn a_line_of_resume_is_never_a_message_and_a_text_with_it_is_one() {
    let rows = slash_rows(&[]);
    let mut m = SlashMenu::default();
    for (text, caret) in [
        ("/resume ", 8),
        ("/resume fix", 11),
        ("/resume fix", 0),
        ("/resume fix\nthe", 11),
    ] {
        m.update(text, caret, &rows, 1);
        m.close();
        assert_eq!(
            m.key("enter", text, &rows),
            Some(Outcome::Handled),
            "{text:?}"
        );
        assert!(m.wants_sessions(), "{text:?}");
    }
    for text in ["see /resume fix", "/resume fix\nthe", "/resumed fix"] {
        m.update(text, text.len(), &rows, 1);
        assert_eq!(m.key("enter", text, &rows), None, "{text:?}");
        assert!(!m.wants_sessions(), "{text:?}");
    }
}

#[test]
fn an_answer_that_comes_when_something_else_is_said_shows_no_sessions() {
    let mut m = SlashMenu::default();
    m.update("/resume ", 8, &[], 1);
    m.say("a turn is running".into());
    m.offer_sessions(Ok(some_sessions(&["Fix"])), DRAWN_NOW);
    assert_eq!(m.message().as_deref(), Some("a turn is running"));
    assert!(!m.is_open());
}
