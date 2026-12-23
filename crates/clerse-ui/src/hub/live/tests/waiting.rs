//! Waiting (H6, docs/artifact/menu.js `makeWaiting`): the sheet's list, its selection, every key,
//! the countdown, the say line and the sidebar's badge.
use super::*;

/// "here" (chat "mine", reply node 2) and "there" (chat "theirs", reply node 4). Waiting: a
/// Bash on here (41 s left), an Edit on there (10 s left) and a WebFetch on a canvas not listed
/// yet (2:05 left), given out of order.
fn asks() -> Live {
    let mut l = live(vec![
        (project(1, "here", 0), turn(1, None, "mine", NOW)),
        (
            project(2, "there", 0),
            turn(3, None, "theirs", NOW - 60 * MIN),
        ),
    ]);
    let mut a = req("a", 2, 4, "Edit", json!({"file_path": "/x/y.rs"}));
    a.deadline_ms = Some(NOW + 10_000);
    let b = req("b", 1, 2, "Bash", json!({"command": "make"}));
    let mut z = req("z", 9, 99, "WebFetch", json!({"url": "https://e.x/a"}));
    z.deadline_ms = Some(NOW + 125_000);
    l.pending = vec![b, z, a];
    l
}

/// Waiting opened from the sidebar row.
fn opened(l: &Live) -> MenuState {
    let mut st = MenuState::default();
    click(&mut st, l, Click::Waiting);
    st
}

/// The open row: its index and body.
fn open_row(w: &Waiting) -> (usize, WaitOpen) {
    let (i, r) = w
        .rows
        .iter()
        .enumerate()
        .find(|(_, r)| r.open.is_some())
        .expect("a row is open");
    (i, r.open.clone().unwrap())
}

fn respond(id: &str, decision: Decision, message: Option<&str>) -> Call {
    Call::PermissionRespond {
        request_id: id.into(),
        decision,
        updated_input: None,
        message: message.map(str::to_string),
    }
}

/// The calls the held answers send once their undo window is over.
fn sent(st: &mut MenuState, l: &Live) -> Vec<Call> {
    (0..HOLD_TICKS)
        .flat_map(|_| due(st, &l.pending, l.now_ms))
        .collect()
}

