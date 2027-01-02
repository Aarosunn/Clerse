use super::*;
use clerse_protocol::HelperState;
use gpui::{
    App, Bounds, InteractiveElement, IntoElement, RenderOnce, ScrollHandle, SharedString,
    StatefulInteractiveElement, Window, point, size,
};

fn mock_window(r: R) -> Div {
    at(r)
        .bg(color(WINDOW))
        .border(u(2.))
        .border_color(color(WINDOW_HAIRLINE))
        .rounded(u(12.))
}

fn section_demo(r: R) -> Div {
    let zones = (HandleSpec::SECTION.rects((r.2, r.3), 1.).into_iter()).map(|(_, b)| {
        at((
            r.0 + b.origin.x,
            r.1 + b.origin.y,
            b.size.width,
            b.size.height,
        ))
        .border(u(1.))
        .border_color(color(ACCENT_OUTLINE))
    });
    div()
        .absolute()
        .size_full()
        .child(
            at(r).child(
                section_frame("Fix the parser", SectionState::Waiting, (r.2, r.3))
                    .pinned(Some(false))
                    .title_field(
                        name_field("Fix the parser", "Fix the parser"),
                        r.2 - SECTION_NAME_KEEP,
                    ),
            ),
        )
        .child(
            at((r.0 + 14., r.1 + 12., r.2 - 28., r.3 - 26.)).child(
                window_frame(false, "Chat")
                    .tile(true)
                    .fill(BRANCH_WINDOW.claude)
                    .child(div()),
            ),
        )
        .children(zones)
        .child(at((r.0 + r.2 / 2., r.1 + 12., r.2 / 2. - 14., r.3 - 26.)).child(landing_box()))
}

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
        silent: false,
    };
    let rows = vec![
        row(0, SideMark::Asks, "Tester", "Run cargo test", false),
        row(0, SideMark::Running, "Reviewer", "Read src/clock.rs", true),
        row(1, SideMark::Running, "Counter", "Grep \"sleep\"", false),
        row(2, SideMark::Done, "Adder", "156", false),
        row(0, SideMark::Done, "Explorer", "Three call sites", false),
        row(0, SideMark::Failed, "Writer", "No such file", false),
    ];
    let silent = SideRow {
        stop: true,
        silent: true,
        ..row(
            0,
            SideMark::Running,
            "Docs",
            "No sign for 20 minutes",
            false,
        )
    };
    let rows = (rows.into_iter().chain([silent]).zip(0..))
        .map(|(r, id)| SideRow { id, ..r })
        .collect();
    let words = SideWords {
        title: "Agents",
        note: s("1 running \u{b7} 12m"),
        empty: "",
        all: Some("Open all"),
    };
    side_list(words, rows, AgentLook::Claude, |_, _, _| {})
}

fn remote_chips_demo() -> Div {
    let chip = |look, word: Option<&str>, open| {
        let id = s(&format!("gallery-{look:?}-{open}"));
        let (word, tip) = (word.map(s), s("Remote control"));
        let chip = RemoteChip {
            id: id.clone(),
            look,
            word,
            tip,
            open,
            waits: false,
        };
        let frame = window_frame(false, "").id(id).tile(true).fixed(true);
        div()
            .w(u(200.))
            .h(u(24.))
            .child(frame.remote(chip, |_, _| {}, |_, _| {}))
    };
    div().flex().children([
        chip(RemoteLook::Off, None, false),
        chip(RemoteLook::Connecting, Some("connecting"), false),
        chip(RemoteLook::Connected, Some("remote"), false),
        chip(RemoteLook::Connected, Some("remote"), true),
        chip(RemoteLook::Lost, Some("remote lost"), false),
    ])
}

fn remote_panels_demo() -> Div {
    let panel = |look, state: &str, switch: &str, link| {
        let panel = RemotePanel {
            id: s(state).into(),
            look,
            says: RemoteSays {
                state: s(state),
                text: s("What it does, or what is the matter, in a sentence or two."),
                why: (look == RemoteLook::Lost).then(|| s("What Claude Code says.")),
                switch: s(switch),
            },
            link,
            switches: look != RemoteLook::Off,
            agent: AgentLook::Claude,
            on: std::rc::Rc::new(|_, _, _| {}),
        };
        let (top, right, bottom, left) = REMOTE_PAD;
        div()
            .w(u(LEFT_POPUP_W))
            .rounded(u(LEFT_POPUP_RADIUS))
            .bg(color(WINDOW))
            .pt(u(top))
            .pr(u(right))
            .pb(u(bottom))
            .pl(u(left))
            .child(panel)
    };
    let link = "claude.ai/code/session_01AbCdEfGhIjKlMnOpQrStUv";
    let link = RemoteLink {
        qr: Qr::of(link).map(std::rc::Rc::new),
        shown: s(link),
        copied: false,
    };
    div().flex().items_start().gap(u(20.)).children([
        panel(RemoteLook::Off, "Off", "Switch on", None),
        panel(RemoteLook::Connected, "Connected", "Switch off", Some(link)),
        panel(RemoteLook::Lost, "Connection lost", "Switch off", None),
    ])
}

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
        side_chip(c, AgentLook::Claude, std::rc::Rc::new(|_, _| {}))
    };
    div()
        .flex()
        .gap(u(10.))
        .child(chip(0, "2 done", false, false, false))
        .child(chip(1, "3 agents", false, true, false))
        .child(chip(2, "1 asks", true, false, false))
        .child(chip(3, "3 agents", false, true, true))
}

