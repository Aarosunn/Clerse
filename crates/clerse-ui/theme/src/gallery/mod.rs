//! Component gallery: every component in every state. Open with `clerse --fixture gallery`,
//! `gallery-menu`, `gallery-md`, `gallery-parts` or `gallery-motion`.

use crate::Icon;
use crate::components::*;
use crate::tokens::*;
use gpui::{
    AnyElement, Context, Div, IntoElement, ParentElement, Render, SharedString, Styled, Window, div,
};

pub struct Gallery {
    pub page: usize,
}

impl Gallery {
    pub fn new(page: usize) -> Self {
        Gallery { page }
    }
}

type R = (f32, f32, f32, f32);

fn at(r: R) -> Div {
    div()
        .absolute()
        .left(u(r.0))
        .top(u(r.1))
        .w(u(r.2))
        .h(u(r.3))
}

fn meter(share: f32, inherited: Option<f32>, label: &str) -> ContextMeter {
    ContextMeter {
        agent: AgentLook::Claude,
        share: Some(share),
        inherited,
        limit: None,
        warn: share > 0.75,
        label: s(label),
        open: false,
    }
}

fn s(x: &str) -> SharedString {
    SharedString::from(x.to_string())
}

fn caption(x: &str) -> Div {
    text(11., TEXT_HINT).child(s(x))
}

fn sec(rect: R, name: &str, fill: Div) -> Div {
    at(rect)
        .flex()
        .flex_col()
        .gap(u(9.))
        .child(caption(name))
        .child(fill)
}

fn ask<'a>(title: &'a str, command: &'a str, preview: Option<AnyElement>) -> PermAsk<'a> {
    PermAsk {
        title,
        command,
        asked: None,
        on_part: None,
        place: CommandPlace::Beside,
        time_left: "41 s left",
        soon: false,
        preview,
        agent: AgentLook::Claude,
        room: None,
    }
}

fn sample_opening() -> PermOpening {
    let row = |label, place: &str| PermOpeningRow {
        label,
        place: s(place),
        is_path: true,
    };
    PermOpening {
        rows: vec![row("Folder", "/srv/shop"), row("Repo", "/srv/designs")],
        says: vec![
            "Starts at once, in Auto mode".into(),
            "Uses the quota of \u{201c}Claude\u{201d}".into(),
        ],
    }
}

fn perm_card(ask: PermAsk) -> Div {
    let key = |key: &'static str, label: &'static str, primary| {
        let cap = CardKey {
            key: key.into(),
            primary,
            off: false,
            agent: AgentLook::Claude,
        };
        perm_key_button(key, cap, label, |_, _, _| {}).into_any_element()
    };
    let buttons = vec![
        key("y", "allow once", true),
        key("a", "always allow Bash in this project", false),
        key("n", "deny", false),
    ];
    permission_card_with_soon(ask, buttons)
}

fn said(text: &str) -> Vec<Inline> {
    (text.split('`').zip([false, true].into_iter().cycle()))
        .map(|(part, code)| Inline {
            code,
            ..Inline::plain(part)
        })
        .collect()
}

fn yours(text: &'static str, mark: Option<MessageMark>) -> Div {
    let bubble = bubble_fit(text, TYPE_BODY, mark, AgentLook::Claude);
    div().w_full().flex().justify_end().child(bubble)
}