#[test]
fn waiting_lists_every_request_soonest_first() {
    let l = asks();
    let st = opened(&l);
    assert_eq!(st.layer, Layer::Waiting);
    let w = waiting_of(&l, &st);
    let rows: Vec<_> = w
        .rows
        .iter()
        .map(|r| {
            (
                r.text.as_str(),
                r.place.as_str(),
                r.clock.as_deref().unwrap(),
                r.soon,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("/x/y.rs", "there / theirs", "0:10", true),
            ("make", "here / mine", "0:41", true),
            ("e.x/a", "workspace 9", "2:05", false),
        ]
    );
    let glyphs: Vec<_> = w.rows.iter().map(|r| r.glyph).collect();
    assert_eq!(glyphs, [Glyph::Diff, Glyph::Terminal, Glyph::Search]);
    assert_eq!((w.title.as_str(), w.count), ("Waiting", Some(3)));
    // Opening selects the first row; the list behind the sheet has no cursor.
    assert_eq!(open_row(&w).0, 0);
    assert!(
        scene(&l, &st)
            .screen
            .unwrap()
            .main
            .table
            .rows()
            .all(|r| !r.cursor)
    );
}

#[test]
fn the_sidebar_badge_counts_what_still_waits() {
    let l = asks();
    let mut st = MenuState::default();
    assert_eq!(home_badge(&l, &st), Some(3));
    // A held answer reads as decided: the badge falls at once.
    st = opened(&l);
    key(&mut st, &l, "n");
    assert_eq!(home_badge(&l, &st), Some(2));
    let none = Live {
        pending: vec![],
        ..asks()
    };
    assert_eq!(home_badge(&none, &MenuState::default()), None);
}

fn home_badge(l: &Live, st: &MenuState) -> Option<u32> {
    scene(l, st).screen.unwrap().shell.sidebar.waiting.count
}

#[test]
fn j_and_k_move_the_open_row_and_stop_at_the_ends() {
    let l = asks();
    let mut st = opened(&l);
    keys(&mut st, &l, &["k"]);
    assert_eq!(open_row(&waiting_of(&l, &st)).0, 0);
    keys(&mut st, &l, &["j"]);
    let w = waiting_of(&l, &st);
    let (i, o) = open_row(&w);
    assert_eq!(i, 1);
    // Only the selected row is open, its text hidden behind the accent header.
    assert_eq!(w.rows.iter().filter(|r| r.open.is_some()).count(), 1);
    assert_eq!(
        o.buttons
            .iter()
            .map(|b| (b.key.as_str(), b.label.as_str()))
            .collect::<Vec<_>>(),
        [
            ("y", "allow once"),
            ("a", "always allow Bash in this project"),
            ("n", "deny"),
            ("N", "deny, say why"),
            ("↵", "open thread"),
        ]
    );
    keys(&mut st, &l, &["down", "j", "j"]);
    assert_eq!(open_row(&waiting_of(&l, &st)).0, 2);
    keys(&mut st, &l, &["up"]);
    assert_eq!(open_row(&waiting_of(&l, &st)).0, 1);
    // A click selects a row too.
    click(&mut st, &l, Click::Row(2));
    assert_eq!(open_row(&waiting_of(&l, &st)).0, 2);
}

#[test]
fn y_holds_an_allow_once_and_the_next_request_slides_in() {
    let l = asks();
    let mut st = opened(&l);
    keys(&mut st, &l, &["j"]);
    assert_eq!(key(&mut st, &l, "y"), None);
    assert_eq!(st.toast_text(), Some("Allowed once: Bash make · u undoes"));
    // The row left; the one after it is open in its place.
    let w = waiting_of(&l, &st);
    assert_eq!(w.count, Some(2));
    assert_eq!(open_row(&w).0, 1);
    assert_eq!(w.rows[1].text, "e.x/a");
    assert_eq!(w.say.as_ref().map(|t| t.text.as_str()), st.toast_text());
    assert_eq!(sent(&mut st, &l), [respond("b", Decision::Allow, None)]);
    // The last row decided: the one before it is selected.
    let mut st = opened(&l);
    keys(&mut st, &l, &["j", "j", "y"]);
    assert_eq!(open_row(&waiting_of(&l, &st)).0, 1);
}

#[test]
fn a_holds_allow_always_and_names_the_tool_and_project() {
    let l = asks();
    let mut st = opened(&l);
    // The rule is per tool, so the button and the toast name the exact tool (never "edits").
    let w = waiting_of(&l, &st);
    let a = open_row(&w)
        .1
        .buttons
        .iter()
        .find(|b| b.key == "a")
        .cloned();
    assert_eq!(
        a.map(|b| b.label),
        Some("always allow Edit in this project".to_string())
    );
    key(&mut st, &l, "a");
    assert_eq!(
        st.toast_text(),
        Some("Always allowed Edit in there: Edit /x/y.rs · u undoes")
    );
    assert_eq!(
        sent(&mut st, &l),
        [respond("a", Decision::AllowAlways, None)]
    );
}

#[test]
fn n_denies_and_capital_n_asks_why_first() {
    let l = asks();
    let mut st = opened(&l);
    key(&mut st, &l, "n");
    assert_eq!(st.toast_text(), Some("Denied: Edit /x/y.rs · u undoes"));
    assert_eq!(sent(&mut st, &l), [respond("a", Decision::Deny, None)]);

    // N opens the reply box under the open row; Esc closes it and Waiting stays.
    let mut st = opened(&l);
    keys(&mut st, &l, &["N", "x", "escape"]);
    let w = waiting_of(&l, &st);
    assert_eq!(open_row(&w).1.reply, None);
    assert_eq!(st.layer, Layer::Waiting);
    assert!(st.held.is_empty());
    keys(&mut st, &l, &["N", "b", "u", "s", "y"]);
    assert_eq!(
        open_row(&waiting_of(&l, &st)).1.reply.as_deref(),
        Some("busy")
    );
    key(&mut st, &l, "enter");
    assert_eq!(
        st.toast_text(),
        Some("Denied, told Claude \"busy\" · u undoes")
    );
    assert_eq!(
        sent(&mut st, &l),
        [respond("a", Decision::Deny, Some("busy"))]
    );
    // An empty reason is a plain deny.
    let mut st = opened(&l);
    keys(&mut st, &l, &["N", "enter"]);
    assert_eq!(st.toast_text(), Some("Denied: Edit /x/y.rs · u undoes"));
}

#[test]
fn u_takes_the_last_answer_back_and_selects_it_again() {
    let l = asks();
    let mut st = opened(&l);
    keys(&mut st, &l, &["j", "y"]);
    assert_eq!(key(&mut st, &l, "u"), None);
    assert_eq!(st.toast_text(), Some("undid allowed once: Bash make"));
    let w = waiting_of(&l, &st);
    assert_eq!((w.count, open_row(&w).0), (Some(3), 1));
    assert!(sent(&mut st, &l).is_empty());
    // ctrl-r holds it again. With nothing held, u and ctrl-r stay on Waiting's answers: they
    // never reach the Hub's stack (which could restore a removed always-allow rule).
    key(&mut st, &l, "ctrl-r");
    assert_eq!(st.toast_text(), Some("redid allowed once: Bash make"));
    assert_eq!(sent(&mut st, &l), [respond("b", Decision::Allow, None)]);
    assert_eq!(key(&mut st, &l, "u"), None);
    assert_eq!(st.toast_text(), Some("Nothing to undo"));
    assert_eq!(key(&mut st, &l, "ctrl-r"), None);
    assert_eq!(st.toast_text(), Some("Nothing to redo"));
}

#[test]
fn c_copies_the_request_as_asked() {
    let script = "set -e\ncargo test";
    let mut l = asks();
    l.pending
        .push(req("s", 1, 2, "Bash", json!({"command": script})));
    l.pending.last_mut().unwrap().deadline_ms = Some(NOW + 200_000);
    let mut st = opened(&l);
    // An edit copies its file's path.
    assert_eq!(key(&mut st, &l, "c"), Some(Action::Copy("/x/y.rs".into())));
    let first = open_row(&waiting_of(&l, &st))
        .1
        .copied
        .expect("Copied shows");
    keys(&mut st, &l, &["j"]);
    assert_eq!(key(&mut st, &l, "c"), Some(Action::Copy("make".into())));
    // A second copy shows "Copied" again.
    assert!(open_row(&waiting_of(&l, &st)).1.copied > Some(first));
    keys(&mut st, &l, &["j"]);
    assert_eq!(
        key(&mut st, &l, "c"),
        Some(Action::Copy("https://e.x/a".into()))
    );
    keys(&mut st, &l, &["j"]);
    assert_eq!(key(&mut st, &l, "c"), Some(Action::Copy(script.into())));
    // The Copy button presses c.
    assert_eq!(
        click(&mut st, &l, Click::Key(KeyBtn::Copy)),
        Some(Action::Copy(script.into()))
    );
}

#[test]
fn enter_opens_the_requests_thread() {
    let l = asks();
    let mut st = opened(&l);
    keys(&mut st, &l, &["j"]);
    let open = Some(Action::Open {
        project: 1,
        node: Some(2),
    });
    assert_eq!(key(&mut st, &l, "enter"), open);
    assert_eq!(click(&mut st, &l, Click::Key(KeyBtn::Enter)), open);
}

#[test]
fn questions_are_only_denied_or_opened_here() {
    let q = json!({"questions": [{"question": "Which DB?", "header": "DB",
        "options": [{"label": "SQLite", "description": ""}]}]});
    let l = Live {
        pending: vec![req("q", 1, 2, "AskUserQuestion", q)],
        ..live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))])
    };
    let mut st = opened(&l);
    let w = waiting_of(&l, &st);
    assert_eq!(w.rows[0].text, "Which DB?");
    assert_eq!(w.rows[0].glyph, Glyph::Message);
    let labels: Vec<_> = open_row(&w)
        .1
        .buttons
        .iter()
        .map(|b| b.key.clone())
        .collect();
    assert_eq!(labels, ["n", "N", "↵"]);
    // c copies the question; y and a (keys or buttons) answer nothing; n denies.
    assert_eq!(
        key(&mut st, &l, "c"),
        Some(Action::Copy("Which DB?".into()))
    );
    assert_eq!(keys(&mut st, &l, &["y", "a"]), []);
    click(&mut st, &l, Click::Key(KeyBtn::Allow));
    assert!(st.held.is_empty());
    keys(&mut st, &l, &["n", "y"]);
    assert_eq!(st.held.len(), 1);
    assert_eq!(sent(&mut st, &l), [respond("q", Decision::Deny, None)]);
}

