//! Gallery page 3: the shared canvas pieces (C0). Open with `clerse --fixture gallery-parts`.

use super::*;
use gpui::{Bounds, point, size};

/// A stand-in window body: the chat's fill and hairline, so pieces that attach to a window edge
/// have something to attach to.
fn mock_window(r: R) -> Div {
    at(r)
        .bg(color(WINDOW))
        .border(u(2.))
        .border_color(color(WINDOW_HAIRLINE))
        .rounded(u(12.))
}

/// A waiting section at `r` (design px) with its chat, the zones its handles take outlined, its
/// fold dash, its name being edited, and a landing box over the chat's right half.
fn section_demo(r: R) -> Div {
    let rect = Bounds::new(point(r.0, r.1), size(r.2, r.3));
    let zones = (HandleSpec::SECTION.rects(rect).into_iter()).map(|(_, b)| {
        at((b.origin.x, b.origin.y, b.size.width, b.size.height))
            .border(u(1.))
            .border_color(color(ACCENT_OUTLINE))
    });
    div()
        .absolute()
        .size_full()
        .child(
            at(r).child(
                section_frame("Fix the parser", SectionState::Waiting, (r.2, r.3))
                    .title_field(
                        name_field("Fix the parser", "Fix the parser"),
                        r.2 - SECTION_NAME_KEEP,
                    )
                    .on_down(|_, _, _, _| {}),
            ),
        )
        .child(
            at((r.0 + 14., r.1 + 12., r.2 - 28., r.3 - 26.)).child(
                window_frame(false, "Chat")
                    .tile(true)
                    .fill(BRANCH_WINDOW)
                    .child(div()),
            ),
        )
        .children(zones)
        // A tile held over the chat's right half: where it would land.
        .child(at((r.0 + r.2 / 2., r.1 + 12., r.2 / 2. - 14., r.3 - 26.)).child(landing_box()))
}

/// A chat that stands alone in its section: the high tab with title, state and time.
fn alone_demo(r: R) -> Div {
    at(r)
        .child(section_frame("Parser", SectionState::Working, (r.2, r.3)).plain(true))
        .child(
            at((28., 50., r.2 - 56., r.3 - 78.)).child(
                window_frame(true, "Parser")
                    .pill(Pill::Live)
                    .meta("writing")
                    .time("6s"),
            ),
        )
}

/// Three Views windows that share a place: the second shows, the third holds cards of the
/// selected window.
fn views_stack_demo() -> impl IntoElement {
    let tab = |id, label: &'static str, shown, own| RowTab {
        id,
        label: label.into(),
        shown,
        own,
        mark: None,
        tip: None,
    };
    views_window(2, "", (400., 110.), TabTone::Rest, |_, _, _| {}).tabs(vec![
        tab(1, "Views \u{b7} 2", false, false),
        tab(2, "Refs \u{b7} 3", true, false),
        tab(3, "Views 3 \u{b7} 1", false, true),
    ])
}

/// An agents window: a row of tabs as the head of a window, one for each state an agent can be in.
/// `few`: one agent, whose tab stands alone in the row.
fn tab_row_demo(few: bool) -> impl IntoElement {
    let tab = |id, label: &'static str, mark, shown| RowTab {
        id,
        label: label.into(),
        shown,
        own: false,
        mark: Some(mark),
        tip: Some(format!("{label}: its state").into()),
    };
    let tabs = if few {
        vec![tab(1, "Reviewer", SideMark::Running, true)]
    } else {
        vec![
            tab(1, "Reviewer", SideMark::Running, false),
            tab(2, "Tester", SideMark::Stuck, false),
            tab(3, "Explorer", SideMark::Done, true),
            tab(4, "Planner", SideMark::Asks, false),
            tab(5, "Writer", SideMark::Stopped, false),
        ]
    };
    let tone = if few {
        TabTone::Selected
    } else {
        TabTone::Rest
    };
    window_frame(few, "")
        .id(if few {
            "gallery-agent"
        } else {
            "gallery-agents"
        })
        .tile(true)
        .tab_row(tab_row(
            "agent-tab",
            tone,
            tabs,
            "Close this tab",
            |_, _, _| {},
        ))
        .child(div())
}

