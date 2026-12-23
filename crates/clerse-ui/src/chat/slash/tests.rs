use super::*;

fn slash_rows(commands: &[SlashCommand]) -> Vec<Row> {
    super::slash_rows(commands, Driver::Claude, "Claude")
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

/// Claude's terminal commands mean nothing to another CLI, and what is sent is not sent to it.
#[test]
fn a_codex_chat_lists_compact_and_clerses_own() {
    let rows = super::slash_rows(&[], Driver::Codex, "Codex");
    let mut want = vec!["clear", "compact"];
    want.extend(NATIVES);
    assert_eq!(names(&rows), want);
    assert_eq!(rows[1].note, "sent to Codex");
}

/// Every command of the list in an Antigravity chat: Clerse's own work there, `/compact` does not
/// (ADR 0035), and Claude's terminal commands are none of its.
#[test]
fn an_antigravity_chat_does_not_list_compact_and_explains_it_when_typed() {
    let rows = super::slash_rows(&[], Driver::Antigravity, "Antigravity");
    let mut m = SlashMenu::default();
    m.update("/", 1, &rows);
    assert_eq!(shown_names(&m), [&["clear"], &NATIVES[..]].concat());
    for name in shown_names(&m) {
        let own = Native::from_name(name).unwrap();
        assert_eq!(run(&format!("/{name}"), &rows), Run::Native(own));
    }
    m.update("/compact", 8, &rows);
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

const NATIVES: [&str; 4] = ["model", "effort", "context", "usage"];

#[test]
fn before_any_process_the_list_is_clear_compact_the_shortcuts_then_terminal_only() {
    let rows = slash_rows(&[]);
    let mut want = vec!["clear", "compact"];
    want.extend(NATIVES);
    want.extend(TERMINAL_ONLY);
    assert_eq!(names(&rows), want);
    assert_eq!(rows[1].note, "sent to Claude");
    assert_eq!(rows[5].note, "opens Settings › Usage");
    assert!(
        rows[6..]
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
    let mut want = vec!["clear", "compact", "simplify", "verify"];
    want.extend(NATIVES);
    want.push("focus");
    want.extend(TERMINAL_ONLY);
    assert_eq!(names(&rows), want, "/cost absent, natives and config once");
    assert_eq!(rows[1].note, "Clear history but keep a summary");
    assert_eq!(rows[2].note, "Review changed code");
    assert_eq!(rows[3].note, "sent to Claude");
    assert_eq!(rows[2].kind, RowKind::Pass);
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
fn the_lit_row_survives_a_refilter_clamped_and_resets_on_reopen() {
    let rows = slash_rows(&[]);
    let mut m = SlashMenu::default();
    m.update("/", 1, &rows);
    assert!(m.is_open());
    assert_eq!((m.cursor, m.opened), (0, 1));
    for _ in 0..4 {
        m.key("down", "/", &rows);
    }
    assert_eq!(m.cursor, 4);
    // Fewer rows: the index clamps to the last.
    m.update("/ex", 3, &rows);
    assert_eq!(shown_names(&m), ["exit", "context"]);
    assert_eq!(m.cursor, 1);
    // No match closes it; the next opening starts at the top.
    m.update("/exq", 4, &rows);
    assert!(!m.is_open());
    m.update("/ex", 3, &rows);
    assert_eq!((m.cursor, m.opened), (0, 2));
    // The same text and caret again (a repaint) changes nothing.
    m.key("down", "/ex", &rows);
    m.update("/ex", 3, &rows);
    assert_eq!(m.cursor, 1);
}

#[test]
fn up_and_down_wrap_and_esc_closes_until_the_text_changes() {
    let rows = slash_rows(&[]);
    let mut m = SlashMenu::default();
    m.update("/pl", 3, &rows);
    assert_eq!(shown_names(&m), ["plan"]);
    m.update("/", 1, &rows);
    let n = m.shown.len();
    assert_eq!(m.key("up", "/", &rows), Some(Outcome::Handled));
    assert_eq!(m.cursor, n - 1);
    m.key("down", "/", &rows);
    assert_eq!(m.cursor, 0);
    assert_eq!(m.key("left", "/", &rows), None, "not the list's key");
    assert_eq!(m.key("escape", "/", &rows), Some(Outcome::Handled));
    assert!(!m.is_open());
    m.update("/", 1, &rows);
    assert!(!m.is_open(), "Esc holds until the text changes");
    assert_eq!(m.key("down", "/", &rows), None, "shut: history's key");
    m.update("/c", 2, &rows);
    assert!(m.is_open());
    // Leaving the input closes it; coming back looks afresh.
    m.blur();
    assert!(!m.shows());
    m.update("/c", 2, &rows);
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
    // Through the menu: the list is shut, so Enter is `slashRun`'s.
    let mut m = SlashMenu::default();
    assert_eq!(
        m.key("enter", "/model", &rows),
        Some(Outcome::Native(Native::Model))
    );
    assert_eq!(m.key("enter", "/foo", &rows), None);
    // "/vim" typed opens the list on its row; Esc shuts it, then Enter explains.
    m.update("/vim", 4, &rows);
    m.key("escape", "/vim", &rows);
    assert_eq!(m.key("enter", "/vim", &rows), Some(Outcome::Handled));
    assert_eq!(m.message.as_deref(), Some(not_supported("vim").as_str()));
    assert!(m.shows() && !m.is_open());
    // The message stays over a repaint, and goes when the text changes.
    m.update("/vim", 4, &rows);
    assert!(m.message.is_some());
    m.update("/vi", 3, &rows);
    assert!(m.message.is_none() && m.is_open());
}

#[test]
fn the_rows_scroll_to_keep_the_lit_row_whole_and_the_view_draws_rows_or_the_message() {
    let rows = slash_rows(&[]);
    let mut m = SlashMenu::default();
    assert_eq!(m.view(), None);
    m.update("/", 1, &rows);
    for _ in 0..6 {
        m.key("down", "/", &rows);
    }
    // Row 6 of rows 29 px tall with 1 px gaps in a 168 px viewport: its foot, 209, less 168.
    assert_eq!(m.scroll, 41.);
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
    assert_eq!((cursor, scroll, drawn.len()), (6, 41., rows.len()));
    assert_eq!(drawn[0].label.as_ref(), "/clear");
    assert!(drawn.last().unwrap().dimmed && !drawn[0].dimmed);
    m.key("down", "/", &rows);
    m.key("up", "/", &rows);
    m.key("up", "/", &rows);
    assert_eq!(
        m.scroll, 71.,
        "row 7 pulled it down; moving up inside the view keeps it"
    );
    m.update("/v", 2, &rows);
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
    m.update("/sim tail", 4, &rows);
    assert_eq!(shown_names(&m), ["simplify"]);
    assert_eq!(
        m.key("tab", "/sim tail", &rows),
        Some(Outcome::Fill {
            text: "/simplify  tail".into(),
            caret: 10
        })
    );
    assert!(!m.is_open());
    // A picked shortcut runs; a picked terminal-only row explains.
    m.update("/mo", 3, &rows);
    assert_eq!(m.pick(0, "/mo", &rows), Outcome::Native(Native::Model));
    assert!(!m.shows());
    m.update("/vi", 3, &rows);
    assert_eq!(m.key("enter", "/vi", &rows), Some(Outcome::Handled));
    assert_eq!(m.message.as_deref(), Some(not_supported("vim").as_str()));
    assert_eq!(m.pick(9, "/vi", &rows), Outcome::Handled, "no such row");
}

fn paths(m: &SlashMenu) -> Vec<&str> {
    m.shown.iter().map(|s| s.label.as_str()).collect()
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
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
    m.update("see @cr", 7, &[]);
    assert!(!m.is_open(), "nothing to show before an answer");
    assert_eq!(m.wants_files(), Some("cr"));
    assert!(!m.take_ask("c"), "not the letters now typed");
    assert!(m.take_ask("cr"));
    assert!(!m.take_ask("cr"), "asked once");
    assert_eq!(m.wants_files(), None);
    m.offer_files("cr", strs(&["src/zcr.rs", "crates/a.rs", "docs/cr.md"]));
    assert_eq!(paths(&m), ["src/zcr.rs", "crates/a.rs", "docs/cr.md"]);
    assert_eq!((m.kind(), m.cursor, m.opened), (Some(Kind::File), 0, 1));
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
    assert!(rows.iter().all(|r| r.note.is_none() && !r.dimmed));
    // More typing: the list stays until the next answer, which is asked for in its turn.
    m.update("see @cra", 8, &[]);
    assert!(m.is_open());
    assert_eq!(m.wants_files(), Some("cra"));
    // The same letters again (the caret moved inside the word's text) ask nothing new.
    assert!(m.take_ask("cra"));
    m.update("see @cra", 8, &[]);
    assert_eq!(m.wants_files(), None);
}

#[test]
fn a_late_files_answer_never_replaces_a_message_the_box_says() {
    // R-B4: `say` (e.g. the busy /clear refusal) left the `@word` query set, so its late
    // files answer could replace the message.
    let mut m = SlashMenu::default();
    m.update("@cr", 3, &[]);
    m.say("a turn is running".into());
    m.offer_files("cr", strs(&["crates/a.rs"]));
    assert_eq!(m.message.as_deref(), Some("a turn is running"));
    assert!(!m.is_open());
}

#[test]
fn an_answer_for_other_letters_is_dropped_and_never_replaces_a_newer_list() {
    let mut m = SlashMenu::default();
    m.update("@c", 2, &[]);
    m.update("@cr", 3, &[]);
    m.offer_files("cr", strs(&["crates/a.rs"]));
    // The slower answer for "c" arrives after.
    m.offer_files("c", strs(&["a.c", "b.c"]));
    assert_eq!(paths(&m), ["crates/a.rs"]);
    // No `@word` any more (or the list was shut): a late answer opens nothing.
    m.update("@cr and", 7, &[]);
    m.offer_files("cr", strs(&["x"]));
    assert!(!m.is_open());
    m.update("@cr", 3, &[]);
    m.offer_files("cr", strs(&["x"]));
    m.key("escape", "@cr", &[]);
    m.offer_files("cr", strs(&["y"]));
    assert!(!m.is_open(), "Esc holds: a second answer opens nothing");
}

#[test]
fn the_lit_row_stays_clamped_on_a_new_answer_and_an_empty_answer_shuts_the_list() {
    let mut m = SlashMenu::default();
    m.update("@s", 2, &[]);
    m.offer_files("s", strs(&["a", "b", "c"]));
    m.key("down", "@s", &[]);
    m.key("down", "@s", &[]);
    assert_eq!(m.cursor, 2);
    m.update("@sr", 3, &[]);
    m.offer_files("sr", strs(&["a", "b"]));
    assert_eq!((m.cursor, m.opened), (1, 1), "clamped, the same opening");
    m.update("@srz", 4, &[]);
    m.offer_files("srz", vec![]);
    assert!(!m.shows());
    // Typing on reopens it at the top, as a new opening.
    m.update("@sr", 3, &[]);
    m.offer_files("sr", strs(&["a", "b"]));
    assert_eq!((m.cursor, m.opened), (0, 2));
}

#[test]
fn up_down_wrap_and_esc_closes_blur_closes_on_the_file_list_too() {
    let mut m = SlashMenu::default();
    m.update("@", 1, &[]);
    m.offer_files("", strs(&["a", "b", "c"]));
    assert_eq!(m.key("up", "@", &[]), Some(Outcome::Handled));
    assert_eq!(m.cursor, 2);
    assert_eq!(m.key("down", "@", &[]), Some(Outcome::Handled));
    assert_eq!(m.cursor, 0);
    assert_eq!(m.key("escape", "@", &[]), Some(Outcome::Handled));
    assert!(!m.is_open());
    m.update("@a", 2, &[]);
    m.offer_files("a", strs(&["a"]));
    m.blur();
    assert!(!m.shows());
}

#[test]
fn picking_a_file_replaces_the_at_word_up_to_the_caret_and_leaves_the_caret_after_it() {
    let mut m = SlashMenu::default();
    let text = "see @cr and more";
    m.update(text, 7, &[]);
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
    // Tab and a click pick the same way; a lone `@` at the start.
    m.update("@", 1, &[]);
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

    // Typing normal prose while closed does not bump version.
    m.update_cached("hello", 5, &rows_v1, 1);
    assert_eq!(m.version(), v0);

    // Open `/` and capture the Arc pointer for query "".
    m.update_cached("/", 1, &rows_v1, 1);
    assert_ne!(m.version(), v0);
    let first_ptr = match m.view().unwrap().body {
        SuggestBody::Rows { rows, .. } => Arc::as_ptr(&rows) as *const SuggestRow,
        _ => panic!("expected rows"),
    };

    // Filter to `/s`, then backspace back to `/`: hits the per-query cache (same Arc).
    m.update_cached("/s", 2, &rows_v1, 1);
    m.update_cached("/", 1, &rows_v1, 1);
    let second_ptr = match m.view().unwrap().body {
        SuggestBody::Rows { rows, .. } => Arc::as_ptr(&rows) as *const SuggestRow,
        _ => panic!("expected rows"),
    };
    assert_eq!(first_ptr, second_ptr, "re-entering `/` reuses cached rows");

    // Same rev -> refresh_cached is a no-op.
    let v_before_noop = m.version();
    assert!(!m.refresh_cached(&rows_v1, 1));
    assert_eq!(m.version(), v_before_noop);

    // New rev with an added command -> refresh_cached invalidates cache and shows it.
    let rows_v2 = slash_rows(&[cmd("simplify"), cmd("superpowers:tdd"), cmd("verify")]);
    assert!(m.refresh_cached(&rows_v2, 2));
    assert_ne!(m.version(), v_before_noop);
    assert!(shown_names(&m).contains(&"verify"));
}

/// The chat's commands come a moment after `/` was typed, and stand above Clerse's own.
#[test]
fn the_lit_command_stays_lit_when_others_arrive() {
    let few = slash_rows(&[]);
    let all = slash_rows(&[cmd("deep-research"), cmd("simplify")]);
    let lit = |m: &SlashMenu| m.shown[m.cursor].label.clone();
    for cached in [true, false] {
        let mut m = SlashMenu::default();
        m.update_cached("/", 1, &few, 1);
        while !lit(&m).contains("model") {
            m.key("down", "/", &few);
        }
        let (was, at) = (lit(&m), m.cursor);
        match cached {
            true => assert!(m.refresh_cached(&all, 2)),
            false => m.refresh(&all),
        }
        assert_eq!(lit(&m), was);
        assert_eq!(m.cursor, at + 2);
    }
}