#[test]
fn the_bar_is_the_share_of_the_requests_span_left() {
    let mut l = asks();
    l.pending.retain(|r| r.request_id == "b");
    let st = opened(&l);
    let bar = |l: &Live| open_row(&waiting_of(l, &st)).1.bar;
    // Asked 19 s ago, 41 s left of 60.
    let b = bar(&l).unwrap();
    assert!((b.fraction - 41. / 60.).abs() < 1e-6, "{b:?}");
    assert_eq!(b.left_ms, 41_000);
    // The clock moves: 20 s later, 21 of 60 left.
    l.now_ms = NOW + 20_000;
    let b = bar(&l).unwrap();
    assert!((b.fraction - 21. / 60.).abs() < 1e-6, "{b:?}");
    assert_eq!(waiting_of(&l, &st).rows[0].clock.as_deref(), Some("0:21"));
    // Past the deadline (the daemon has not said yet): empty, never below.
    l.now_ms = NOW + 50_000;
    assert_eq!(
        bar(&l),
        Some(Countdown {
            request: "b".into(),
            fraction: 0.,
            left_ms: 0
        })
    );
    // A request from an older daemon has no start: no bar rather than a guessed one.
    l.pending[0].requested_at = None;
    assert_eq!(bar(&l), None);
}

#[test]
fn nothing_waiting_says_so() {
    let l = live(vec![(project(1, "p", 0), vec![])]);
    let st = opened(&l);
    let w = waiting_of(&l, &st);
    assert_eq!(
        (w.rows.len(), w.count, w.empty.as_deref()),
        (0, None, Some("Nothing waiting"))
    );
    assert!(scene(&l, &st).cursors().is_empty());
}