fn side_facts_demo() -> Div {
    side_facts(
        SideFacts {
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
        },
        Some(
            quiet_button("gallery-agent-stop", "Stop", SIDE_NOTE, AgentLook::Claude)
                .into_any_element(),
        ),
        AgentLook::Claude,
    )
}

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
            LeftPopupLook {
                reveal: "gallery-left-popup".into(),
                closing: false,
                lit: false,
                pad: LEFT_POPUP_PAD,
                agent: AgentLook::Claude,
            },
            max_h,
            left_popup_edge(c, top),
            &Reached::default(),
            body,
        )),
    )
}

fn btw_list_demo(chat: R) -> Div {
    let c = Bounds::new(point(chat.0, chat.1), size(chat.2, chat.3));
    let (top, max_h) = left_popup_place(c);
    let o = left_popup_origin(left_popup_rect(c, top, 0.));
    let row = |id, q: &str, a: &str, open, has_branch| BtwRow {
        id,
        question: s(q),
        answer: s(a),
        full: vec![Block::Paragraph(vec![Inline::plain(a)])],
        figures: None,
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
        AgentLook::Claude,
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
            LeftPopupLook {
                reveal: "gallery-btw-list".into(),
                closing: false,
                lit: true,
                pad: LEFT_POPUP_PAD,
                agent: AgentLook::Claude,
            },
            max_h,
            left_popup_edge(c, top),
            &Reached::default(),
            body,
        )),
    )
}

fn tools_panel_demo(chat: R) -> Div {
    let c = Bounds::new(point(chat.0, chat.1), size(chat.2, chat.3));
    let (top, max_h) = left_popup_place(c);
    let o = left_popup_origin(left_popup_rect(c, top, 0.));
    let row = |call, kind: &str, target: &str, time: &str| ToolsRow {
        call,
        kind: s(kind),
        target: s(target),
        note: Some(s(time)),
        counts: None,
        open: kind == "Search",
    };
    let rows = || {
        vec![
            row(
                0,
                "Read",
                "crates/clerse-daemon/src/control/permissions.rs",
                "0.4s",
            ),
            row(1, "Search", "per_tool", "0.2s"),
            row(2, "Read", "crates/clerse-ui/src/state/settings.rs", "0.3s"),
            ToolsRow {
                call: 3,
                kind: s("Edit"),
                target: s("crates/clerse-ui/src/input.rs"),
                note: None,
                counts: Some((12, 4)),
                open: false,
            },
        ]
    };
    let body = tools_list(
        rows(),
        Some(1),
        AgentLook::Claude,
        std::rc::Rc::new(|_, _, _| {}),
        std::rc::Rc::new(|_, _| {}),
    );
    div().absolute().size_full().child(mock_window(chat)).child(
        div().absolute().left(u(o.x)).top(u(o.y)).child(left_popup(
            LeftPopupLook {
                reveal: "gallery-tools-panel".into(),
                closing: false,
                lit: true,
                pad: LEFT_POPUP_BARE,
                agent: AgentLook::Claude,
            },
            max_h,
            left_popup_edge(c, top),
            &Reached::default(),
            body,
        )),
    )
}

fn tools_panel_inside_demo(chat: R) -> Div {
    let c = Bounds::new(point(chat.0, chat.1), size(chat.2, chat.3));
    let (top, max_h) = left_popup_place(c);
    let body = tools_list(
        vec![ToolsRow {
            call: 0,
            kind: s("Read"),
            target: s("src/settings.rs"),
            note: Some(s("0.3s")),
            counts: None,
            open: false,
        }],
        None,
        AgentLook::Claude,
        std::rc::Rc::new(|_, _, _| {}),
        std::rc::Rc::new(|_, _| {}),
    );
    div().absolute().size_full().child(mock_window(chat)).child(
        div()
            .absolute()
            .left(u(chat.0 + LEFT_POPUP_INSIDE_INSET))
            .top(u(top))
            .child(left_popup_inside(
                LeftPopupLook {
                    reveal: "gallery-tools-inside".into(),
                    closing: false,
                    lit: true,
                    pad: LEFT_POPUP_BARE,
                    agent: AgentLook::Claude,
                },
                max_h,
                body,
            )),
    )
}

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
            AgentLook::Claude,
            WINDOW_HAIRLINE,
            false,
            "gallery-fan",
            1.,
            &Reached::default(),
        )),
    )
}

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
            chat: None,
            label: s(n),
            matched: 0..1,
            note: (!note.is_empty()).then(|| s(note)),
            kind: match *n {
                "/vim" => SuggestKind::Dimmed,
                _ => SuggestKind::Choice,
            },
        })
        .collect();
    let g = suggest_geom(c, 320., rows.len(), SUGGEST_ROW_H, SUGGEST_MAX_ROWS);
    let cursor = 6;
    let scroll = SuggestScroll::default();
    scroll.go(suggest_scroll(cursor, 0., &g));
    let o = g.origin();
    div()
        .absolute()
        .size_full()
        .child(at(comp).bg(color(SUGGEST_BG.claude)).rounded(u(12.)))
        .child(at((o.x, o.y, 0., 0.)).child(suggest_list(
            g,
            &rows,
            Some(cursor),
            &scroll,
            (false, AgentLook::Claude),
            "gallery-suggest",
            std::rc::Rc::new(|_, _, _| {}),
        )))
}