/// The list of a chat's agents, with one of each state, and two started by another one.
fn side_list_demo() -> Div {
    let row = |depth, mark, name: &str, now: &str, on| SideRow {
        id: 0,
        depth,
        mark,
        name: s(name),
        icon: Some((Icon::AgentClaude, s("Haiku 5.5"))),
        now: s(now),
        nums: s("4 tools \u{b7} 2m"),
        on,
        mono: false,
        stop: false,
    };
    let rows = vec![
        row(0, SideMark::Asks, "Tester", "Run cargo test", false),
        row(0, SideMark::Running, "Reviewer", "Read src/clock.rs", true),
        row(1, SideMark::Running, "Counter", "Grep \"sleep\"", false),
        row(2, SideMark::Done, "Adder", "156", false),
        row(0, SideMark::Done, "Explorer", "Three call sites", false),
        row(0, SideMark::Failed, "Writer", "No such file", false),
    ];
    let rows = (rows.into_iter().zip(0..))
        .map(|(r, id)| SideRow { id, ..r })
        .collect();
    let words = SideWords {
        title: "Agents",
        note: s("1 running \u{b7} 12m"),
        empty: "",
        all: Some("Open all"),
    };
    side_list(words, rows, |_, _, _| {})
}

/// The chips of a head: at rest, one runs, one wants the user, its list is open.
fn side_chips_demo() -> Div {
    let chip = |i: usize, text: &str, hot, running, open| {
        let c = SideChip {
            id: format!("gallery-chip-{i}").into(),
            text: s(text),
            tip: s("Agents"),
            hot,
            running,
            open,
        };
        side_chip(c, std::rc::Rc::new(|_, _| {}))
    };
    div()
        .flex()
        .gap(u(10.))
        .child(chip(0, "2 done", false, false, false))
        .child(chip(1, "3 agents", false, true, false))
        .child(chip(2, "1 asks", true, false, false))
        .child(chip(3, "3 agents", false, true, true))
}

/// What stands under an agent's tab.
fn side_facts_demo() -> Div {
    side_facts(SideFacts {
        task: s("Draft timeout tests"),
        mark: SideMark::Running,
        state: s("Running"),
        steps: vec![
            (s("Read existing tests"), PlanMark::Done),
            (s("Add a fake clock"), PlanMark::Doing),
            (s("Run the suite"), PlanMark::Todo),
        ],
        nums: s("4 tools \u{b7} 2m \u{b7} Haiku 5.5"),
        why: None,
    })
}

/// A Views list in the left popup shell on a chat at `chat` (design px).
fn left_popup_demo(chat: R) -> Div {
    let c = Bounds::new(point(chat.0, chat.1), size(chat.2, chat.3));
    let (top, max_h) = left_popup_place(c);
    let rect = left_popup_rect(c, top, 0.);
    let o = left_popup_origin(rect);
    let row = |name: &str, state: &str, lit: bool| {
        div()
            .flex()
            .items_center()
            .gap(u(10.))
            .px(u(8.))
            .py(u(6.))
            .child(dot(if lit { DotState::Idle } else { DotState::None }))
            .child(text(13., TEXT).flex_1().child(s(name)))
            .child(text(12., TEXT_HINT).child(s(state)))
    };
    let body = div()
        .flex()
        .flex_col()
        .gap(u(2.))
        .child(text_w(15., TEXT, WEIGHT_MEDIUM).px(u(8.)).child("Views"))
        .child(row("design-v0.pdf", "open", true))
        .child(row("Files", "3 changed", false))
        .child(row("Plan", "2 of 5", false));
    div().absolute().size_full().child(mock_window(chat)).child(
        div().absolute().left(u(o.x)).top(u(o.y)).child(left_popup(
            "gallery-left-popup",
            false,
            false,
            Some(max_h),
            LEFT_POPUP_PAD,
            body,
        )),
    )
}