#[test]
fn e_shows_all_of_a_long_request_and_less_again() {
    let mut l = asks();
    l.pending.retain(|r| r.request_id == "b");
    let mut st = opened(&l);
    let expanded = |st: &MenuState| open_row(&waiting_of(&l, st)).1.code.expanded;
    assert!(!expanded(&st));
    key(&mut st, &l, "e");
    assert!(expanded(&st));
    click(&mut st, &l, Click::Key(KeyBtn::Expand));
    assert!(!expanded(&st));
}

/// The Hub must not offer to allow an edit without a way to see it.
#[test]
fn e_shows_what_an_edit_changes() {
    let mut l = asks();
    let write = json!({"file_path": "/x/y.rs", "content": "fn a() {}\nlet \u{202e}b = 1;"});
    l.pending = vec![req("a", 2, 4, "Write", write)];
    let mut st = opened(&l);
    let shown = |st: &MenuState| {
        let code = open_row(&waiting_of(&l, st)).1.code;
        let text = |line: &Vec<Tok>| line.iter().map(|t| t.text.as_str()).collect::<String>();
        (code.change, code.lines.iter().map(text).collect::<Vec<_>>())
    };
    let path = "Write /x/y.rs +2 \u{2212}0".to_string();
    assert_eq!(shown(&st), (true, vec![path.clone()]));
    key(&mut st, &l, "e");
    let rows = ["+ fn a() {}".into(), "+ let \u{fffd}b = 1;".into()];
    assert_eq!(shown(&st).1, [&[path][..], &rows].concat());
    // An edit that says nothing of its change has nothing to open, and the row says so.
    l.pending = vec![req(
        "b",
        2,
        4,
        "Edit",
        json!({"file_path": "/x/\u{202e}y.rs"}),
    )];
    let w = waiting_of(&l, &opened(&l));
    let open = open_row(&w).1;
    assert!(!open.code.change);
    assert_eq!(open.code.lines[0].last().unwrap().text, "\u{fffd}y.rs");
    let covers = crate::derive::always_covers(&l.pending[0]).unwrap();
    assert_eq!(open.details, ["does not say what it changes", &covers]);
}

/// The code box lays a request out by the parts it knows; the others are said under it.
#[test]
fn a_request_of_claudes_says_all_of_its_input() {
    let mut l = asks();
    let mut open = |tool: &str, input: Value| {
        l.pending = vec![req("a", 2, 4, tool, input)];
        l.pending[0].allow = clerse_protocol::Allow::Once;
        let o = open_row(&waiting_of(&l, &opened(&l))).1;
        let text = |line: &Vec<Tok>| line.iter().map(|t| t.text.as_str()).collect::<String>();
        let code: Vec<_> = o.code.lines.iter().map(text).collect();
        (code.join("\n"), o.details, o.reason)
    };
    let fetch = json!({"url": "https://a.example/x", "prompt": "Read it"});
    let (code, details, _) = open("WebFetch", fetch);
    assert_eq!(code, "Fetch https://a.example/x");
    assert_eq!(details, ["prompt = \"Read it\""]);
    let search = json!({"query": "q", "allowed_domains": ["a.example"]});
    let (_, details, _) = open("WebSearch", search);
    assert_eq!(details, ["allowed_domains = [\"a.example\"]"]);
    let run = json!({"command": "ls", "description": "List", "dangerouslyDisableSandbox": true});
    let (_, details, reason) = open("Bash", run);
    assert_eq!(details, ["runs outside the sandbox"]);
    assert_eq!(reason.as_deref(), Some("List"));
    // In a shape we do not know: as it came.
    for tool in ["Bash", "WebFetch"] {
        let (code, ..) = open(tool, json!({"command": ["ls"], "url": 5}));
        assert!(code.contains("\"ls\"") && code.contains("5"), "{code}");
    }
}