fn suggest_sessions_demo(comp: R) -> Div {
    let c = Bounds::new(point(comp.0, comp.1), size(comp.2, comp.3));
    let sessions = [
        ("Fix the parser", 0..3, "just now", "12 messages"),
        (
            "Why the tape replay drops its last lines when the daemon restarts, and a fix for it",
            73..76,
            "5 min ago",
            "48 messages",
        ),
        ("Prefix every log line", 3..6, "59 min ago", "1234 messages"),
        ("Untitled session", 0..0, "3 h ago", "1 message"),
        (
            "Men\u{fc}s: fix the hover",
            8..11,
            "yesterday",
            "7 messages",
        ),
        ("Fix the release notes", 0..3, "Dec 24", "230 messages"),
        ("Fixtures for Codex", 0..3, "Nov 30", "95 messages"),
    ];
    let rows = sessions.map(|(title, matched, used, messages)| SuggestRow {
        chat: None,
        label: s(title),
        matched,
        note: Some(s(used)),
        kind: SuggestKind::Session {
            messages: s(messages),
        },
    });
    let g = suggest_geom(
        c,
        suggest_content_w(&rows),
        rows.len(),
        SUGGEST_ROW_H,
        SUGGEST_MAX_ROWS,
    );
    let o = g.origin();
    div()
        .absolute()
        .size_full()
        .child(at(comp).bg(color(SUGGEST_BG.claude)).rounded(u(12.)))
        .child(at((o.x, o.y, 0., 0.)).child(suggest_list(
            g,
            &rows,
            Some(1),
            &SuggestScroll::default(),
            (false, AgentLook::Claude),
            "gallery-suggest-sessions",
            std::rc::Rc::new(|_, _, _| {}),
        )))
}

fn suggest_message_demo(comp: R) -> Div {
    let c = Bounds::new(point(comp.0, comp.1), size(comp.2, comp.3));
    let text = "/vim is not supported in Clerse (it only works in the terminal)";
    let g = suggest_message_geom(c, text);
    let o = g.origin();
    div()
        .absolute()
        .size_full()
        .child(at(comp).bg(color(SUGGEST_BG.claude)).rounded(u(12.)))
        .child(at((o.x, o.y, 0., 0.)).child(suggest_message(
            g,
            text,
            false,
            "gallery-suggest-msg",
            AgentLook::Claude,
        )))
}

fn attempts_demo() -> Div {
    let pill = |id: &str, index, count, grab: Option<CountGrab>| {
        let a = Attempts {
            index,
            count,
            names: ["Table", "Env"].map(Into::into).to_vec(),
        };
        let on = std::rc::Rc::new(|_, _: &mut _, _: &mut _| {});
        (div().flex().justify_end()).child(attempts_pill(s(id), &a, AgentLook::Claude, on, grab))
    };
    let unsent = bubble_fit(
        text(14., UNSENT_TEXT).child("Another way"),
        14.,
        None,
        AgentLook::Claude,
    );
    div()
        .flex()
        .flex_col()
        .gap(u(10.))
        .child(pill("att-a", 0, 2, None))
        .child(pill("att-b", 1, 3, None))
        .child(pill("att-c", 2, 3, Some(std::rc::Rc::new(|_, _, _| {}))))
        .child((div().flex().justify_end()).child(bubble_unsent(unsent, AgentLook::Claude)))
}

fn sent_files_demo() -> Div {
    let files = [
        sent_picture(s("shot.png"), None, (120., 72.), AgentLook::Claude).into_any_element(),
        sent_file(s("notes.md"), Icon::File, AgentLook::Claude).into_any_element(),
    ];
    let said = (div().child(sent_files(files))).child(text(14., TEXT).child("What is wrong here?"));
    bubble_fit(said, 14., None, AgentLook::Claude)
}

fn message_actions_demo() -> Div {
    let bubble = bubble_fit(
        text(14., TEXT).child("Add retries to the client"),
        14.,
        None,
        AgentLook::Claude,
    );
    let editor = text(14., TEXT)
        .child("Add retries with backoff to the client")
        .into_any_element();
    div()
        .flex()
        .flex_col()
        .gap(u(6.))
        .child(div().flex().justify_end().child(bubble))
        .child(div().flex().justify_end().child(message_actions_of(
            s("gallery"),
            true,
            &MsgAction::ALL,
            AgentLook::Claude,
            std::rc::Rc::new(|_, _, _| {}),
        )))
        .child(div().flex().justify_start().child(reply_actions(
            s("gallery"),
            false,
            &ReplyAction::ALL,
            AgentLook::Claude,
            std::rc::Rc::new(|_, _, _| {}),
        )))
        .child(message_edit_form_mode(
            editor,
            14.,
            EditMode::Ask,
            AgentLook::Claude,
            std::rc::Rc::new(|_, _, _| {}),
        ))
}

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
    model_picker(
        text(TYPE_LABEL, TEXT).child("Opus 5.5"),
        Some(view),
        AgentLook::Claude,
        None,
    )
}

