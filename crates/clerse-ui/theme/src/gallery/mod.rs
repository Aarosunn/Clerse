//! Component gallery: every component in every state, on the real frame (page 0, "canvas family")
//! and on the menu surfaces (page 1, "menu family"). 1600 x 1000 design px, like the mockups.
//! Sample words are the mockups' own. Open with `clerse --fixture gallery` / `gallery-menu` /
//! `gallery-md` / `gallery-parts` / `gallery-motion`.
//! The gallery only arranges components; nothing here is a component of its own.

use crate::Icon;
use crate::components::*;
use crate::tokens::*;
use gpui::{
    AnyElement, Context, Div, IntoElement, ParentElement, Render, SharedString, Styled, Window, div,
};

/// The gallery view: `page` 0 is the canvas family, 1 the menu family, 2 the markdown samples,
/// 3 the shared canvas pieces (C0), 4 every motion.
pub struct Gallery {
    pub page: usize,
}

impl Gallery {
    pub fn new(page: usize) -> Self {
        Gallery { page }
    }
}

type R = (f32, f32, f32, f32);

/// Absolutely positioned box at a design-px rect.
fn at(r: R) -> Div {
    div()
        .absolute()
        .left(u(r.0))
        .top(u(r.1))
        .w(u(r.2))
        .h(u(r.3))
}

fn s(x: &str) -> SharedString {
    SharedString::from(x.to_string())
}

/// Small hint caption above a group.
fn caption(x: &str) -> Div {
    text(11., TEXT_HINT).child(s(x))
}

/// A section at a rect: label above, fill below holding `body`.
fn sec(rect: R, name: &str, count: u32, fill: Div) -> Div {
    at(rect).child(section(name, Some(count)).size_full().child(fill))
}

fn perm_options() -> Vec<PermOption> {
    vec![
        PermOption {
            key: "y".into(),
            label: "Allow once".into(),
            kind: ButtonKind::Warm,
            muted: false,
        },
        PermOption {
            key: "a".into(),
            label: "Always allow clippy".into(),
            kind: ButtonKind::Secondary,
            muted: false,
        },
        PermOption {
            key: "n".into(),
            label: "Deny".into(),
            kind: ButtonKind::Ghost,
            muted: true,
        },
    ]
}