#[test]
fn the_keys_sheet_is_modal() {
    let l = asks();
    let mut st = opened(&l);
    key(&mut st, &l, "?");
    let k = scene(&l, &st).keys.expect("the keys sheet is up");
    assert_eq!(k.title, "Keys: Waiting");
    assert_eq!(k.groups[0].rows[6], ("c".into(), "Copy the request".into()));
    // Under it no key acts and no row takes a click; Esc closes only the sheet.
    assert_eq!(keys(&mut st, &l, &["j", "y", "enter", "c"]), []);
    click(&mut st, &l, Click::Row(2));
    assert!(st.held.is_empty());
    assert_eq!(open_row(&waiting_of(&l, &st)).0, 0);
    key(&mut st, &l, "escape");
    assert!(scene(&l, &st).keys.is_none());
    assert_eq!(st.layer, Layer::Waiting);
    // `?` toggles it, and so does the header's "? keys"; a click beside it closes it.
    click(&mut st, &l, Click::Key(KeyBtn::Keys));
    assert!(st.keys);
    click(&mut st, &l, Click::Dismiss);
    assert!(!st.keys);
    assert_eq!(st.layer, Layer::Waiting);
}

#[test]
fn esc_closes_waiting_and_its_say_line_goes_with_it() {
    let l = asks();
    let mut st = opened(&l);
    key(&mut st, &l, "n");
    key(&mut st, &l, "escape");
    assert_eq!(st.layer, Layer::None);
    let sc = scene(&l, &st);
    assert_eq!((sc.overlay, sc.toast), (None, None));
    // The held answer still goes out.
    assert_eq!(sent(&mut st, &l).len(), 1);
    // A click on the scrim closes it too; the Hub's toast does not follow onto the sheet.
    st.say("Deleted Reading · u undoes");
    click(&mut st, &l, Click::Waiting);
    assert_eq!(waiting_of(&l, &st).say, None);
    click(&mut st, &l, Click::Dismiss);
    assert_eq!(st.layer, Layer::None);
}

#[test]
fn a_timeout_over_waiting_is_said() {
    let l = asks();
    let r = l.pending[0].clone();
    let mut st = opened(&l);
    timed_out(&mut st, &r, None);
    assert_eq!(st.toast_text(), Some("Timed out, denied: Bash make"));
    let mut st = MenuState::default();
    timed_out(&mut st, &r, None);
    assert_eq!(st.toast_text(), None);
}

#[test]
fn a_key_for_a_request_that_left_answers_nothing() {
    let mut l = asks();
    let mut st = opened(&l);
    assert_eq!(st.request.as_deref(), Some("a"));
    // a times out before y lands: y answers nothing and pins b, the one now shown.
    l.pending.retain(|r| r.request_id != "a");
    assert_eq!(key(&mut st, &l, "y"), None);
    assert!(st.held.is_empty());
    assert_eq!(st.request.as_deref(), Some("b"));
    // A reason typed for b is dropped if b resolves before Enter.
    keys(&mut st, &l, &["N", "n", "o"]);
    l.pending.retain(|r| r.request_id != "b");
    assert_eq!(key(&mut st, &l, "enter"), None);
    assert!(st.held.is_empty());
}

#[test]
fn decision_keys_and_buttons_do_nothing_outside_waiting() {
    let l = asks();
    let mut st = MenuState::default();
    // (`c` on the list is Home's open alias: `j_k_enter_and_c_walk_and_open_workspaces`.)
    let acts = keys(&mut st, &l, &["y", "a", "N", "e"]);
    assert!(acts.is_empty(), "{acts:?}");
    for b in [KeyBtn::Allow, KeyBtn::Always, KeyBtn::Deny, KeyBtn::Copy] {
        assert_eq!(click(&mut st, &l, Click::Key(b)), None);
    }
    assert!(st.held.is_empty());
}

#[test]
fn a_command_opens_one_step_per_line_and_paths_read_from_home() {
    let mut l = asks();
    l.home = Some("/home/me".into());
    l.pending = vec![
        req(
            "c",
            1,
            2,
            "Bash",
            json!({"command": "cd x && make | tee log ; echo $?"}),
        ),
        req(
            "e",
            1,
            2,
            "Write",
            json!({"file_path": "/home/me/.config/a/b/c.toml"}),
        ),
    ];
    l.pending[1].deadline_ms = l.pending[1].deadline_ms.map(|at| at + 1);
    let mut st = opened(&l);
    let text = |toks: &[Tok]| toks.iter().map(|t| t.text.as_str()).collect::<String>();
    let code = open_row(&waiting_of(&l, &st)).1.code;
    let lines: Vec<String> = code.lines.iter().map(|l| text(l)).collect();
    assert_eq!(lines, ["cd x", "  && make", "  | tee log", "  ; echo $?"]);
    assert!(!code.numbered);
    key(&mut st, &l, "j");
    let w = waiting_of(&l, &st);
    assert_eq!(w.rows[1].text, "~/.config/…/c.toml");
    let line = &open_row(&w).1.code.lines[0];
    assert_eq!(
        line.iter()
            .map(|t| (t.text.as_str(), t.tone))
            .collect::<Vec<_>>(),
        [
            ("Write ", Tone::Dim),
            ("~/.config/a/b/", Tone::Dim),
            ("c.toml", Tone::Lit)
        ]
    );
}