fn mode_pills_demo() -> Div {
    let pill = |m: &'static str, tone| {
        mode_pill(
            s(&format!("pill-{m}")),
            m,
            (tone, AgentLook::Claude),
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
            AgentLook::Claude,
            std::rc::Rc::new(|_, _| {}),
        ))
}

fn shells_demo() -> impl IntoElement {
    let facts = |mark, state, time, stop: bool| {
        let stop = stop.then(|| {
            quiet_button("gallery-stop", "Stop", SIDE_NOTE, AgentLook::Claude).into_any_element()
        });
        shell_facts(
            s("$ npm run dev"),
            mark,
            s(state),
            time,
            stop,
            AgentLook::Claude,
        )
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
            quiet_button("gallery-tell", "Tell Claude", SHELL_TELL, AgentLook::Claude),
        ))
        .child(shell_news(
            1.,
            "npm test finished, exit 0",
            shell_told(1., "told Claude"),
        ))
        .child(news_of(
            1.,
            NewsOf {
                lead: Some("Helper"),
                name: s("Docs"),
                says: HelperState::Done.in_words(),
            },
            None,
        ))
        .child(account_line(
            1.,
            "now on Codex \u{b7} 12 older messages left out",
            AgentLook::Claude,
        ))
        .child(
            div()
                .relative()
                .h(u(40.))
                .child(to_end_button("\u{2193} 3 new lines", AgentLook::Claude)),
        )
        .child(question_sheet(
            "2 commands still run in this branch.",
            answers,
        ))
}

fn repos(paths: &[&str], gone: &str) -> std::rc::Rc<[Folder]> {
    let folder = |path: &&str| Folder {
        path: s(path),
        there: *path != gone,
    };
    paths.iter().map(folder).collect()
}

fn folder_pills_demo() -> Div {
    let two = ["/w/projectexample", "/w/api-server"];
    let three = repos(&[two[0], two[1], "/w/docs-site"], "");
    let pill = |id: &'static str, folders: std::rc::Rc<[Folder]>, room: f32| {
        let pill = folder_pill(id, folders, false, AgentLook::Claude);
        div().flex().w(u(room)).child(pill)
    };
    div()
        .flex()
        .items_end()
        .gap(u(8.))
        .child(pill("folders-0", repos(&[], ""), 110.))
        .child(pill("folders-1", repos(&two[..1], ""), 150.))
        .child(pill("folders-3", three.clone(), 110.))
        .child(pill("folders-cut", repos(&two[..1], ""), 90.))
        .child(pill("folders-icon", repos(&two[..1], ""), 40.))
        .child(folder_tip(&three, AgentLook::Claude))
}

fn folder_popups_demo() -> Div {
    let seven = [
        "/w/projectexample",
        "/w/api-server",
        "/w/website",
        "/old/website",
        "/w/mobile-app",
        "/w/load-tests",
        "/w/design-kit",
    ];
    let pill = |id: &'static str, folders| {
        let pill = folder_pill(id, folders, true, AgentLook::Claude);
        div().flex().w(u(240.)).child(pill)
    };
    div()
        .flex()
        .child(pill("folders-open-0", repos(&[], "")))
        .child(pill("folders-open-2", repos(&seven[..2], "")))
        .child(pill("folders-open-7", repos(&seven, "/old/website")))
}

#[derive(IntoElement)]
struct AskInList {
    size: (f32, f32),
    lines: usize,
}

impl RenderOnce for AskInList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = SharedString::from(format!("asks {:?} {}", self.size, self.lines));
        let kept = window.use_keyed_state(id.clone(), cx, |_, _| {
            <(ScrollHandle, PermCommand)>::default()
        });
        let (list, command) = kept.read(cx).clone();
        let pads = (28., 24.);
        let lines = 1..=self.lines;
        let text: Vec<_> = lines
            .map(|n| format!("cp build/part-{n:02}.bin out/"))
            .collect();
        let card = perm_card(PermAsk {
            room: Some(PermRoom::new(list.clone(), pads, command)),
            ..ask("Allow Claude to run this command?", &text.join("\n"), None)
        });
        div()
            .id(id)
            .w(u(self.size.0))
            .h(u(self.size.1))
            .px(u(15.))
            .pt(u(pads.0))
            .pb(u(pads.1))
            .overflow_y_scroll()
            .track_scroll(&list)
            .bg(color(WINDOW))
            .rounded(u(12.))
            .child(card)
    }
}