/// The btw history list (three rows, the middle one open and with a branch) in the left popup.
fn btw_list_demo(chat: R) -> Div {
    let c = Bounds::new(point(chat.0, chat.1), size(chat.2, chat.3));
    let (top, max_h) = left_popup_place(c);
    let o = left_popup_origin(left_popup_rect(c, top, 0.));
    let row = |id, q: &str, a: &str, open, has_branch| BtwRow {
        id,
        question: s(q),
        answer: s(a),
        full: vec![Block::Paragraph(vec![Inline::plain(a)])],
        age: s("2 min ago"),
        open,
        has_branch,
        done: true,
    };
    let rows = vec![
        row(3, "Why a Mutex here?", "The pool is shared.", false, false),
        row(
            2,
            "What happens on a dropped socket?",
            "The daemon keeps the turn running and replays what the client missed.",
            true,
            true,
        ),
        row(
            1,
            "Is the order guaranteed?",
            "Yes, per chat.",
            false,
            false,
        ),
    ];
    let list = btw_history_list(
        rows,
        "No btw yet in this chat.",
        std::rc::Rc::new(|_, _, _, _| {}),
    );
    let body = div()
        .flex()
        .flex_col()
        .gap(u(10.))
        .child(text_w(15., TEXT, WEIGHT_BOLD).child("btw history"))
        .child(list);
    div().absolute().size_full().child(mock_window(chat)).child(
        div().absolute().left(u(o.x)).top(u(o.y)).child(left_popup(
            "gallery-btw-list",
            false,
            true,
            Some(max_h),
            LEFT_POPUP_PAD,
            body,
        )),
    )
}

/// The tool panel (three reads and an edited file) on the chat's left edge, and the same panel inside a chat in
/// full screen.
fn tools_panel_demo(chat: R) -> Div {
    let c = Bounds::new(point(chat.0, chat.1), size(chat.2, chat.3));
    let (top, max_h) = left_popup_place(c);
    let o = left_popup_origin(left_popup_rect(c, top, 0.));
    let row = |kind: &str, target: &str, time: &str| ToolsRow {
        kind: s(kind),
        target: s(target),
        time: Some(s(time)),
        counts: None,
        open: kind == "Search",
    };
    let rows = || {
        vec![
            row(
                "Read",
                "crates/clerse-daemon/src/control/permissions.rs",
                "0.4s",
            ),
            row("Search", "per_tool", "0.2s"),
            row("Read", "crates/clerse-ui/src/state/settings.rs", "0.3s"),
            ToolsRow {
                kind: s("Edit"),
                target: s("crates/clerse-ui/src/input.rs"),
                time: None,
                counts: Some((12, 4)),
                open: false,
            },
        ]
    };
    let body = tools_list(
        rows(),
        Some(1),
        std::rc::Rc::new(|_, _, _| {}),
        std::rc::Rc::new(|_, _| {}),
    );
    div().absolute().size_full().child(mock_window(chat)).child(
        div().absolute().left(u(o.x)).top(u(o.y)).child(left_popup(
            "gallery-tools-panel",
            false,
            true,
            Some(max_h),
            LEFT_POPUP_BARE,
            body,
        )),
    )
}

/// The tool panel over a chat in full screen: inside it, 14 px from its left edge.
fn tools_panel_inside_demo(chat: R) -> Div {
    let c = Bounds::new(point(chat.0, chat.1), size(chat.2, chat.3));
    let (top, max_h) = left_popup_place(c);
    let body = tools_list(
        vec![ToolsRow {
            kind: s("Read"),
            target: s("src/settings.rs"),
            time: Some(s("0.3s")),
            counts: None,
            open: false,
        }],
        None,
        std::rc::Rc::new(|_, _, _| {}),
        std::rc::Rc::new(|_, _| {}),
    );
    div().absolute().size_full().child(mock_window(chat)).child(
        div()
            .absolute()
            .left(u(chat.0 + LEFT_POPUP_INSIDE_INSET))
            .top(u(top))
            .child(left_popup_inside(
                "gallery-tools-inside",
                false,
                true,
                Some(max_h),
                LEFT_POPUP_BARE,
                body,
            )),
    )
}

/// The arc fan open on a chat at `chat` (design px): Views (lit) and btw history (with a count).
fn fan_demo(chat: R) -> Div {
    let b = |id: &str, i: Icon, lit: bool, badge: Option<usize>| RoundButton {
        id: s(id),
        tip: s(id),
        icon: i,
        lit,
        badge: badge.and_then(Badge::count),
        on_click: std::rc::Rc::new(|_, _| {}),
    };
    let mid = chat.1 + chat.3 / 2.;
    let buttons = vec![
        b("fan-0", Icon::ViewsPanel, true, None),
        b("fan-1", Icon::History, false, Some(2)),
    ];
    div().absolute().size_full().child(mock_window(chat)).child(
        div().absolute().left(u(chat.0)).top(u(mid)).child(arc_fan(
            buttons,
            WINDOW_HAIRLINE,
            false,
            "gallery-fan",
            1.,
        )),
    )
}