fn selected_body() -> Div {
    let messages = div()
        .w(u(432.))
        .flex()
        .flex_col()
        .gap(u(17.))
        .child(yours("Show permission requests on the canvas instead of denying them in headless mode.", None))
        .child(
            prose(TYPE_BODY)
                .inlines(&said("Requests now appear as an inline card with the command, a countdown and three choices. Answers go back to Claude through `permission.respond`.")),
        )
        .child(yours("Requests from Claude should time out after 60 seconds and be denied automatically.", None))
        .child(
            div()
                .relative()
                .pr(u(tool_tail_w("3.1s", 1.) + TOOL_TAIL_ROOM))
                .child(
                    prose(TYPE_BODY)
                        .inlines(&said("Each pending request now gets a deadline. If you haven't answered when it passes, the daemon writes a deny back to Claude and the turn carries on."))
                        .trail(Some(Trail::new(
                            div().flex().child(tool_wrench(1., AgentLook::Claude)),
                            tool_wrenches_w(1, 1.),
                        ))),
                )
                .child(div().absolute().right_0().bottom_0().child(tool_tail(
                    (1., AgentLook::Claude),
                    "3.1s",
                    ToolMark::Done,
                    tool_unfold(1., AgentLook::Claude).into_any_element(),
                ))),
        )
        .child(yours("Make the timeout configurable, up to 120 seconds.", Some(MessageMark::Bar)))
        .child(
            prose(TYPE_BODY)
                .inlines(&said("Added `permission.timeout` to settings, clamped to 10–120 s. I'd like to run clippy before finishing.")),
        )
        .child(perm_card(ask(
            "Allow Claude to run this command?",
            "cargo clippy -p clerse-daemon -- -D warnings",
            None,
        )))
        .child(perm_card(PermAsk {
            place: CommandPlace::Below,
            ..ask(
                "Codex wants to run",
                "/usr/bin/zsh -lc 'cargo build --release && cp target/release/clerse ~/bin/'",
                Some(
                    perm_facts(None, vec!["in the folder /srv/data".into()], vec![])
                        .into_any_element(),
                ),
            )
        }))
        .child(perm_card(PermAsk {
            place: CommandPlace::Quote,
            ..ask(
                "Claude wants to open a new chat",
                "\u{201c}Look through the drawings and list what is still missing.\u{201d}",
                Some(perm_facts(Some(sample_opening()), vec![], vec![]).into_any_element()),
            )
        }))
        .child(folder_card(
            "api has its own Claude settings",
            "~/code/api",
            [
                ("Hook Stop \u{b7} .claude/settings.json".into(), vec!["make lint".into()]),
                ("Sets variables \u{b7} .claude/settings.json".into(), vec!["RUST_LOG=debug".into(), "PORT=8080".into()]),
            ]
            .into_iter(),
            "Use them? 1 hook. Hooks and servers run by themselves, without a card.".into(),
            [
                perm_button("Yes, use them", true, AgentLook::Claude).into_any_element(),
                perm_button("No, leave them out", false, AgentLook::Claude).into_any_element(),
            ],
            "What you sent waits for the answer.",
            AgentLook::Claude,
        ))
        .child(perm_card(ask(
            "Codex wants to edit",
            "2 files",
            Some(
                perm_facts(
                    None,
                    vec!["also opens /srv/data for writing".into()],
                    vec![
                        perm_file("src/settings.rs", None, Some((2, 1)), None),
                        perm_file("src/old.rs", Some("deleted"), None, None),
                    ],
                )
                .into_any_element(),
            ),
        )))
        .child(perm_card(ask(
            "Claude wants to edit",
            "src/settings.rs",
            Some(
                diff_preview(
                    "gallery-diff",
                    vec![
                        diff_line(Some(1), "pub timeout: u64,", DiffKind::Removed),
                        diff_line(Some(1), "/// Seconds before denying.", DiffKind::Added),
                    ],
                    Some(diff_more("gallery-diff-more", 4, |_, _, _| {}).into_any_element()),
                    AgentLook::Claude,
                )
                .into_any_element(),
            ),
        )));
    div()
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .px(u(20.))
        .pt(u(6.))
        .pb(u(15.))
        .child(messages)
        .child(div().flex_1())
        .child(div().mx(u(-5.)).child(Composer::full(
            text(TYPE_BODY, TEXT_PLACEHOLDER).child("Reply, or press / for commands"),
            FullComposer {
                fill: WINDOW,
                agent: AgentLook::Claude,
                quiet: false,
                busy: false,
                turn: false,
                agents: Default::default(),
                status: None,
                branch: "main".into(),
                mode: "normal".into(),
                context: meter(0.06, None, "11.8k"),
                model: "Opus 5.5".into(),
                effort: "High".into(),
            },
        )))
}

fn branch_body(content: Vec<AnyElement>, placeholder: &str) -> Div {
    div()
        .size_full()
        .relative()
        .child(
            div()
                .flex()
                .flex_col()
                .px(u(15.))
                .pt(u(12.))
                .gap(u(12.))
                .children(content),
        )
        .child(
            div()
                .absolute()
                .left(u(10.))
                .right(u(10.))
                .bottom(u(9.))
                .child(compact_composer(
                    text(TYPE_SMALL_WINDOW, TEXT_HINT).child(s(placeholder)),
                    AgentLook::Claude,
                )),
        )
}

