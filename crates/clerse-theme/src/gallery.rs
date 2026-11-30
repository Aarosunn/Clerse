//! Component gallery: every component in every state, on the real frame (page 0, "canvas family")
//! and on the menu surfaces (page 1, "menu family"). 1600 x 1000 design px, like the mockups.
//! Sample words are the mockups' own. Open with `clerse --fixture gallery` / `gallery-menu`.
//! The gallery only arranges components; nothing here is a component of its own.

use crate::Icon;
use crate::components::*;
use crate::tokens::*;
use gpui::{
    AnyElement, Context, Div, IntoElement, ParentElement, Render, SharedString, Styled, Window, div,
};

/// The gallery view: `page` 0 is the canvas family, 1 the menu family, 2 the markdown samples.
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
        .child(prose(TYPE_BODY).text("Each pending request now gets a deadline. If you haven't answered when it passes, the daemon writes a deny back to Claude and the turn carries on."))
        .child(bubble("Make the timeout configurable, up to 120 seconds.", TYPE_BODY))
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
                busy: false,
                status: None,
                branch: "main".into(),
                mode: "normal".into(),
                context_filled: 1,
                context_label: "11.8k".into(),
                model: "Opus 5.5".into(),
                permission: "ask".into(),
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
    let lead_icon = |i: Icon| TabLead::Icon(i);
    // Chats have no dot: a live, waiting, failed or stopped one gets a pill instead.
    let no_lead = TabLead::Dot(DotState::None);
    let col = |fill: Div| fill.flex().flex_col().gap(u(10.));

    let context = sec(
        (96., 78., 250., 174.),
        "Context",
        2,
        col(section_fill())
            .child(folded(lead_icon(Icon::File), "design-v0.pdf", "p. 4"))
            .child(folded(lead_icon(Icon::FolderTree), "Files", "3 changed")),
    );
    let parked = sec(
        (96., 284., 250., 294.),
        "Parked",
        4,
        col(section_fill())
            .child(folded(no_lead, ":set modal", "merged"))
            .child(folded_pill("Codex", "waiting for you", Pill::Waiting))
            .child(folded_pill("Fork storage", "running", Pill::Live))
            .child(folded_pill("Tidy tree", "stopped", Pill::Stopped)),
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
        .meta("failed")
        .pill(Pill::Failed)
        .child(branch_body(
            vec![
                bubble("Is that worth doing for v0?", TYPE_SMALL_WINDOW)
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
                tool_row(TYPE_TOOL_LINE, true, ["Edit", "src/settings.rs", "+22 \u{2212}4"], None, ToolMark::Done, 0)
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
        .child(context)
        .child(parked)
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
        ((1376., 875., 12., 22.), Outside),
        ((1408., 887., 31., 44.), Active),
        ((1443., 887., 35., 9.), InView),
        ((1443., 900., 35., 9.), InView),
        ((1443., 917., 35., 8.), InView),
        ((1484., 887., 31., 25.), Outside),
        ((1484., 917., 31., 16.), Outside),
        ((1402., 940., 60., 24.), Outside),
        ((1467., 940., 31., 19.), Outside),
    ]
    .iter()
    .map(|&(r, a)| minimap_tile(r, a))
    .collect();

    frame(
        (
            RAIL_WIDTH,
            FRAME_THICKNESS,
            1582. - RAIL_WIDTH,
            1000. - 2. * FRAME_THICKNESS,
        ),
        vec![
            top_popout(505., 500., 50.),
            bottom_popout(562.5, 385., 54.),
            corner_popout(250., 148.),
        ],
    )
    .on_canvas(world)
    .overlay(rail(false, Some(1)))
    .overlay(popout((577., 18., 500., 50.)).child(crumb("clerse", "Permission timeouts", "main")))
    .overlay(popout((634.5, 928., 385., 54.)).child(bottom_bar(72)))
    .overlay(
        popout((1350., 844., 212., 22.))
            .justify_between()
            .child(minimap_header().w_full()),
    )
    .overlay(div().absolute().size_full().children(tiles))
    .overlay(minimap_lines(
        1392.5,
        13.,
        &[887., 890.3, 899.2, 902.5, 905.8, 909.],
    ))
    .overlay(minimap_viewport((1390., 878., 90., 58.)))
    .overlay(
        at((1090., 30., 300., 16.)).child(caption("canvas family: rail, popouts, windows, lines")),
    )
}

// ---- Page 1: menu family ----

/// A captioned list: items follow each other with no gap (rows are contiguous).
fn group(title: &str, w: f32) -> Div {
    div()
        .flex_none()
        .w(u(w))
        .flex()
        .flex_col()
        .child(caption(title).mb(u(10.)))
}

/// A captioned group of separate controls, `gap` px apart.
fn spaced(title: &str, w: f32, gap: f32) -> Div {
    div()
        .flex_none()
        .w(u(w))
        .flex()
        .flex_col()
        .gap(u(gap))
        .child(caption(title))
}

fn row() -> Div {
    div().flex().items_center().gap(u(8.))
}

fn menu_page() -> impl IntoElement {
    let buttons = spaced(
        "buttons: primary, warm, secondary, ghost, danger; focus and disabled",
        420.,
        10.,
    )
    .child(
        row()
            .child(button("Open", ButtonKind::Primary).key("↵"))
            .child(button("Canvas", ButtonKind::Ghost).key("c"))
            .child(button("Reader", ButtonKind::Ghost).key("r")),
    )
    .child(
        row()
            .child(button("Allow once", ButtonKind::Warm).key("y"))
            .child(button("Always allow clippy", ButtonKind::Secondary).key("a"))
            .child(button("Deny", ButtonKind::Ghost).key("n").muted()),
    )
    .child(
        row()
            .child(button("Star", ButtonKind::Ghost).key("s"))
            .child(button("Archive", ButtonKind::Ghost).key("a"))
            .child(button("Move to trash", ButtonKind::Danger).key("d")),
    )
    .child(
        row()
            .child(
                button("Move to", ButtonKind::Primary)
                    .key("m")
                    .focused(true),
            )
            .child(button("Move here", ButtonKind::Primary).disabled(true))
            .child(
                button("New", ButtonKind::Secondary)
                    .size(ButtonSize::Large)
                    .icon(Icon::Plus),
            ),
    );
    let chips = spaced("chips: dropdown, selected + count, icon, dot", 420., 8.)
        .child(
            row()
                .child(chip("Type").dropdown())
                .child(chip("Collection").dropdown())
                .child(chip("Status").dropdown()),
        )
        .child(
            row()
                .child(chip("All").count(4).selected(true))
                .child(chip("Commands").count(2).icon(Icon::SquareTerminal))
                .child(chip("Edits").count(1).icon(Icon::Diff)),
        )
        .child(
            row()
                .child(chip("Network").count(1).icon(Icon::Search))
                .child(chip("4 live").dot(DotState::Running).tall())
                .child(chip("waiting on you").dot(DotState::Waiting)),
        );
    let seg_icons = |sel| {
        segmented(
            vec![
                SegItem::Icon(Icon::List),
                SegItem::Icon(Icon::LayoutGrid),
                SegItem::Icon(Icon::Columns3),
            ],
            sel,
            true,
        )
    };
    let segs = spaced("segmented toggles and search field", 420., 10.)
        .child(
            row()
                .gap(u(16.))
                .child(segmented(
                    vec![seg_text("First"), seg_text("Second")],
                    0,
                    false,
                ))
                .child(segmented(
                    vec![seg_text("First"), seg_text("Second")],
                    1,
                    false,
                )),
        )
        .child(row().gap(u(16.)).child(seg_icons(0)).child(seg_icons(2)))
        .child(search_field(
            "Search workspaces, chats and files",
            Some("ctrl k"),
            400.,
        ));
    let pick = spaced("pick-up card", 420., 10.).child(
        div().w(u(300.)).child(pickup_card(
            "clerse",
            "Clerse",
            DotState::Waiting,
            "Permission timeouts",
            prose(TYPE_META)
                .color(TEXT_SECONDARY)
                .plain_code()
                .text("Wants to run ")
                .code("cargo clippy")
                .text(" before it finishes. Settings change is done."),
            "Waiting on you",
            "41 s left",
        )),
    );

    let atoms = spaced(
        "checkbox, toggle, slider, dropdown, meter, badge, dots, keycaps",
        300.,
        10.,
    )
    .child(
        row()
            .gap(u(14.))
            .child(checkbox(false))
            .child(checkbox(true))
            .child(toggle(true))
            .child(toggle(false))
            .child(badge(1))
            .child(badge(12)),
    )
    .child(
        row()
            .gap(u(12.))
            .child(slider(0.45, 170.))
            .child(mono(TYPE_LABEL, TEXT).child("60 s")),
    )
    .child(row().child(chip("Deny and keep going").dropdown()))
    .child(context_meter(1, "11.8k"))
    .child(context_meter(5, "58.0k"))
    .child(context_meter(10, "200k"))
    .child(
        row()
            .gap(u(14.))
            .child(dot(DotState::Waiting))
            .child(dot(DotState::Running))
            .child(dot(DotState::Idle))
            .child(dot(DotState::Done)),
    )
    .child(
        row()
            .gap(u(4.))
            .child(kbd("j"))
            .child(kbd("k"))
            .child(kbd("space"))
            .child(kbd("ctrl k"))
            .child(kbd_icon(Icon::CornerDownLeft)),
    );

    let sidebar = group("sidebar rows, section header, daemon footer", 232.)
        .child(side_row(Icon::House, "Home", None, false, true))
        .child(side_row(Icon::Star, "Starred", Some(3), false, false))
        .child(side_row(Icon::CirclePlay, "Running", Some(3), false, false))
        .child(side_row(
            Icon::CircleAlert,
            "Waiting on you",
            Some(1),
            true,
            false,
        ))
        .child(side_row(Icon::Trash2, "Trash", None, false, false))
        .child(sidebar_header("Collections", true))
        .child(side_row(Icon::Folder, "Clerse", Some(3), false, false))
        .child(daemon_footer("Daemon running", "13 workspaces, 81 chats"));
    let details = group("underline tabs, key/value rows, countdown bar", 300.)
        .child(underline_tabs(&["Details", "Activity"], 0))
        .child(div().h(u(8.)))
        .child(kv_row("Collection", "Clerse", false))
        .child(kv_row("Agent", "Claude Code, Opus 5.5", false))
        .child(kv_row("Location", "~/code/clerse", true))
        .child(div().h(u(10.)))
        .child(
            text_w(TYPE_BODY, TEXT, WEIGHT_SEMIBOLD)
                .mb(u(8.))
                .child("Allow Claude to run this command?"),
        )
        .child(countdown_bar(0.68));

    let cols = [
        column("Name").strong(),
        column("Collection").width(100.),
        column("Chats").width(64.),
        column("Last active").width(100.),
        column("Status").width(106.),
    ];
    let row_cells = |name: &str, coll: &str, n: &str, when: &str, st: Cell| {
        vec![
            cell_text(name.to_string()),
            cell_text(coll.to_string()),
            cell_mono(n.to_string()),
            cell_mono(when.to_string()),
            st,
        ]
    };
    let table = group(
        "selection bar, table header, group header, rows: plain, cursor (the one accent), marked, status, two-line, indented child",
        700.,
    )
    .child(
        selection_bar(
            3,
            vec![
                ("m", "Move to", ButtonKind::Primary),
                ("s", "Star", ButtonKind::Ghost),
                ("a", "Archive", ButtonKind::Ghost),
                ("d", "Move to trash", ButtonKind::Danger),
            ],
            ("ctrl a", "Select all"),
        )
        .mb(u(12.)),
    )
    .child(table_header(&cols, true, Some(3)))
    .child(group_header("Today", 6))
    .child(table_row(
        RowKind::Cursor,
        Some(false),
        Some(Icon::Folder),
        &cols,
        row_cells(
            "clerse",
            "Clerse",
            "16",
            "4 min ago",
            cell_status(DotState::Waiting, "waiting on you"),
        ),
    ))
    .child(table_row(
        RowKind::Plain,
        Some(false),
        Some(Icon::Folder),
        &cols,
        row_cells(
            "quickshell-bar",
            "Desktop",
            "5",
            "12 min ago",
            cell_status(DotState::Running, "running"),
        ),
    ))
    .child(table_row(
        RowKind::Marked,
        Some(true),
        Some(Icon::Folder),
        &cols,
        row_cells("eecs482-p4-fs", "Unsorted", "2", "today 9:12", Cell::Empty),
    ))
    .child(
        table_row(
            RowKind::Plain,
            Some(false),
            Some(Icon::SquareTerminal),
            &cols,
            vec![
                cell_two_line(
                    "cargo clippy -p clerse-daemon",
                    "clerse / Permission timeouts, Claude Code",
                ),
                cell_text("Command"),
                Cell::Empty,
                cell_mono("0:41"),
                Cell::Empty,
            ],
        )
        .height(66.),
    )
    .child(
        list_row(RowKind::Plain)
            .indent(2)
            .child(any(dot(DotState::Idle)))
            .child(any(text(TYPE_LABEL, TEXT).child("Survive a daemon restart")))
            .child(any(div().flex_1()))
            .child(any(mono(TYPE_META, TEXT_HINT).child("1 h"))),
    );
    let threads = group(
        "detail rows: thread state, decided requests; status line below",
        700.,
    )
    .child(thread_row(
        DotState::Waiting,
        "Permission timeouts",
        "waiting",
    ))
    .child(thread_row(
        DotState::Running,
        "Per-tool timeouts",
        "writing",
    ))
    .child(decided_row(
        true,
        "Allowed once",
        "cargo test -p clerse-daemon",
        "clerse",
        "10:21",
    ))
    .child(decided_row(
        false,
        "Timed out, denied",
        "rm -rf target/debug",
        "gpui-playground",
        "9:47",
    ));
    let settings = group(
        "sheet with one settings card: focused row (outline), plain row",
        700.,
    )
    .child(
        sheet().p(u(10.)).child(
            settings_card()
                .child(setting_row(
                    "Approval timeout",
                    "A pending request is denied when time runs out. 10 to 120 s.",
                    row()
                        .gap(u(14.))
                        .child(slider(0.45, 202.))
                        .child(mono(TYPE_LABEL, TEXT).child("60 s"))
                        .into_any_element(),
                    true,
                    false,
                ))
                .child(setting_row(
                    "Ask before network access",
                    "Network tools wait for you.",
                    toggle(true).into_any_element(),
                    false,
                    true,
                )),
        ),
    );

    let left = div()
        .flex()
        .flex_col()
        .gap(u(26.))
        .child(buttons)
        .child(chips)
        .child(segs)
        .child(pick);
    let mid = div()
        .flex()
        .flex_col()
        .gap(u(26.))
        .child(atoms)
        .child(sidebar)
        .child(details);
    let right = div()
        .flex()
        .flex_col()
        .gap(u(12.))
        .child(page_title("Home"))
        .child(table)
        .child(threads)
        .child(settings);

    div().size_full().bg(color(MENU_APP)).p(u(24.)).child(
        div()
            .size_full()
            .rounded(u(18.))
            .bg(color(MENU_CARD))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .p(u(28.))
                    .flex()
                    .gap(u(36.))
                    .child(left)
                    .child(mid)
                    .child(right),
            )
            .child(status_line(
                "Waiting on you",
                "1 of 4",
                "Sorted by time left",
                &[("j k", "move"), ("y a n", "decide"), ("↵", "open")],
            )),
    )
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .font_family(ui_font())
            .bg(color(CANVAS))
            .child(match self.page {
                0 => canvas_page().into_any_element(),
                1 => menu_page().into_any_element(),
                _ => markdown_page().into_any_element(),
            })
    }
}

/// Markdown page: a sample reply using every construct at message width (14 px) and Reader width
/// (15.75 px), and a reply cut mid-`**bold` with the caret.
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
            680.,
            "Reader width 640 px, 15.75 px text",
            div().child(
                markdown(&sample, TYPE_READER_BODY)
                    .line(1.65)
                    .id("m-reader"),
            ),
        ))
        .child(panel(
            1266.,
            300.,
            "streaming: cut mid-**bold",
            div().child(markdown(&streaming, TYPE_BODY).caret(true).id("m-stream")),
        ))
}