#[test]
fn redo_selects_the_request_shown_so_the_next_key_answers_it() {
    let l = asks();
    let mut st = opened(&l);
    // y holds a, u takes it back, ctrl-r holds it again: b slides into a's row and is open.
    keys(&mut st, &l, &["y", "u", "ctrl-r"]);
    let w = waiting_of(&l, &st);
    assert_eq!(open_row(&w).0, 0);
    assert_eq!(w.rows[0].text, "make");
    assert_eq!(st.request.as_deref(), Some("b"));
    // y answers b, the request shown, not nothing.
    key(&mut st, &l, "y");
    assert_eq!(st.toast_text(), Some("Allowed once: Bash make · u undoes"));
    assert_eq!(
        sent(&mut st, &l),
        [
            respond("a", Decision::Allow, None),
            respond("b", Decision::Allow, None)
        ]
    );
}

#[test]
fn u_skips_answers_whose_request_left() {
    let mut l = asks();
    let mut st = opened(&l);
    // y holds a, then j and y hold z (b slid into a's row, z follows it).
    keys(&mut st, &l, &["y", "j", "y"]);
    assert_eq!(st.held.len(), 2);
    // z resolves elsewhere before u: u takes a back, not z, and selects a.
    l.pending.retain(|r| r.request_id != "z");
    key(&mut st, &l, "u");
    assert_eq!(st.toast_text(), Some("undid allowed once: Edit /x/y.rs"));
    assert!(st.held.is_empty());
    assert_eq!((st.request.as_deref(), st.row), (Some("a"), 0));
    // a held again, then a times out: u finds nothing to take back and says so (it never
    // reaches the Hub's stack), and the dead answer is gone (never sent).
    key(&mut st, &l, "y");
    l.pending.retain(|r| r.request_id != "a");
    st.toast = None;
    assert_eq!(key(&mut st, &l, "u"), None);
    assert_eq!(st.toast_text(), Some("Nothing to undo"));
    assert!(st.held.is_empty() && st.unheld.is_none());
}

#[test]
fn the_reply_box_leaves_with_its_request() {
    // Two waiting: a reason typed for a, then a times out.
    let mut l = asks();
    let mut st = opened(&l);
    let leaves = |l: &mut Live, st: &mut MenuState, id: &str| {
        let at = l.pending.iter().position(|r| r.request_id == id).unwrap();
        request_left(st, &l.pending.remove(at), None);
    };
    keys(&mut st, &l, &["N", "n", "o"]);
    leaves(&mut l, &mut st, "a");
    // b is open in a's row, without a's box.
    let w = waiting_of(&l, &st);
    assert_eq!(w.rows[open_row(&w).0].text, "make");
    assert_eq!(open_row(&w).1.reply, None);
    // What is typed on goes with a's words: it never answers b.
    assert_eq!(key(&mut st, &l, "y"), None);
    assert!(st.held.is_empty());
    key(&mut st, &l, "enter");
    assert_eq!(st.editing, Editing::None);
    assert_eq!(st.take_spill(true).map(|s| s.1).as_deref(), Some("noy"));
    // From then on keys act on Waiting as shown: b is pinned.
    assert_eq!(st.request.as_deref(), Some("b"));
    key(&mut st, &l, "y");
    assert_eq!(st.toast_text(), Some("Allowed once: Bash make · u undoes"));

    // The only request leaves while its box is open: Waiting is empty, and the words are kept.
    let mut l = asks();
    l.pending.retain(|r| r.request_id == "b");
    let mut st = opened(&l);
    keys(&mut st, &l, &["N", "x"]);
    leaves(&mut l, &mut st, "b");
    assert_eq!(
        waiting_of(&l, &st).empty.as_deref(),
        Some("Nothing waiting")
    );
    keys(&mut st, &l, &["escape", "escape"]);
    assert_eq!(st.layer, Layer::None);
    assert_eq!(st.take_spill(true).map(|s| s.1).as_deref(), Some("x"));
}