/// A `/` menu bulging out of a composer at `comp` (design px): 8 commands (the last one
/// terminal-only, dimmed), the cursor on the 7th, so the list has scrolled one row.
fn suggest_demo(comp: R) -> Div {
    let c = Bounds::new(point(comp.0, comp.1), size(comp.2, comp.3));
    let names = [
        ("/clear", "fresh session"),
        ("/compact", ""),
        ("/context", "usage"),
        ("/cost", ""),
        ("/effort", "medium"),
        ("/model", "sonnet"),
        ("/plan", "plan mode"),
        ("/vim", "not supported in Clerse"),
    ];
    let rows: Vec<SuggestRow> = names
        .iter()
        .map(|(n, note)| SuggestRow {
            label: s(n),
            matched: 0..1,
            note: (!note.is_empty()).then(|| s(note)),
            dimmed: *n == "/vim",
        })
        .collect();
    let g = suggest_geom(c, 320., rows.len(), SUGGEST_ROW_H, SUGGEST_MAX_ROWS);
    let cursor = 6;
    let scroll = suggest_scroll(cursor, 0., &g);
    let o = g.origin();
    div()
        .absolute()
        .size_full()
        .child(at(comp).bg(color(SUGGEST_BG)).rounded(u(12.)))
        .child(at((o.x, o.y, 0., 0.)).child(suggest_list(
            g,
            &rows,
            cursor,
            scroll,
            false,
            "gallery-suggest",
            std::rc::Rc::new(|_, _, _| {}),
        )))
}

/// The list box with a message instead of rows (`.csug-msg`), over a composer at `comp`.
fn suggest_message_demo(comp: R) -> Div {
    let c = Bounds::new(point(comp.0, comp.1), size(comp.2, comp.3));
    let text = "/vim is not supported in Clerse (it only works in the terminal)";
    let g = suggest_message_geom(c, text);
    let o = g.origin();
    div()
        .absolute()
        .size_full()
        .child(at(comp).bg(color(SUGGEST_BG)).rounded(u(12.)))
        .child(at((o.x, o.y, 0., 0.)).child(suggest_message(g, text, false, "gallery-suggest-msg")))
}

/// Counters: the chat's own line of two (prev disabled), the middle of three, the last, whose
/// number drags. And the message of a branch that is not sent yet.
fn attempts_demo() -> Div {
    let pill = |id: &str, index, count, grab: Option<CountGrab>| {
        let a = Attempts {
            index,
            count,
            names: ["Table", "Env"].map(Into::into).to_vec(),
        };
        let on = std::rc::Rc::new(|_, _: &mut _, _: &mut _| {});
        (div().flex().justify_end()).child(attempts_pill(s(id), &a, on, grab))
    };
    let unsent = bubble_fit(text(14., UNSENT_TEXT).child("Another way"), 14., None);
    div()
        .flex()
        .flex_col()
        .gap(u(10.))
        .child(pill("att-a", 0, 2, None))
        .child(pill("att-b", 1, 3, None))
        .child(pill("att-c", 2, 3, Some(std::rc::Rc::new(|_, _, _| {}))))
        .child((div().flex().justify_end()).child(bubble_unsent(unsent)))
}

/// The files of a sent message over its text: a picture's kept place, a file.
fn sent_files_demo() -> Div {
    let files = [
        sent_picture(s("shot.png"), None, (120., 72.)).into_any_element(),
        sent_file(s("notes.md"), Icon::File).into_any_element(),
    ];
    let said = (div().child(sent_files(files))).child(text(14., TEXT).child("What is wrong here?"));
    bubble_fit(said, 14., None)
}