fn selected_body() -> Div {
    // Messages are a 432 px column; the margin at its right holds the attachment buttons.
    let messages = div()
        .w(u(432.))
        .flex()
        .flex_col()
        .gap(u(17.))
        .child(bubble(
            "Show permission requests on the canvas instead of denying them in headless mode.",
            TYPE_BODY,
        ))
        .child(
            prose(TYPE_BODY)
                .text("Requests now appear as an inline card with the command, a countdown and three choices. Answers go back to Claude through ")
                .code("permission.respond")
                .text("."),
        )
        .child(bubble(
            "Requests from Claude should time out after 60 seconds and be denied automatically.",
            TYPE_BODY,
        ))
        // A minimised tool line: its wrench after the last word, its time and mark at the right.
        .child(
            div()
                .relative()
                .pr(u(tool_tail_w("3.1s", 1.) + TOOL_TAIL_ROOM))
                .child(
                    prose(TYPE_BODY)
                        .text("Each pending request now gets a deadline. If you haven't answered when it passes, the daemon writes a deny back to Claude and the turn carries on.")
                        .trail(Some(Trail::new(
                            div().flex().child(tool_wrench(1., false)),
                            tool_wrenches_w(1, 1.),
                        ))),
                )
                .child(div().absolute().right_0().bottom_0().child(tool_tail(
                    1.,
                    "3.1s",
                    ToolMark::Done,
                    tool_unfold(1.).into_any_element(),
                ))),
        )
        // The message j / k picked in a chat: the bar left of its bubble.
        .child(bubble_marked(
            "Make the timeout configurable, up to 120 seconds.",
            TYPE_BODY,
            Some(MessageMark::Bar),
        ))
        .child(
            prose(TYPE_BODY)
                .text("Added ")
                .code("permission.timeout")
                .text(" to settings, clamped to 10–120 s. I'd like to run clippy before finishing."),
        )
        .child(permission_card(
            "Allow Claude to run this command?",
            "cargo clippy -p clerse-daemon -- -D warnings",
            "41 s left",
            perm_options(),
            None,
        ))
        // A command that is shown in full, however long it is.
        .child(permission_card(
            "Codex wants to run",
            "",
            "41 s left",
            perm_options(),
            Some(
                perm_facts(
                    Some("/usr/bin/zsh -lc 'cargo build --release && cp target/release/clerse ~/bin/'".into()),
                    vec!["in the folder /srv/data".into()],
                    vec![],
                )
                .into_any_element(),
            ),
        ))
        // A folder's own Claude settings: used or left out?
        .child(folder_card(
            [
                ("Hook Stop \u{b7} .claude/settings.json".into(), Some("make lint".into())),
                ("Sets variables: RUST_LOG \u{b7} .claude/settings.json".into(), None),
            ]
            .into_iter(),
            "Use them? 1 hook. Hooks and servers run by themselves, without a card.".into(),
            [
                perm_button("Yes, use them", true).into_any_element(),
                perm_button("No, leave them out", false).into_any_element(),
            ],
        ))
        // An edit of several files that covers more than its files.
        .child(permission_card(
            "Codex wants to edit",
            "2 files",
            "41 s left",
            perm_options(),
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
        ))
        // A change with rows left out: a click on the last line shows them.
        .child(permission_card(
            "Claude wants to edit",
            "src/settings.rs",
            "41 s left",
            perm_options(),
            Some(
                diff_preview(
                    "gallery-diff",
                    vec![
                        diff_line(1, "pub timeout: u64,", DiffKind::Removed),
                        diff_line(1, "/// Seconds before denying.", DiffKind::Added),
                    ],
                    Some(diff_more("gallery-diff-more", 4, |_, _, _| {}).into_any_element()),
                )
                .into_any_element(),
            ),
        ));
    div()
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .px(u(20.))
        .pt(u(6.))
        .pb(u(15.))
        .child(messages)
        .child(
            div()
                .absolute()
                .left(u(463.))
                .top(u(249.))
                .flex()
                .flex_col()
                .gap(u(2.))
                .child(attach_button(AttachKind::File, false))
                .child(attach_button(AttachKind::Diff, false))
                .child(attach_button(AttachKind::Terminal, false)),
        )
        .child(
            div()
                .absolute()
                .left(u(463.))
                .top(u(390.))
                .child(attach_button(AttachKind::Diff, true)),
        )
        .child(div().flex_1())
        .child(div().mx(u(-5.)).child(Composer::full(
            text(TYPE_BODY, TEXT_PLACEHOLDER).child("Reply, or press / for commands"),
            FullComposer {
                fill: WINDOW,
                quiet: false,
                busy: false,
                agents: 0,
                status: None,
                branch: "main".into(),
                mode: "normal".into(),
                context_filled: 1,
                context_label: "11.8k".into(),
                model: "Opus 5.5".into(),
                effort: "High".into(),
            },
        )))
}