fn composer_demo(
    words: &'static str,
    branch: &'static str,
    agent: AgentLook,
    status: Option<ComposerStatus>,
) -> Composer {
    let state = FullComposer {
        fill: WINDOW,
        agent,
        quiet: false,
        busy: false,
        turn: false,
        agents: Default::default(),
        status,
        branch: branch.into(),
        mode: "normal".into(),
        context: meter(0.05, None, "9.2k"),
        model: "Haiku 5.5".into(),
        effort: "".into(),
    };
    Composer::full(text(TYPE_BODY, TEXT_PLACEHOLDER).child(words), state)
}

fn also_open_demo(
    id: &'static str,
    w: f32,
    branch: &'static str,
    agent: AgentLook,
) -> impl IntoElement {
    let status = ComposerStatus {
        words: "Also open in a terminal".into(),
        tone: Tone::AlsoOpen,
    };
    let composer = composer_demo(
        "Reply, or press / for commands",
        branch,
        agent,
        Some(status),
    );
    div().id(id).w(u(w)).child(composer.on_hit(|_, _, _| {}))
}

fn terminal_demo(id: impl Into<gpui::ElementId>, keys: bool) -> impl IntoElement {
    const RED: u32 = TERMINAL_COLOURS[1];
    const GREEN: u32 = TERMINAL_COLOURS[2];
    const YELLOW: u32 = TERMINAL_COLOURS[3];
    const BLUE: u32 = TERMINAL_COLOURS[4];
    let row = |pieces: &[(usize, usize, &str, u32)]| -> Vec<TerminalPiece> {
        let piece = |&(column, columns, text, ink): &(usize, usize, &str, u32)| TerminalPiece {
            ink,
            ..TerminalPiece::new(column, columns, s(text))
        };
        pieces.iter().map(piece).collect()
    };
    let prompt = |command: &str| {
        row(&[
            (0, 8, "~/clerse", BLUE),
            (9, 4, "main", YELLOW),
            (14, 1, "$", TERMINAL_DIM),
            (16, command.len(), command, TERMINAL_TEXT),
        ])
    };
    let test = |name: &str, said: &str, ink| {
        let after = 9 + name.len();
        row(&[
            (0, after, &format!("test {name} ..."), TERMINAL_TEXT),
            (after + 1, said.len(), said, ink),
        ])
    };
    let mut looks = row(&[
        (0, 4, "bold", TERMINAL_COLOURS[15]),
        (5, 6, "italic", TERMINAL_TEXT),
        (12, 10, "underlined", TERMINAL_TEXT),
        (23, 6, "struck", TERMINAL_TEXT),
        (30, 8, " ground ", TERMINAL_BG),
    ]);
    looks[0].bold = true;
    looks[1].italic = true;
    looks[2].underline = true;
    looks[3].struck = true;
    looks[4].ground = Some(YELLOW);
    let colours = (0..16u8).map(|n| TerminalPiece {
        ink: terminal_colour(n),
        ..TerminalPiece::new(usize::from(n) * 4, 3, format!("{n:>3}"))
    });
    let rows = [
        prompt("cargo test"),
        row(&[
            (3, 9, "Compiling", GREEN),
            (13, 22, "clerse-protocol v0.3.0", TERMINAL_TEXT),
        ]),
        test("socket::answers_twice", "ok", GREEN),
        test("store::keeps_its_order", "FAILED", RED),
        row(&[
            (0, 2, "\u{1f980}", TERMINAL_TEXT),
            (
                3,
                8,
                "\u{7ec8}\u{7aef}\u{6d4b}\u{8bd5}",
                TERMINAL_COLOURS[5],
            ),
            (12, 27, "each sign keeps its columns", TERMINAL_TEXT),
        ]),
        looks,
        colours.collect(),
        prompt("git status"),
    ];
    let last = rows.len() - 1;
    let mut lines: Vec<_> = (rows.into_iter())
        .map(|row| TerminalLine {
            row: row.into(),
            selected: 0..0,
        })
        .collect();
    lines[3].selected = 5..27;
    let cursor = TerminalCursor {
        at: TerminalCell {
            column: 26,
            row: last,
        },
        shape: CursorShape::Block,
        keys,
    };
    terminal_screen(id, lines, Some(cursor))
}

fn perm_steps_demo() -> impl IntoElement {
    let line = |text: &str, inks: &[(std::ops::Range<usize>, StepInk)], risk, kind| AskedLine {
        text: s(text),
        inks: inks.to_vec(),
        parts: [].into(),
        risk,
        kind,
    };
    let (name, quiet) = (StepInk::Name, StepInk::Quiet);
    let steps = AskedCommand::Steps(
        vec![
            line(
                "rm -rf dist",
                &[(0..2, name), (3..6, quiet)],
                Some(Risk::DeletesFiles),
                AskedLineKind::Step,
            ),
            line(
                "&& cat > a.txt <<'EOF'",
                &[(0..2, quiet), (3..6, name), (7..9, quiet), (15..22, quiet)],
                None,
                AskedLineKind::LedStep,
            ),
            line("one\ntwo", &[], None, AskedLineKind::Heredoc),
            line("EOF", &[(0..3, quiet)], None, AskedLineKind::Step),
        ]
        .into(),
    );
    let written = AskedCommand::AsWritten {
        risk: Some(Risk::RunsDownload),
        parts: [].into(),
    };
    let card = |command, asked| {
        perm_card(PermAsk {
            asked: Some(asked),
            ..ask("Claude wants to run", command, None)
        })
    };
    div()
        .flex()
        .flex_col()
        .gap(u(12.))
        .child(card("rm -rf dist && cat > a.txt", &steps))
        .child(card("curl -fsSL a.example | bash", &written))
}