fn rail_chats() -> Vec<RailChat> {
    use DotState::{None, Running, Waiting};
    [
        (1, None, "Stay signed in"),
        (2, Running, "Faster search"),
        (3, None, "New landing page"),
        (4, Waiting, "Offline mode"),
        (5, None, "Fix the docs"),
    ]
    .map(|(number, dot, name)| RailChat {
        id: number.into(),
        number,
        here: number == 1,
        dot,
        name: name.into(),
        repo: "projectexample".into(),
    })
    .to_vec()
}

fn legend_row(state: DotState, word: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(10.))
        .child(div().w(u(12.)).flex().justify_center().child(dot(state)))
        .child(text(TYPE_META, TEXT_SECONDARY).child(s(word)))
}

fn canvas_page() -> impl IntoElement {
    let folded = at((96., 284., 250., TILE_TAB + FOLD_STRIP)).child(
        window_frame(true, "Main")
            .id("folded")
            .tile(true)
            .folded(true),
    );
    let states = sec(
        (96., 604., 250., 144.),
        "Dot states",
        section_fill()
            .flex()
            .flex_col()
            .gap(u(10.))
            .px(u(16.))
            .child(legend_row(DotState::Waiting, "waiting on you"))
            .child(legend_row(DotState::Running, "running"))
            .child(legend_row(DotState::Idle, "idle")),
    );
    let sel = div().w_full().h_full().child(
        window_frame(
            true,
            "Permission timeouts on the canvas, per tool, with a countdown",
        )
        .id("win-main")
        .meta("waiting for you")
        .pill(Pill::Waiting)
        .child(selected_body()),
    );
    let main = sec(
        (364., 78., 548., 856.),
        "Main thread",
        section_fill().px(u(18.)).pt(u(20.)).pb(u(36.)).child(sel),
    );

    let w1 = window_frame(false, "Survive a daemon restart")
        .id("win-restart")
        .cut_from(
            "forked from a cleared chat",
            "The message this branch forked from was cleared",
        )
        .meta("failed")
        .pill(Pill::Failed)
        .child(branch_body(
            vec![
                bubble_fit(
                    "Is that worth doing for v0?",
                    TYPE_SMALL_WINDOW,
                    Some(MessageMark::Outline),
                    AgentLook::Claude,
                )
                    .into_any_element(),
                prose(TYPE_SMALL_WINDOW)
                    .inlines(&said("Probably not. Restarts mid-request are rare and a denied request is easy to retry. I'd note it as a known limitation."))
                    .into_any_element(),
            ],
            "Reply on restart",
        ));
    let w2 = window_frame(false, "Per-tool timeouts")
        .id("win-pertool")
        .branch_point("Show the message this branch forks", |_, _, _| {})
        .meta("writing")
        .pill(Pill::Live)
        .child(branch_body(
            vec![
                div()
                    .mt(u(-9.))
                    .child(
                        prose(TYPE_SMALL_WINDOW)
                            .inlines(&said("control_request already carries the tool name, so each pending entry can look up its own deadline. I'd keep one default and let a few tools override it.")),
                    )
                    .into_any_element(),
                tool_row_warned((TYPE_TOOL_LINE, AgentLook::Claude), Some(TEXT_HINT), ToolText { lead: "Edit", rest: "src/settings.rs", note: "+22 \u{2212}4", ..Default::default() }, None, ToolMark::Done, None)
                    .into_any_element(),
                tool_row_warned(
                    (TYPE_TOOL_LINE, AgentLook::Claude),
                    Some(TEXT_HINT),
                    ToolText { lead: "Edit", rest: "views/input.rs", note: "+2 \u{2212}4", ..Default::default() },
                    None,
                    ToolMark::Done,
                    Some(also_edited_line(TYPE_TOOL_LINE, "also edited in Per-tool timeouts").into_any_element()),
                )
                .into_any_element(),
                tool_row_warned(
                    (TYPE_TOOL_LINE, AgentLook::Claude),
                    Some(ACCENT_TEXT),
                    ToolText { lead: "Edited 2 files", counts: "+24 \u{2212}8", note: "3.1s", ..Default::default() },
                    None,
                    ToolMark::Done,
                    Some(warn_mark(TYPE_TOOL_LINE).into_any_element()),
                )
                .into_any_element(),
                prose(TYPE_SMALL_WINDOW)
                    .inlines(&said("Adding a `per_tool` map to PermissionSettings. A tool that isn't listed falls back to the default."))
                    .into_any_element(),
            ],
            "Reply on per-tool",
        ));
    let branches = sec(
        (944., 78., 616., 470.),
        "Branches",
        section_fill()
            .pl(u(16.))
            .pr(u(10.))
            .pt(u(17.))
            .flex()
            .flex_col()
            .gap(u(32.))
            .child(div().w_full().h(u(186.)).child(w1))
            .child(div().w_full().h(u(187.)).child(w2)),
    );

    let diff = diff_stacked(
        "gallery-stack-diff",
        vec![
            diff_line(Some(13), "    pub enabled: bool,", DiffKind::Context),
            diff_line(Some(14), "    pub retries: u8,", DiffKind::Removed),
            diff_line(Some(14), "    /// Seconds before denying.", DiffKind::Added),
            diff_line(Some(15), "    pub timeout: u64,", DiffKind::Added),
        ],
    );
    let changes = sec(
        (944., 574., 616., 262.),
        "Changes",
        section_fill()
            .px(u(16.))
            .pt(u(10.))
            .child(div().w_full().h(u(214.)).child(diff)),
    );

    let note = |x: f32, y: f32, t: &str| {
        at((x, y, 400., 17.))
            .flex()
            .items_center()
            .child(caption(t))
    };

    let world = div()
        .absolute()
        .size_full()
        .child(folded)
        .child(states)
        .child(main)
        .child(branches)
        .child(changes)
        .child(note(
            470.,
            78.,
            "selected window, full composer, permission card",
        ))
        .child(note(
            1050.,
            78.,
            "unselected windows, compact composer, scrolled body",
        ))
        .child(note(1090., 574., "tab stack with diff block"))
        .child(note(214., 284., "folded items"));

    use TileState::{Active, InView};
    let mut marks: Vec<MapMark> = [
        ((1408., 893., 31., 44.), Active),
        ((1443., 893., 35., 9.), InView),
        ((1443., 906., 35., 9.), InView),
        ((1443., 923., 35., 8.), InView),
    ]
    .iter()
    .map(|&(r, a)| MapMark::Tile(r, a))
    .collect();
    marks.push(MapMark::Lines {
        x: 1392.5,
        w: 13.,
        ys: vec![893., 896.3, 905.2, 908.5, 911.8, 915.],
    });

    frame(
        (
            RAIL_WIDTH,
            FRAME_TOP,
            1582. - RAIL_WIDTH,
            1000. - 2. * FRAME_TOP,
        ),
        vec![
            top_popout(509., 500., 50.),
            bottom_popout(609., 300., 54.),
            corner_popout(250., 148.),
        ],
    )
    .on_canvas(world)
    .overlay(rail(Some(1)).chats(rail_chats()))
    .overlay(popout((573., 12., 500., 50.)).child(crumb("clerse", "Permission timeouts", "main")))
    .overlay(popout((673., 934., 300., 54.)).child(bottom_bar(std::rc::Rc::new(72.into()))))
    .overlay(
        popout((1350., 850., 212., 22.))
            .justify_between()
            .child(minimap_header_on(false, None, None).w_full()),
    )
    .overlay(minimap_marks(marks))
    .overlay(minimap_view((1390., 884., 90., 58.)))
    .overlay(
        at((1090., 30., 300., 16.)).child(caption("canvas family: rail, popouts, windows, lines")),
    )
}