/// A click on another row closes the reply box: its words go to the chat that asked.
#[test]
fn selecting_another_request_keeps_what_was_typed() {
    let l = asks();
    let mut st = opened(&l);
    keys(&mut st, &l, &["N", "n", "o"]);
    click(&mut st, &l, Click::Row(1));
    assert_eq!((st.editing, st.text.as_str()), (Editing::None, ""));
    assert_eq!(st.take_spill(true).map(|s| s.1).as_deref(), Some("no"));
}

#[test]
fn a_question_with_no_text_shows_and_copies_its_input() {
    let input = json!({"questions": []});
    let l = Live {
        pending: vec![req("q", 1, 2, "AskUserQuestion", input.clone())],
        ..live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))])
    };
    let mut st = opened(&l);
    let json = serde_json::to_string_pretty(&input).unwrap();
    let code: Vec<String> = open_row(&waiting_of(&l, &st))
        .1
        .code
        .lines
        .iter()
        .map(|l| l.iter().map(|t| t.text.as_str()).collect())
        .collect();
    assert_eq!(code, json.lines().collect::<Vec<_>>());
    assert_eq!(key(&mut st, &l, "c"), Some(Action::Copy(json)));
}

#[test]
fn a_request_with_only_its_tool_is_named_once() {
    let l = Live {
        pending: vec![req("b", 1, 2, "Bash", json!({"command": ""}))],
        ..live(vec![(project(1, "p", 0), turn(1, None, "go", NOW))])
    };
    let mut st = opened(&l);
    key(&mut st, &l, "n");
    assert_eq!(st.toast_text(), Some("Denied: Bash · u undoes"));
}

#[test]
fn another_clis_request_says_what_it_is_and_hides_nothing() {
    let shown = |tool: &str, kind, input| {
        let mut l = asks();
        let mut r = req("f", 1, 2, tool, input);
        r.deadline_ms = Some(NOW + 1_000);
        r.driver = clerse_protocol::Driver::Codex;
        r.kind = kind;
        l.pending = vec![r];
        let (_, o) = open_row(&waiting_of(&l, &opened(&l)));
        let lines = o.code.lines.iter();
        let lines: Vec<String> = lines
            .map(|l| l.iter().map(|t| t.text.as_str()).collect())
            .collect();
        (lines, o.buttons[1].label.clone())
    };
    let any = "any command outside the sandbox";
    let hides = json!({ "command": "ls \u{202e}x" });
    let (lines, always) = shown(any, ToolKind::Command, hides);
    assert_eq!(lines, ["ls \u{fffd}x"]);
    assert_eq!(always, format!("always, in this project: {any}"));
    let host = json!({ "url": "https://a.example" });
    let (lines, _) = shown("network access", ToolKind::Web, host);
    assert_eq!(lines, ["Reach https://a.example"]);
    let (lines, always) = shown(
        "ma\u{200b}il",
        ToolKind::Other,
        json!({ "message": "Send?" }),
    );
    assert_eq!(
        lines,
        ["ma\u{fffd}il", "{", "  \"message\": \"Send?\"", "}"]
    );
    assert_eq!(always, "always, in this project: ma\u{fffd}il");
}

/// As the card on the canvas says it.
#[test]
fn a_request_that_a_rule_raised_says_whose_and_offers_no_always() {
    let mut l = asks();
    let mut r = req("f", 1, 2, "Bash", json!({ "command": "python3 x.py" }));
    r.deadline_ms = Some(NOW + 1_000);
    r.allow = clerse_protocol::Allow::Once;
    r.ask_rule = Some(clerse_protocol::RuleSource::Project);
    l.pending = vec![r];
    let mut st = opened(&l);
    let (_, o) = open_row(&waiting_of(&l, &st));
    let [why] = &o.details[..] else {
        panic!("{:?}", o.details)
    };
    assert!(why.contains("the project's settings"), "{why}");
    assert!(o.buttons.iter().all(|b| b.key != "a"));
    key(&mut st, &l, "a");
    assert_eq!(sent(&mut st, &l), []);
}

#[test]
fn an_ask_of_several_files_names_each_and_what_else_it_covers() {
    let mut l = asks();
    let mut r = req("f", 1, 2, "Edit", json!({}));
    r.deadline_ms = Some(NOW + 1_000);
    r.driver = clerse_protocol::Driver::Codex;
    r.files = ["/w/a.rs", "/w/b.rs"]
        .map(|path| FilePatch {
            path: path.into(),
            ..Default::default()
        })
        .to_vec();
    r.details = vec!["opens /srv for writing".into()];
    r.allow = clerse_protocol::Allow::Once;
    l.pending = vec![r];
    let st = opened(&l);
    let w = waiting_of(&l, &st);
    assert_eq!(w.rows[0].text, "2 files: /w/a.rs, /w/b.rs");
    let (_, o) = open_row(&w);
    let lines: Vec<String> = (o.code.lines.iter())
        .map(|l| l.iter().map(|t| t.text.as_str()).collect())
        .collect();
    assert_eq!(lines, ["/w/a.rs", "/w/b.rs"]);
    assert_eq!(o.details, ["opens /srv for writing"]);
    assert_eq!(o.agent, "Codex");
    // No "always" where the request takes none.
    let keys: String = o.buttons.iter().map(|b| b.key.as_str()).collect();
    assert_eq!(keys, "ynN↵");
}

