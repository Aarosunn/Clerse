//! Gallery page 1: the menu family.

use super::*;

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

pub(super) fn menu_page() -> impl IntoElement {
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