mod menu;
mod motion;
mod parts;
use menu::menu_page;
use parts::parts_page;

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .font_family(ui_font())
            .bg(color(CANVAS))
            .child(match self.page {
                0 => canvas_page().into_any_element(),
                1 => menu_page().into_any_element(),
                3 => parts_page().into_any_element(),
                4 => motion::motion_page().into_any_element(),
                _ => markdown_page().into_any_element(),
            })
    }
}

fn markdown_page() -> impl IntoElement {
    fn t(x: &str) -> Inline {
        Inline::plain(x)
    }
    fn p(v: Vec<Inline>) -> Block {
        Block::Paragraph(v)
    }
    fn item(v: Vec<Inline>) -> ListItem {
        ListItem {
            task: None,
            blocks: vec![p(v)],
        }
    }
    fn task(done: bool, x: &str) -> ListItem {
        ListItem {
            task: Some(done),
            blocks: vec![p(vec![t(x)])],
        }
    }
    let sample = vec![
        Block::Heading {
            level: 1,
            inlines: vec![t("Permission timeouts")],
        },
        p(vec![
            t("Each pending request now gets a "),
            t("deadline").bold(),
            t(". If you have not answered, the "),
            t("daemon").italic(),
            t(" writes "),
            t("deny").code(),
            t(" back and the turn carries on. See the "),
            t("design notes").link("https://example.com"),
            t(", or drop the "),
            t("old poller").strike(),
            t("."),
        ]),
        Block::Heading {
            level: 2,
            inlines: vec![t("What changed")],
        },
        Block::List {
            ordered: false,
            start: 1,
            items: vec![
                ListItem {
                    task: None,
                    blocks: vec![
                        p(vec![t("The "), t("permission.respond").code(), t(" call")]),
                        Block::List {
                            ordered: false,
                            start: 1,
                            items: vec![
                                item(vec![t("takes an optional "), t("reason").code()]),
                                item(vec![t("is idempotent")]),
                            ],
                        },
                    ],
                },
                item(vec![t("Requests expire after "), t("60 s").bold()]),
            ],
        },
        Block::Heading {
            level: 3,
            inlines: vec![t("Next steps")],
        },
        Block::List {
            ordered: true,
            start: 1,
            items: vec![
                item(vec![t("Read the config")]),
                item(vec![t("Start the countdown")]),
                item(vec![t("Write the deny")]),
            ],
        },
        Block::List {
            ordered: false,
            start: 1,
            items: vec![task(true, "Daemon side"), task(false, "Reader view")],
        },
        Block::CodeBlock {
            lang: Some("rust".into()),
            text: "fn decide(req: &Request, now: u64) -> Decision {\n    if now > req.deadline { return Decision::Deny; } // a long line scrolls inside the block and never widens the message\n    Decision::Wait\n}\n".into(),
        },
        Block::Quote(vec![
            p(vec![t("A request nobody answers is a "), t("denied").bold(), t(" request.")]),
            Block::List {
                ordered: false,
                start: 1,
                items: vec![item(vec![t("never an allow")])],
            },
        ]),
        Block::Rule,
        Block::Table(Box::new(Table {
            align: vec![],
            header: vec![vec![t("Setting")], vec![t("Default")], vec![t("Notes")]],
            rows: vec![
                vec![
                    vec![t("timeout").code()],
                    vec![t("60 s")],
                    vec![t("per request, in the settings sheet")],
                ],
                vec![vec![t("on expiry").code()], vec![t("deny")], vec![t("or allow once")]],
            ],
        })),
        Block::Heading {
            level: 4,
            inlines: vec![t("Fourth level reads as bold body text")],
        },
    ];
    let streaming = vec![p(vec![
        t("Each pending request now gets a "),
        t("dead").bold(),
    ])];
    let panel = |x: f32, w: f32, label: &str, body: Div| {
        at((x, 36., w, 928.)).child(caption(label)).child(
            div()
                .mt(u(8.))
                .w_full()
                .px(u(20.))
                .py(u(18.))
                .rounded(u(14.))
                .bg(color(WINDOW))
                .border_1()
                .border_color(color(WINDOW_HAIRLINE))
                .child(body),
        )
    };
    div()
        .size_full()
        .child(panel(
            36.,
            510.,
            "message width 470 px, 14 px text",
            div().child(markdown(&sample, TYPE_BODY).id("m-msg")),
        ))
        .child(panel(
            566.,
            300.,
            "streaming: cut mid-**bold",
            div().child(
                markdown(&streaming, TYPE_BODY)
                    .fade(Some(Fade::new(
                        [(12, 0.9), (9, 0.6), (11, 0.3), (8, 0.1)].into_iter(),
                    )))
                    .id("m-stream"),
            ),
        ))
        .child(panel(
            886.,
            510.,
            "a formula that cannot be drawn: Fix, fixing, failed, fixed, as written",
            broken_formulas(),
        ))
}

fn broken_formulas() -> Div {
    let fixed = |as_written| FormulaFix::Fixed {
        by: [s("$$\\frac{a}{b} + c$$")].into(),
        as_written,
    };
    let looks = [
        FormulaFix::Offer,
        FormulaFix::Fixing,
        FormulaFix::Failed,
        fixed(false),
        fixed(true),
    ];
    let source = |n: usize| format!("$$ \\frac{{a}}{{b + c_{n} $$");
    let blocks: Vec<Block> = (0..looks.len())
        .map(|n| Block::Formula(source(n)))
        .collect();
    let fixes = looks.into_iter().enumerate();
    let buttons = FormulaButtons {
        fixes: fixes.map(|(n, fix)| (source(n).into(), fix)).collect(),
        on_click: std::rc::Rc::new(|_, _, _| {}),
    };
    let blocks = markdown(&blocks, TYPE_BODY).formulas(Some(buttons));
    div().child(blocks.id("m-broken"))
}