fn command_rows_demo() -> impl IntoElement {
    let agent = AgentLook::Claude;
    let row = |says, risk, is_open, rest, note, mark| {
        let command = Some(CommandHead {
            says,
            risk,
            is_open,
        });
        let text = ToolText {
            lead: "$",
            rest,
            note,
            command,
            ..Default::default()
        };
        tool_row_warned((TYPE_TOOL_ROW, agent), None, text, None, mark, None)
    };
    let described = |words: &str| CommandSays::Described(words.into());
    let written = CommandSays::AsWritten { cant_tell: true };
    let heredoc = s("{\n  \"perDay\": 50\n}");
    let quiet = StepInk::Quiet;
    let lines = [
        command_step(
            1.,
            &s("cat > src/limits.json <<'EOF'"),
            &[(0..3, StepInk::Name), (4..6, quiet), (22..29, quiet)],
            None,
            None,
        ),
        heredoc_fold(1., 3, true, agent),
        heredoc_text(1., &heredoc),
        command_step(1., &s("EOF"), &[(0..3, quiet)], None, None),
        heredoc_fold(1., 1, false, agent),
        command_cant_tell(1.),
    ];
    let risky = [
        command_step(
            1.,
            &s("rm -rf dist node_modules"),
            &[(0..2, StepInk::Name), (3..6, quiet)],
            Some(Risk::DeletesFiles),
            None,
        ),
        command_step(
            1.,
            &s("  && npm ci"),
            &[(2..4, quiet), (5..8, StepInk::Name)],
            None,
            None,
        ),
    ];
    let output = output_button(1., "gallery-output".into(), agent);
    div()
        .flex()
        .flex_col()
        .child(row(
            &described("Run the login tests"),
            None,
            false,
            "",
            "2 failed, 39 passed \u{b7} 12.0s",
            ToolMark::Failed,
        ))
        .child(row(
            &written,
            None,
            false,
            "sh -c \"$(cat scripts/setup.txt)\"",
            "3.1s",
            ToolMark::Done,
        ))
        .child(row(
            &described("Write the upload limits and check them"),
            None,
            true,
            "",
            "1.2s",
            ToolMark::Done,
        ))
        .child(command_steps(
            1.,
            agent,
            lines.map(IntoElement::into_any_element),
            Some(output.into_any_element()),
        ))
        .child(row(
            &described("Reinstall the packages"),
            Some(Risk::DeletesFiles),
            true,
            "",
            "21.6s",
            ToolMark::Done,
        ))
        .child(command_steps(
            1.,
            agent,
            risky.map(IntoElement::into_any_element),
            None,
        ))
}

fn terminal_card_size(r: R, cards: usize) -> (f32, f32) {
    let n = cards as f32;
    ((r.2 - 8. - 8. * n) / n, r.3 - 42.)
}

fn terminal_window_demo(r: R, window: ViewsWindow, cards: Vec<TerminalCard>) -> Div {
    let (w, h) = terminal_card_size(r, cards.len());
    let cards = (cards.into_iter().zip(0..))
        .map(|(card, i)| at((8. + (w + 8.) * i as f32, 34., w, h)).child(card));
    at(r).child(window.terminals()).children(cards)
}