/// Body of a small unselected window: `content` rows, then the compact reply box.
fn branch_body(content: Vec<AnyElement>, placeholder: &str) -> Div {
    // The reply box is anchored to the bottom with absolute left/right: a wrapping paragraph above it
    // would otherwise let gpui shrink a `w_full` flex child to its content.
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
                .child(Composer::compact(
                    text(TYPE_SMALL_WINDOW, TEXT_HINT).child(s(placeholder)),
                )),
        )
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
    // Chats have no dot: a live, waiting, failed or stopped one gets a pill instead.

    // A folded chat: its head on a strip, the dash a square.
    let folded = at((96., 284., 250., TILE_TAB + FOLD_STRIP)).child(
        window_frame(true, "Main")
            .id("folded")
            .tile(true)
            .folded(true),
    );
    let states = sec(
        (96., 604., 250., 144.),
        "Dot states",
        4,
        section_fill()
            .flex()
            .flex_col()
            .gap(u(10.))
            .px(u(16.))
            .child(legend_row(DotState::Waiting, "waiting on you"))
            .child(legend_row(DotState::Running, "running"))
            .child(legend_row(DotState::Idle, "idle"))
            .child(legend_row(DotState::Done, "done")),
    );
    let sample = |y: f32, name: &str, what: &str| {
        at((100., y, 140., 40.))
            .flex()
            .flex_col()
            .justify_center()
            .child(text(TYPE_META, TEXT_SECONDARY).child(s(name)))
            .child(text(11., TEXT_HINT).child(s(what)))
    };
    let lines = sec(
        (96., 768., 250., 166.),
        "Lines",
        2,
        section_fill()
            .relative()
            .child(connector(
                &[(20., 36.), (50., 36.), (50., 58.), (84., 58.)],
                LineKind::Attachment,
            ))
            .child(connector(
                &[(20., 96.), (50., 96.), (50., 118.), (84., 118.)],
                LineKind::Branch,
            ))
            .child(sample(17., "Attachment", "what a message produced").left(u(104.)))
            .child(sample(77., "Branch", "where a thread split").left(u(104.))),
    );

    let sel = div().w_full().h_full().child(
        // Longer than the tab has room for: the title gives way, the pill and controls stay.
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
        2,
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
                // The message j / k picked in a branch: an outline round it.
                bubble_marked(
                    "Is that worth doing for v0?",
                    TYPE_SMALL_WINDOW,
                    Some(MessageMark::Outline),
                )
                .w(u(528.))
                    .into_any_element(),
                prose(TYPE_SMALL_WINDOW)
                    .text("Probably not. Restarts mid-request are rare and a denied request is easy to retry. I'd note it as a known limitation.")
                    .into_any_element(),
            ],
            "Reply on restart",
        ));
    let w2 = window_frame(false, "Per-tool timeouts")
        .id("win-pertool")
        .branch_point("Show the message this branch forks", |_, _, _| {})
        .meta("writing")
        .pill(Pill::Live)
        .scrolled(0.12, 0.5)
        .child(branch_body(
            vec![
                div()
                    .mt(u(-9.))
                    .child(
                        prose(TYPE_SMALL_WINDOW)
                            .text("control_request already carries the tool name, so each pending entry can look up its own deadline. I'd keep one default and let a few tools override it."),
                    )
                    .into_any_element(),
                tool_row(TYPE_TOOL_LINE, true, ["Edit", "src/settings.rs", "+22 \u{2212}4"], None, ToolMark::Done)
                    .into_any_element(),
                tool_row_warned(
                    TYPE_TOOL_LINE,
                    Some(TEXT_HINT),
                    ["Edit", "views/input.rs", "", "+2 \u{2212}4"],
                    None,
                    ToolMark::Done,
                    Some(also_edited_line(TYPE_TOOL_LINE, "also edited in Per-tool timeouts").into_any_element()),
                )
                .into_any_element(),
                tool_row_warned(
                    TYPE_TOOL_LINE,
                    Some(ACCENT_TEXT),
                    ["Edited 2 files", "", "+24 \u{2212}8", "3.1s"],
                    None,
                    ToolMark::Done,
                    Some(warn_mark(TYPE_TOOL_LINE).into_any_element()),
                )
                .into_any_element(),
                prose(TYPE_SMALL_WINDOW)
                    .text("Adding a ")
                    .code("per_tool")
                    .text(" map to PermissionSettings. A tool that isn't listed falls back to the default.")
                    .into_any_element(),
            ],
            "Reply on per-tool",
        ));
    let branches = sec(
        (944., 78., 616., 470.),
        "Branches",
        2,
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

    let stack = tab_stack(vec![
        StackTab {
            lead: TabLead::Icon(Icon::Diff),
            title: "ipc.rs".into(),
            meta: Some("+24 −3".into()),
            pill: None,
        },
        StackTab {
            lead: TabLead::Icon(Icon::Diff),
            title: "settings.rs".into(),
            meta: Some("+18 −2".into()),
            pill: None,
        },
    ])
    .child(
        diff_block(
            vec![
                diff_line(12, "pub struct PermissionSettings {", DiffKind::Context),
                diff_line(13, "    pub enabled: bool,", DiffKind::Context),
                diff_line(14, "    pub retries: u8,", DiffKind::Removed),
                diff_line(15, "}", DiffKind::Context),
            ],
            vec![
                diff_line(12, "pub struct PermissionSettings {", DiffKind::Context),
                diff_line(13, "    pub enabled: bool,", DiffKind::Context),
                diff_line(14, "    /// Seconds before denying.", DiffKind::Added),
                diff_line(15, "    pub timeout: u64,", DiffKind::Added),
                diff_line(16, "}", DiffKind::Context),
            ],
        )
        .into_any_element(),
    );
    let changes = sec(
        (944., 574., 616., 262.),
        "Changes",
        2,
        section_fill()
            .px(u(16.))
            .pt(u(10.))
            .child(div().w_full().h(u(214.)).child(stack)),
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
        .child(connector(
            &[(895., 263.1), (913.9, 263.1), (913.9, 136.1), (960., 136.1)],
            LineKind::Branch,
        ))
        .child(connector(
            &[
                (895., 426.5),
                (927.75, 426.5),
                (927.75, 354.1),
                (960., 354.1),
            ],
            LineKind::Branch,
        ))
        .child(connector(
            &[
                (895., 571.25),
                (921., 571.25),
                (921., 639.75),
                (960., 639.75),
            ],
            LineKind::Attachment,
        ))
        .child(folded)
        .child(states)
        .child(lines)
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

    use TileState::{Active, InView, Outside};
    let tiles: Vec<Div> = [
        ((1376., 881., 12., 22.), Outside),
        ((1408., 893., 31., 44.), Active),
        ((1443., 893., 35., 9.), InView),
        ((1443., 906., 35., 9.), InView),
        ((1443., 923., 35., 8.), InView),
        ((1484., 893., 31., 25.), Outside),
        ((1484., 923., 31., 16.), Outside),
        ((1402., 946., 60., 24.), Outside),
        ((1467., 946., 31., 19.), Outside),
    ]
    .iter()
    .map(|&(r, a)| minimap_tile(r, a))
    .collect();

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
    .overlay(rail(Some(1)))
    .overlay(popout((573., 12., 500., 50.)).child(crumb("clerse", "Permission timeouts", "main")))
    .overlay(popout((673., 934., 300., 54.)).child(bottom_bar(72)))
    .overlay(
        popout((1350., 850., 212., 22.))
            .justify_between()
            .child(minimap_header(false).w_full()),
    )
    .overlay(div().absolute().size_full().children(tiles))
    .overlay(minimap_lines(
        1392.5,
        13.,
        &[893., 896.3, 905.2, 908.5, 911.8, 915.],
    ))
    .overlay(minimap_viewport((1390., 884., 90., 58.)))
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

/// Markdown page: a sample reply using every construct at message width (14 px), and a reply cut
/// mid-`**bold` with the caret.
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
        Block::Table {
            header: vec![vec![t("Setting")], vec![t("Default")], vec![t("Notes")]],
            rows: vec![
                vec![
                    vec![t("timeout").code()],
                    vec![t("60 s")],
                    vec![t("per request, in the settings sheet")],
                ],
                vec![vec![t("on expiry").code()], vec![t("deny")], vec![t("or allow once")]],
            ],
        },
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
                    .fade(Some(Fade {
                        len: 40,
                        newest: 0.1,
                    }))
                    .id("m-stream"),
            ),
        ))
}