/// Retry / edit / copy / branch under a stand-in bubble (copy just used: its tick), reply actions
/// (copy / hide / edit), and the bubble's edit form around a stand-in editor.
fn message_actions_demo() -> Div {
    let bubble = bubble_with(text(14., TEXT).child("Add retries to the client"), 14.);
    let editor = text(14., TEXT)
        .child("Add retries with backoff to the client")
        .into_any_element();
    div()
        .flex()
        .flex_col()
        .gap(u(6.))
        .child(bubble)
        .child(div().flex().justify_end().child(message_actions(
            s("gallery"),
            true,
            std::rc::Rc::new(|_, _, _| {}),
        )))
        .child(div().flex().justify_start().child(reply_actions(
            s("gallery"),
            false,
            &ReplyAction::ALL,
            std::rc::Rc::new(|_, _, _| {}),
        )))
        .child(message_edit_form_mode(
            editor,
            14.,
            EditMode::Ask,
            std::rc::Rc::new(|_, _, _| {}),
        ))
}

/// The model picker on its second account, the cursor in the levels: the shown account has fewer
/// models than the first, so its column ends in blanks.
fn model_picker_demo() -> impl IntoElement {
    let account = |look, name: &'static str, models: &[&'static str]| PickerAccount {
        look,
        name: name.into(),
        models: models.iter().map(|m| (*m).into()).collect(),
    };
    let rows = PickerRows {
        accounts: vec![
            account(
                AgentLook::Claude,
                "Claude",
                &["Opus 5.5", "Sonnet 5.5", "Haiku 5.5"],
            ),
            account(AgentLook::Codex, "Codex", &["GPT-5.6 Sol", "GPT-5.6 Terra"]),
        ],
        levels: ["Low", "Medium", "High", "Max"].map(Into::into).to_vec(),
        model_rows: 3,
        level_rows: 4,
        account: Some(0),
        model: Some(0),
        level: Some(2),
        effort: "High".into(),
    };
    let view = PickerView {
        rows: std::sync::Arc::new(rows),
        shown: 1,
        cursor: PickAt::Level(1),
        by_key: false,
    };
    model_picker(text(TYPE_LABEL, TEXT).child("Opus 5.5"), Some(view), None)
}

/// The mode pill: auto quiet, bypass = approvals off.
fn mode_pills_demo() -> Div {
    let pill = |m: &'static str, tone| {
        mode_pill(
            s(&format!("pill-{m}")),
            m,
            tone,
            None,
            std::rc::Rc::new(|_, _| {}),
        )
    };
    div()
        .flex()
        .items_center()
        .gap(u(14.))
        .child(pill("auto", PillTone::Quiet))
        .child(pill("bypass", PillTone::ApprovalsOff))
}

/// The description row, and the field with its bar (a stand-in for the editor).
fn about_demo() -> impl IntoElement {
    let field = div()
        .h(u(about_field_min_h()))
        .text_size(u(ABOUT_SIZE))
        .text_color(color(TEXT))
        .child(s("A line the owner wrote\nand a second one"));
    div()
        .flex()
        .flex_col()
        .child(about_row("Why the tape replay drops lines"))
        .child(about_row("Make the timeout configurable"))
        .child(about_form(
            field.into_any_element(),
            "Enter saves, Shift+Enter newline, Esc cancels",
            "Let Claude write it",
            std::rc::Rc::new(|_, _| {}),
        ))
}

/// A background command: the head of its window while it runs and once it failed, the button back to
/// the end of its output, the quiet lines about one that ended, the line where another account goes
/// on, and a question over everything.
fn shells_demo() -> impl IntoElement {
    let facts = |mark, state, time, stop: bool| {
        let stop = stop.then(|| quiet_button("gallery-stop", "Stop", SIDE_NOTE).into_any_element());
        shell_facts(s("$ npm run dev"), mark, s(state), time, stop)
    };
    let going = RunTime::Going(std::rc::Rc::new(|| 63), |secs| format!("{secs}s"));
    let answers = vec![question_answer("gallery-answer", "Keep the branch").into_any_element()];
    div()
        .flex()
        .flex_col()
        .gap(u(10.))
        .child(facts(SideMark::Running, "Running", going, true))
        .child(facts(
            SideMark::Failed,
            "Failed, exit 1",
            RunTime::Over(s("2s")),
            false,
        ))
        .child(shell_news(
            1.,
            "npm test finished, exit 0",
            quiet_button("gallery-tell", "Tell Claude", SHELL_TELL),
        ))
        .child(shell_news(
            1.,
            "npm test finished, exit 0",
            shell_told(1., "told Claude"),
        ))
        .child(account_line(
            1.,
            "now on Codex \u{b7} 12 older messages left out",
        ))
        .child(
            div()
                .relative()
                .h(u(40.))
                .child(to_end_button("\u{2193} 3 new lines")),
        )
        .child(question_sheet(
            "2 commands still run in this branch.",
            answers,
        ))
}