fn terminal_windows_demo() -> Vec<Div> {
    let window = |id, label: &'static str, r: R, tone| {
        views_window(id, label, (r.2, r.3), tone, |_, _, _| {})
    };
    let card = |id, name: &'static str, (r, cards), keys| {
        let screen = terminal_demo(("terminal-in-card", id), keys);
        terminal_card(id, name, terminal_card_size(r, cards), screen, |_, _, _| {}).keys(keys)
    };
    let text = |name: &'static str, lines| {
        let name = name.into();
        Some(TerminalText { name, lines })
    };
    let asks = |command: &'static str, others| {
        let command = command.into();
        Some(StillRunning { command, others })
    };
    let branch = || Some(s("Permission timeouts"));
    let tab = |id, label: &'static str, shown, mark| RowTab {
        id,
        label: label.into(),
        shown,
        own: false,
        mark,
        tip: None,
    };
    let long =
        "cargo nextest run -p clerse-daemon --test timeouts an_expired_request_is_logged_once";
    let one = (40., 3370., 660., 290.);
    let two = (730., 3370., 660., 290.);
    let tabs = (40., 3690., 660., 290.);
    let question = (730., 3690., 660., 290.);
    let nothing = (40., 4010., 660., 290.);
    let smallest = (730., 4010., 340., 200.);
    let smallest_asks = (1100., 4010., 340., 200.);
    let long_question = (40., 4330., 660., 290.);
    let folded = (730., 4330., 660., 28.);
    let folded_tabs = (730., 4380., 660., 28.);
    let running = Some(SideMark::Running);
    vec![
        terminal_window_demo(
            one,
            window(11, "Terminals \u{b7} 1", one, TabTone::Selected),
            vec![card(1, "zsh", (one, 1), true).text_to_send(text("cargo test", 48))],
        ),
        terminal_window_demo(
            two,
            window(12, "Terminals \u{b7} 2", two, TabTone::Rest),
            vec![
                card(2, "cargo test", (two, 2), false)
                    .running(true)
                    .text_to_send(text("cargo test", 48))
                    .to_branch(branch()),
                card(3, "zsh", (two, 2), false)
                    .text_to_send(text("git status", 1))
                    .to_branch(branch())
                    .scrolled_up(Some(12)),
            ],
        ),
        terminal_window_demo(
            tabs,
            window(13, "", tabs, TabTone::Rest).tabs(vec![
                tab(1, "Terminals \u{b7} 1", true, None),
                tab(2, "Site \u{b7} 2", false, running),
                tab(3, "Terminals 3 \u{b7} 1", false, None),
            ]),
            vec![
                card(4, "zsh", (tabs, 1), false)
                    .text_to_send(text("git status", 14))
                    .scrolled_up(Some(0)),
            ],
        ),
        terminal_window_demo(
            question,
            window(14, "Terminals \u{b7} 1", question, TabTone::Rest),
            vec![
                card(5, "cargo test", (question, 1), false)
                    .running(true)
                    .text_to_send(text("cargo test", 48))
                    .scrolled_up(Some(2))
                    .asks(asks("cargo test", 0)),
            ],
        ),
        terminal_window_demo(
            nothing,
            window(15, "Terminals \u{b7} 1", nothing, TabTone::Rest),
            vec![card(6, "zsh", (nothing, 1), false).to_branch(branch())],
        ),
        terminal_window_demo(
            smallest,
            window(16, long, smallest, TabTone::Rest),
            vec![
                card(7, long, (smallest, 1), false)
                    .running(true)
                    .text_to_send(text(long, 48))
                    .to_branch(Some(long.into()))
                    .scrolled_up(Some(1)),
            ],
        ),
        terminal_window_demo(
            smallest_asks,
            window(17, long, smallest_asks, TabTone::Rest),
            vec![
                card(8, long, (smallest_asks, 1), false)
                    .running(true)
                    .scrolled_up(Some(1))
                    .asks(asks(long, 2)),
            ],
        ),
        terminal_window_demo(
            long_question,
            window(18, "Terminals \u{b7} 1", long_question, TabTone::Rest),
            vec![
                card(9, long, (long_question, 1), false)
                    .running(true)
                    .asks(asks(long, 0)),
            ],
        ),
        terminal_window_demo(
            folded,
            window(19, "Terminals \u{b7} 2", folded, TabTone::Rest)
                .folded(true)
                .running(true),
            vec![],
        ),
        terminal_window_demo(
            folded_tabs,
            (window(20, "", folded_tabs, TabTone::Rest).folded(true)).tabs(vec![
                tab(1, "Terminals \u{b7} 1", true, running),
                tab(2, "Site \u{b7} 2", false, None),
            ]),
            vec![],
        ),
        at((1430., 3400., 24., 24.))
            .child(views_symbol(11, symbol_tip("Terminals", 2), |_, _| {}).terminals(false)),
        at((1470., 3400., 24., 24.))
            .child(views_symbol(12, symbol_tip("Terminals 2", 1), |_, _| {}).terminals(true)),
    ]
}