/// The buttons beside an open reply box lose none of what is typed in it.
#[test]
fn a_button_beside_the_reply_box_keeps_the_words() {
    let l = asks();
    let open = || {
        let mut st = opened(&l);
        keys(&mut st, &l, &["N", "b", "u", "s", "y"]);
        st
    };
    // "deny": they are the reason.
    let mut st = open();
    assert_eq!(click(&mut st, &l, Click::Key(KeyBtn::Deny)), None);
    let denied = [respond("a", Decision::Deny, Some("busy"))];
    assert_eq!(
        (st.editing, sent(&mut st, &l)),
        (Editing::None, denied.into())
    );
    // "deny and say why" once more: still open.
    let mut st = open();
    click(&mut st, &l, Click::Key(KeyBtn::Why));
    assert_eq!((st.editing, st.text.as_str()), (Editing::Why, "busy"));
    // Any other: for the chat's box.
    for b in [KeyBtn::Enter, KeyBtn::Allow] {
        let mut st = open();
        click(&mut st, &l, Click::Key(b));
        assert_eq!(st.take_spill(true).map(|s| s.1).as_deref(), Some("busy"));
    }
}

/// Pasted after the request left: with what was typed, for the chat's box.
#[test]
fn a_paste_after_the_request_left_goes_with_the_words() {
    let mut l = asks();
    let mut st = opened(&l);
    keys(&mut st, &l, &["N", "o", "n"]);
    let gone = l.pending.iter().position(|r| r.request_id == "a").unwrap();
    let gone = l.pending.remove(gone);
    request_left(&mut st, &gone, None);
    assert!(paste_text(&mut st, " ice\nnow"));
    assert_eq!(st.toast_text(), Some("In the chat\u{2019}s box: onice now"));
    assert_eq!(st.take_spill(true), None, "still typing");
    assert_eq!(st.text, "");
    key(&mut st, &l, "enter");
    assert_eq!(
        st.take_spill(true).map(|s| s.1).as_deref(),
        Some("onice now")
    );
}

/// A question that waits for the user stands after those that count down. It says since when, and has
/// no clock and no bar; when its time begins, the bar is full.
#[test]
fn a_question_that_waits_shows_since_when_and_no_countdown() {
    let mut l = asks();
    let mut q = req("q", 1, 2, "AskUserQuestion", json!({}));
    (q.deadline_ms, q.requested_at) = (None, Some(NOW - 20 * MIN));
    l.pending.insert(0, q);
    let mut st = opened(&l);
    click(&mut st, &l, Click::Row(3));
    let w = waiting_of(&l, &st);
    let since = |at| when::since(at, NOW, &l.tz);
    let times: Vec<_> = (w.rows.iter())
        .map(|r| (r.since.clone().unwrap(), r.clock.as_deref()))
        .collect();
    let asked = since(NOW - 19_000);
    assert_eq!(
        times,
        [
            (asked.clone(), Some("0:10")),
            (asked.clone(), Some("0:41")),
            (asked, Some("2:05")),
            (since(NOW - 20 * MIN), None),
        ]
    );
    let (i, open) = open_row(&w);
    assert_eq!((i, open.bar, w.rows[3].soon), (3, None, false));
    // Its answer is held for its undo time, whatever the clock says.
    key(&mut st, &l, "n");
    assert_eq!(due(&mut st, &l.pending, NOW), []);
    let q = &mut l.pending[0];
    (q.deadline_ms, q.counts_from) = (Some(NOW + 60_000), Some(NOW));
    assert_eq!(countdown(&l.pending[0], NOW).unwrap().fraction, 1.);
    let mut st = opened(&l);
    timed_out(&mut st, &l.pending[0], None);
    let says = st.toast_text().unwrap();
    assert!(
        says.starts_with("No answer in time, the agent decides: "),
        "{says}"
    );
    // One that hides an approval was a request for a permission.
    l.pending[0].allow = clerse_protocol::Allow::No;
    let mut st = opened(&l);
    timed_out(&mut st, &l.pending[0], None);
    let says = st.toast_text().unwrap();
    assert!(says.starts_with("Timed out, denied: "), "{says}");
}