pub(super) fn parts_page() -> impl IntoElement {
    div()
        .relative()
        .size_full()
        .child(at((40., 24., 600., 16.)).child(caption(
            "C0 shared pieces: hit zones, left popup, arc fan, suggestion list, attempts, mode pill",
        )))
        .child(at((40., 60., 400., 16.)).child(caption("left popup shell (Views list rows)")))
        .child(left_popup_demo((400., 90., 160., 400.)))
        .child(btw_list_demo((40., 560., 160., 300.)))
        .child(at((820., 980., 700., 16.)).child(caption("tool panel: beside the chat, and inside it in full screen")))
        .child(tools_panel_demo((1100., 1000., 100., 190.)))
        .child(tools_panel_inside_demo((1240., 1000., 320., 190.)))
        .child(at((640., 60., 400., 16.)).child(caption("arc fan radial (Views lit, a count)")))
        .child(fan_demo((760., 120., 200., 300.)))
        .child(at((1100., 60., 440., 16.)).child(caption("suggestion list out of the composer (/ menu)")))
        .child(mock_window((1080., 90., 480., 420.)))
        .child(suggest_demo((1092., 360., 456., 92.)))
        .child(at((220., 520., 400., 16.)).child(caption("suggestion list: a message (/vim)")))
        .child(suggest_message_demo((220., 600., 400., 40.)))
        .child(at((640., 440., 400., 16.)).child(caption(
            "chat description row: empty, by Claude, rewriting, and its field",
        )))
        .child(at((640., 466., 400., 160.)).child(about_demo()))
        .child(at((640., 640., 400., 16.)).child(caption("attempts pill: 1/2, 2/3 ran tools, 3/3")))
        .child(at((640., 670., 300., 120.)).child(attempts_demo()))
        .child(at((40., 290., 340., 16.)).child(caption(
            "under your message: retry / edit / copy, and the edit form",
        )))
        .child(at((40., 316., 340., 190.)).child(message_actions_demo()))
        .child(at((1060., 1484., 480., 16.)).child(caption("background commands (shells)")))
        .child(at((1060., 1510., 480., 380.)).child(shells_demo()))
        .child(at((640., 800., 400., 16.)).child(caption(
            "expanded window + floating pill scrollbars (right & bottom)",
        )))
        .child(
            at((640., 830., 400., 140.)).child(
                window_frame(true, "Prefilled chat")
                    .id("gallery-sb-win")
                    .expanded(true)
                    .floating_scroll_v(floating_scrollbar(
                        "gallery-sb-v",
                        ScrollAxis::Vertical,
                        ScrollbarGeom::compute(140., 140., 560., 140.).unwrap(),
                    ))
                    .floating_scroll_h(
                        floating_scrollbar(
                            "gallery-sb-h",
                            ScrollAxis::Horizontal,
                            ScrollbarGeom::compute(400., 400., 1200., 200.).unwrap(),
                        )
                        .active(true),
                    )
                    .child(div().size_full()),
            ),
        )
        .child(at((1100., 640., 440., 16.)).child(caption("mode pill; bypass = the approvals-off cue")))
        .child(at((1100., 670., 440., 30.)).child(mode_pills_demo()))
        .child(at((650., 640., 300., 16.)).child(caption("chat switcher (Ctrl+Tab), cursor on row 2")))
        .child(at((650., 660., 330., 190.)).child(chat_switcher(
            [
                ("Permission timeouts", "2 branches", "waiting on you", SectionState::Waiting, true),
                ("Survive a daemon restart", "1 branch", "working", SectionState::Working, false),
                ("Tidy tree", "no branches", "idle", SectionState::Idle, false),
            ]
            .map(|(t, b, st, state, current)| SwitcherRow {
                title: t.into(),
                branches: b.into(),
                status: st.into(),
                state,
                current,
            })
            .to_vec(),
            Some(1),
        )))
        .child(at((40., 1000., 480., 16.)).child(caption("composer of a window nobody types in")))
        .child(at((40., 1026., 480., 130.)).child(
            Composer::full(
                text(TYPE_BODY, TEXT_PLACEHOLDER).child("Agents are read only for now"),
                FullComposer { fill: WINDOW, quiet: false,
                    busy: false,
                    turn: false,
                agents: 0,
                    status: None,
                    branch: "agent".into(),
                    mode: "normal".into(),
                    context: meter(0.05, None, "9.2k"),
                    model: "Haiku 5.5".into(),
                    effort: "".into(),
                },
            )
            .off(),
        ))
        .child(at((40., 640., 300., 16.)).child(caption("section: tab, tile, handles")))
        .child(section_demo((40., 704., 300., 170.)))
        .child(at((1430., 730., 160., 16.)).child(caption("Views window")))
        .child(at((1430., 756., 160., 130.)).child(views_window(
            1,
            "Views \u{b7} 2",
            (160., 130.),
            TabTone::Selected,
            |_, _, _| {},
        )))
        .child(at((1446., 800., 60., 70.)).child(landing_box()))
        .child(at((40., 1180., 260., 16.)).child(caption("Views windows in one place; symbols")))
        .child(at((40., 1206., 400., 110.)).child(views_stack_demo()))
        .child(at((600., 1150., 300., 16.)).child(caption("section: a chat alone in it")))
        .child(alone_demo((600., 1206., 410., 126.)))
        .child(at((40., 1336., 400., 16.)).child(caption("agents window: a tab each, in a window's head")))
        .child(at((40., 1362., 640., 100.)).child(tab_row_demo(false)))
        .child(at((700., 1362., 300., 100.)).child(tab_row_demo(true)))
        .child(at((600., 1484., 160., 16.)).child(caption("sent files")))
        .child(at((600., 1510., 300., 170.)).child(sent_files_demo()))
        .child(at((40., 1484., 300., 16.)).child(caption("model picker: accounts, models, levels")))
        .child(at((40., 1724., 100., 20.)).child(model_picker_demo()))
        .child(at((356., 640., 280., 16.)).child(caption("agents: list, chips, facts")))
        .child(at((356., 660., 272., 230.)).child(side_list_demo()))
        .child(at((1030., 1336., 420., 24.)).child(side_chips_demo()))
        .child(at((1030., 1372., 520., 90.)).child(side_facts_demo()))
        .child(at((480., 1240., 24., 24.)).child(
            views_symbol(1, symbol_tip("Views 4", 3), |_, _| {}).own(true),
        ))
        .child(at((511., 1240., 24., 24.)).child(
            views_symbol(2, symbol_tip("Refs", 1), |_, _| {}),
        ))
        .child(at((542., 1240., 24., 24.)).child(
            views_symbol(3, symbol_tip("Views 5", 2), |_, _| {}).dim(true),
        ))
        .child(at((1100., 950., 200., 16.)).child(caption("minimap folded: Map")))
        .child(at((1300., 947., 76., 22.)).child(minimap_header_on(true, None).w_full()))
        .child(at((1100., 730., 440., 16.)).child(caption("image view (.tv-img checkerboard + .tv-bar)")))
        .child(
            at((1100., 756., 320., 180.))
                .rounded(u(10.))
                .overflow_hidden()
                .border_1()
                .border_color(color(WINDOW_HAIRLINE))
                .child(image_view(
                    0,
                    div()
                        .w(u(120.))
                        .h(u(72.))
                        .rounded(u(4.))
                        .bg(color(WINDOW_RAISED))
                        .into_any_element(),
                    Some((120, 72)),
                    s("ref-t3code.png · 1280×720"),
                    std::rc::Rc::new(|_, _| {}),
                )),
        )
        .child(at((1100., 520., 270., 16.)).child(caption("diff head, file row; empty card right")))
        .child(
            at((1100., 540., 270., 40.))
                .child(diff_head("crates/clerse-daemon/src/settings.rs", 560., true, 5, 3, 2)),
        )
        .child(
            at((1100., 584., 270., 40.))
                .child(code_row(
                    12,
                    &[
                        CodeRun::new("pub", SYN_KEYWORD),
                        CodeRun::new(" struct ", CODE_TEXT),
                        CodeRun::new("Settings", SYN_TYPE),
                        CodeRun::new(" { // 4", SYN_COMMENT),
                    ],
                )),
        )
        .child(
            at((1380., 520., 190., 230.))
                .child(blank_card(0, "Drop an image", std::rc::Rc::new(|_, _| {}))),
        )
}