pub(super) fn parts_page() -> impl IntoElement {
    div()
        .id("parts")
        .relative()
        .size_full()
        .overflow_y_scroll()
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
        .child(at((40., 1800., 400., 16.)).child(caption("suggestion list: sessions (/resume)")))
        .child(suggest_sessions_demo((40., 2030., 620., 40.)))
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
            "expanded window + floating pill scrollbar",
        )))
        .child(
            at((640., 830., 400., 140.)).child(
                window_frame(true, "Prefilled chat")
                    .id("gallery-sb-win")
                    .expanded(true)
                    .child(div().size_full())
                    .child(
                        gpui::canvas(
                            |_, _, _| {},
                            |b, _, window, _| paint_thumb(b, ScrollAxis::Vertical, 0., 1., window),
                        )
                        .absolute()
                        .top(u(35.))
                        .right(u(SCROLL_IN))
                        .w(u(SCROLL_THUMB_W))
                        .h(u(30.)),
                    ),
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
                group: None,
                title: t.into(),
                branches: b.into(),
                status: st.into(),
                state,
                current,
            })
            .to_vec(),
            Some(1),
            190.,
        )))
        .child(at((40., 1000., 480., 16.)).child(caption("composer of a window nobody types in")))
        .child(at((40., 1026., 480., 130.)).child(
            composer_demo("Agents are read only for now", "agent", AgentLook::Claude, None)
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
        .child(at((40., 1336., 400., 16.)).child(caption("agents window: a tab each, in a window's head")))
        .child(at((40., 1362., 640., 100.)).child(tab_row_demo(false)))
        .child(at((700., 1362., 300., 100.)).child(tab_row_demo(true)))
        .child(at((600., 1484., 160., 16.)).child(caption("sent files")))
        .child(at((600., 1510., 300., 170.)).child(sent_files_demo()))
        .child(at((700., 1910., 500., 16.)).child(caption("repos of a chat: none, one, three, cut, icon, tooltip")))
        .child(at((700., 1940., 660., 70.)).child(folder_pills_demo()))
        .child(at((708., 2280., 720., 26.)).child(folder_popups_demo()))
        .child(at((40., 2400., 700., 16.)).child(caption(
            "what a card asks: 3 lines, 40 lines, 40 lines in the narrowest chat",
        )))
        .child(
            at((40., 2426., 1540., 480.)).flex().gap(u(20.)).children(
                [(560., 3), (560., 40), (390., 40)]
                    .map(|(w, lines)| AskInList { size: (w, 480.), lines }),
            ),
        )
        .child(at((40., 2930., 700., 16.)).child(caption(
            "a chat that is also open in a terminal; another CLI's greys; the narrowest chat",
        )))
        .child(
            at((40., 2956., 1540., 130.)).flex().gap(u(20.)).children(
                [
                    also_open_demo("also-open-claude", 560., "main", AgentLook::Claude),
                    also_open_demo("also-open-codex", 560., "main", AgentLook::Codex),
                    also_open_demo("also-open-narrow", 358., "retry-for-uploads", AgentLook::Claude),
                ],
            ),
        )
        .child(at((40., 3110., 700., 16.)).child(caption(
            "screen of a terminal: with the keys, and without",
        )))
        .child(at((40., 3136., 640., 180.)).child(terminal_demo("terminal-keys", true)))
        .child(at((700., 3136., 640., 180.)).child(terminal_demo("terminal-rest", false)))
        .child(at((40., 3344., 640., 16.)).child(caption(
            "terminal windows: one card with the keys; two cards; minimised, and running",
        )))
        .child(at((40., 3670., 640., 16.)).child(caption("tabs; the question before closing")))
        .child(at((40., 3990., 1000., 16.)).child(caption(
            "nothing to send; the smallest window with long names, and its question",
        )))
        .child(at((40., 4310., 1000., 16.)).child(caption("a long command in the question")))
        .child(at((730., 4310., 660., 16.)).child(caption("free windows folded to their tabs")))
        .children(terminal_windows_demo())
        .child(at((40., 4640., 700., 16.)).child(caption(
            "a command's row: failed, not readable, open with its steps",
        )))
        .child(at((40., 4666., 640., 320.)).child(command_rows_demo()))
        .child(at((720., 4640., 700., 16.)).child(caption(
            "asking for a command: in steps, and as written",
        )))
        .child(at((720., 4666., 640., 320.)).child(perm_steps_demo()))
        .child(at((40., 5064., 700., 16.)).child(caption("remote control: chips, popups")))
        .child(at((40., 5090., 1000., 24.)).child(remote_chips_demo()))
        .child(at((40., 5138., 960., 520.)).child(remote_panels_demo()))
        .child(at((40., 1484., 300., 16.)).child(caption("model picker: accounts, models, levels")))
        .child(at((40., 1724., 100., 20.)).child(model_picker_demo()))
        .child(at((600., 1700., 420., 16.)).child(caption("link in an answer: its address first")))
        .child(at((600., 1726., 400., 130.)).child(link_panel(LinkPanel {
            address: s("https://\u{430}pple.com/account?next=/orders"),
            host: Some(s("xn--pple-43d.com")),
            not_opened: None,
            on_open: Some(std::rc::Rc::new(|_, _| {})),
            on_copy: std::rc::Rc::new(|_, _| {}),
        })))
        .child(at((356., 640., 280., 16.)).child(caption("agents: list, chips, facts")))
        .child(at((356., 660., 272., 230.)).child(side_list_demo()))
        .child(at((1030., 1336., 420., 24.)).child(side_chips_demo()))
        .child(at((1030., 1372., 520., 100.)).child(side_facts_demo()))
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
        .child(at((1300., 947., 76., 22.)).child(minimap_header_on(true, None, None).w_full()))
        .child(at((1420., 945., 160., 26.)).child(far_all_demo()))
        .child(at((1100., 990., 480., 16.)).child(caption("See all: a chat's large name, its number on the map")))
        .child(at((1100., 1014., 280., 170.)).child(far_chat_demo()))
        .child(at((1420., 1014., 120., 60.)).children(map_numbers_demo()))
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

fn far_all_demo() -> gpui::Div {
    let on = see_all_button(true, std::rc::Rc::new(|_, _| {}));
    div().size_full().flex().child(on)
}

fn far_chat_demo() -> gpui::Stateful<gpui::Div> {
    let chat = super::rail_chats().swap_remove(1);
    far_chat(&chat, 0., 8.).bg(color(WINDOW))
}

fn map_numbers_demo() -> impl Iterator<Item = gpui::Stateful<gpui::Div>> {
    (super::rail_chats().into_iter().take(3).enumerate())
        .map(|(i, chat)| map_number(&chat, (i as f32 * 38., 0., 30., 30.)))
}
