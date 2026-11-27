//! Component gallery: every component in every state, on the real frame (page 0, "canvas family")
//! and on the menu surfaces (page 1, "menu family"). 1600 x 1000 design px, like the mockups.
//! Sample words are the mockups' own. Open with `clerse --fixture gallery` / `gallery-menu`.

use crate::Icon;
use crate::components::*;
use crate::icons::icon;
use crate::shapes::{self};
use crate::tokens::*;
use gpui::{
    AnyElement, Context, Div, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    canvas, div, point, px, relative,
};

/// The gallery view: `page` 0 is the canvas family, 1 the menu family.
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

fn s(x: &str) -> SharedString {
    SharedString::from(x.to_string())
}

/// Small hint caption above a group.
fn caption(x: &str) -> Div {
    text(11., TEXT_HINT).child(s(x))
}

/// Wrapping paragraph text.
fn para(size: f32, c: u32) -> Div {
    text(size, c).line_height(relative(1.6)).whitespace_normal()
}

/// Paragraph with inline code: words wrap as flex items, `(text, is_code)` parts.
fn rich(size: f32, parts: &[(&str, bool)]) -> Div {
    let words = parts.iter().flat_map(|&(t, is_code)| {
        t.split_whitespace().map(move |w| {
            if is_code {
                mono(12., TEXT)
                    .px(u(5.))
                    .rounded(u(4.))
                    .bg(color(WINDOW_RAISED))
                    .child(s(w))
            } else {
                text(size, TEXT).child(s(w))
            }
        })
    });
    div()
        .flex()
        .flex_wrap()
        .gap_x(u(size * 0.28))
        .gap_y(u(size * 0.4))
        .children(words)
}

fn bubble(x: &str) -> Div {
    para(14., TEXT)
        .px(u(14.))
        .py(u(8.))
        .rounded(u(10.))
        .bg(color(WINDOW_RAISED))
        .child(s(x))
}

fn pt(x: f32, y: f32) -> gpui::Point<gpui::Pixels> {
    point(px(x), px(y))
}

fn permission_card() -> Div {
    div()
        .px(u(16.))
        .pt(u(12.))
        .pb(u(15.))
        .flex()
        .flex_col()
        .gap(u(12.))
        .rounded(u(12.))
        .bg(color(RAISED_CARD))
        .border_1()
        .border_color(color(KEYCAP_BORDER))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(text_w(14., TEXT, WEIGHT_MEDIUM).child("Allow Claude to run this command?"))
                .child(mono(12., ACCENT_TEXT).child("41 s left")),
        )
        .child(
            mono(12., TEXT)
                .px(u(13.))
                .h(u(36.))
                .flex()
                .items_center()
                .rounded(u(8.))
                .bg(color(WINDOW))
                .border_1()
                .border_color(color(KEYCAP_BORDER))
                .child("cargo clippy -p clerse-daemon -- -D warnings"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.))
                .child(button("Allow once", ButtonKind::Warm).key("1"))
                .child(button("Always allow clippy", ButtonKind::Secondary).key("2"))
                .child(button("Deny", ButtonKind::Ghost).key("3").muted()),
        )
}

/// A small attachment button in the message margin (diff, terminal output, file).
fn attach_button(i: Icon) -> Div {
    div()
        .size(u(26.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(6.))
        .child(icon(i, u(14.), color(TEXT_HINT)))
}

fn selected_body() -> Div {
    // Messages are a 432 px column; the margin at its right holds the attachment buttons.
    let messages = div()
        .w(u(432.))
        .flex()
        .flex_col()
        .gap(u(18.))
        .child(bubble(
            "Show permission requests on the canvas instead of denying them in headless mode.",
        ))
        .child(rich(
            14.,
            &[
                ("Requests now appear as an inline card with the command, a countdown and three choices. Answers go back to Claude through", false),
                ("permission.respond", true),
                (".", false),
            ],
        ))
        .child(bubble(
            "Requests from Claude should time out after 60 seconds and be denied automatically.",
        ))
        .child(rich(
            14.,
            &[("Each pending request now gets a deadline. If you haven't answered when it passes, the daemon writes a deny back to Claude and the turn carries on.", false)],
        ))
        .child(bubble("Make the timeout configurable, up to 120 seconds."))
        .child(rich(
            14.,
            &[
                ("Added", false),
                ("permission.timeout", true),
                ("to settings, clamped to 10–120 s. I'd like to run clippy before finishing.", false),
            ],
        ))
        .child(permission_card());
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
                .top(u(251.))
                .flex()
                .flex_col()
                .gap(u(4.))
                .child(attach_button(Icon::FileText))
                .child(attach_button(Icon::Diff))
                .child(attach_button(Icon::SquareTerminal)),
        )
        .child(
            div()
                .absolute()
                .left(u(463.))
                .top(u(395.))
                .child(attach_button(Icon::Diff).bg(color(CONTROL_FILL))),
        )
        .child(div().flex_1())
        .child(div().mx(u(-5.)).child(Composer::full(
            text(14., TEXT_HINT).child("Reply, or press / for commands"),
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
                    text(12., TEXT_HINT).child(s(placeholder)),
                )),
        )
}

fn small_bubble(x: &str, w: f32) -> AnyElement {
    text(12., TEXT)
        .w(u(w))
        .px(u(12.))
        .h(u(30.))
        .flex()
        .items_center()
        .rounded(u(8.))
        .bg(color(WINDOW_RAISED))
        .child(s(x))
        .into_any_element()
}

fn small_para(x: &str) -> AnyElement {
    para(11.5, TEXT).px(u(2.)).child(s(x)).into_any_element()
}

fn legend_row(state: DotState, word: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(10.))
        .child(
            div()
                .w(u(12.))
                .flex()
                .justify_center()
                .child(dot(state, 9.)),
        )
        .child(text(12., TEXT_SECONDARY).child(s(word)))
}

fn folded_item(leading: AnyElement, title: &str, meta: &str) -> Div {
    div().w(u(222.)).child(folded(leading, title, meta))
}

fn canvas_page() -> impl IntoElement {
    // Lines under the windows: two branches (left turns then right), one attachment, then the legend samples.
    let lines = canvas(
        |_, _, _| {},
        |_, _, window, _| {
            let br = (px(10.), px(LINE_BRANCH_WIDTH), color(LINE_BRANCH));
            let pa = [(895., 263.1), (913.9, 263.1), (913.9, 136.1), (960., 136.1)];
            let pb = [
                (895., 426.5),
                (927.75, 426.5),
                (927.75, 354.1),
                (960., 354.1),
            ];
            let pc = [
                (895., 571.25),
                (921., 571.25),
                (921., 639.75),
                (960., 639.75),
            ];
            for p in [pa, pb] {
                let v: Vec<_> = p.iter().map(|&(x, y)| pt(x, y)).collect();
                shapes::paint_boxy_line(window, &v, br.0, br.1, br.2);
            }
            let v: Vec<_> = pc.iter().map(|&(x, y)| pt(x, y)).collect();
            shapes::paint_boxy_line(
                window,
                &v,
                px(10.),
                px(LINE_ATTACHMENT_WIDTH),
                color(LINE_ATTACHMENT),
            );
            // Legend samples.
            let a = [(116., 840.), (146., 840.), (146., 862.), (180., 862.)];
            let b = [(116., 900.), (146., 900.), (146., 922.), (180., 922.)];
            let a: Vec<_> = a.iter().map(|&(x, y)| pt(x, y)).collect();
            let b: Vec<_> = b.iter().map(|&(x, y)| pt(x, y)).collect();
            shapes::paint_boxy_line(
                window,
                &a,
                px(10.),
                px(LINE_ATTACHMENT_WIDTH),
                color(LINE_ATTACHMENT),
            );
            shapes::paint_boxy_line(window, &b, br.0, br.1, br.2);
        },
    );

    let context = at((96., 104., 250., 148.))
        .rounded(u(16.))
        .bg(color_a(SECTION_FILL_A));
    let parked = at((96., 312., 250., 266.))
        .rounded(u(16.))
        .bg(color_a(SECTION_FILL_A));
    let states = at((96., 628., 250., 120.))
        .rounded(u(16.))
        .bg(color_a(SECTION_FILL_A))
        .p(u(16.))
        .flex()
        .flex_col()
        .gap(u(10.))
        .child(legend_row(DotState::Waiting, "waiting on you"))
        .child(legend_row(DotState::Running, "running"))
        .child(legend_row(DotState::Idle, "idle"))
        .child(legend_row(DotState::Done, "done"));
    let lines_box = at((96., 792., 250., 142.))
        .rounded(u(16.))
        .bg(color_a(SECTION_FILL_A));
    let main_fill = at((364., 104., 548., 830.))
        .rounded(u(16.))
        .bg(color_a(SECTION_FILL_A));
    let branches = at((944., 104., 616., 444.))
        .rounded(u(16.))
        .bg(color_a(SECTION_FILL_A));
    let changes = at((944., 600., 616., 212.))
        .rounded(u(16.))
        .bg(color_a(SECTION_FILL_A));

    let label = |x: f32, y: f32, name: &str, n: u32| {
        at((x, y, 300., 17.))
            .flex()
            .items_center()
            .gap(u(8.))
            .child(text(13., TEXT_SECONDARY).child(s(name)))
            .child(text(12., TEXT_FAINT).child(s(&n.to_string())))
    };
    let note = |x: f32, y: f32, t: &str| {
        at((x, y, 400., 17.))
            .flex()
            .items_center()
            .child(caption(t))
    };

    let sel = at((382., 124., 513., 774.)).child(
        window_frame(true, "Permission timeouts")
            .dot(DotState::Waiting)
            .meta("4 min ago")
            .child(selected_body()),
    );
    let w1 = at((960., 121., 590., 186.)).child(
        window_frame(false, "Survive a daemon restart")
            .dot(DotState::Idle)
            .meta("1 h ago")
            .child(branch_body(
                vec![
                    small_bubble("Is that worth doing for v0?", 528.),
                    small_para("Probably not. Restarts mid-request are rare and a denied request is easy to retry. I'd note it as a known limitation."),
                ],
                "Reply on restart",
            )),
    );
    let w2 = at((960., 339., 590., 187.)).child(
        window_frame(false, "Per-tool timeouts")
            .dot(DotState::Running)
            .meta("writing")
            .child(branch_body(
                vec![
                    small_para("control_request already carries the tool name, so each pending entry can look up its own deadline. I'd keep one default and let a few tools override it."),
                    div()
                        .flex()
                        .items_center()
                        .gap(u(16.))
                        .px(u(2.))
                        .child(mono(10.5, TEXT_FAINT).child("Edit"))
                        .child(mono(10.5, TEXT_SECONDARY).child("src/settings.rs"))
                        .child(div().flex_1())
                        .child(mono(10.5, TEXT_FAINT).child("+22 -4"))
                        .into_any_element(),
                    rich(11.5, &[("Adding a", false), ("per_tool", true), ("map to PermissionSettings. A tool that isn't listed falls back to the default.", false)]).into_any_element(),
                ],
                "Reply on per-tool",
            )),
    );
    let stack = at((960., 610., 583., 180.)).child(tab_stack(
        583.,
        &[
            (0., 244., "settings.rs"),
            (131., 230., "settings.rs"),
            (281., 170., "lib.rs"),
        ],
        70.,
    ));

    let file = |i| icon(i, u(15.), color(TEXT_HINT)).into_any_element();
    let d = |s| dot(s, 7.).into_any_element();
    let ctx = at((110., 118., 222., 46.)).child(folded_item(
        file(Icon::FileText),
        "design-v0.pdf",
        "p. 4",
    ));
    let ctx2 =
        at((110., 174., 222., 46.)).child(folded_item(file(Icon::ListTree), "Files", "3 changed"));
    let parked_items = [
        (":set modal", "merged", DotState::Done),
        ("Hot-reload", "merged", DotState::Done),
        ("Fork storage", "done", DotState::Done),
        ("Tidy tree", "idle", DotState::Idle),
    ];
    let parked_els: Vec<Div> = parked_items
        .iter()
        .enumerate()
        .map(|(i, &(t, m, st))| {
            at((110., 324. + 56. * i as f32, 222., 46.)).child(folded_item(d(st), t, m))
        })
        .collect();

    let overlay_rail = rail(false, Some(1));
    let crumb_pop =
        popout((577., 18., 500., 50.)).child(crumb("clerse", "Permission timeouts", "main"));
    let bar_pop = popout((577., 928., 500., 54.)).child(bottom_bar(72));
    let map_head = popout((1350., 844., 212., 22.))
        .justify_between()
        .child(minimap_header().w_full());
    let tiles: Vec<Div> = [
        ((1376., 875., 12., 22.), false),
        ((1408., 887., 31., 44.), true),
        ((1443., 887., 35., 9.), false),
        ((1443., 900., 35., 9.), false),
        ((1443., 917., 35., 8.), false),
        ((1484., 887., 31., 25.), false),
        ((1484., 917., 31., 16.), false),
        ((1402., 940., 60., 24.), false),
        ((1467., 940., 31., 19.), false),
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
            bottom_popout(505., 500., 54.),
            corner_popout(250., 148.),
        ],
    )
    .on_canvas(lines.absolute().size_full())
    .on_canvas(context)
    .on_canvas(parked)
    .on_canvas(states)
    .on_canvas(lines_box)
    .on_canvas(main_fill)
    .on_canvas(branches)
    .on_canvas(changes)
    .on_canvas(label(102., 78., "Context", 2))
    .on_canvas(label(102., 284., "Parked", 4))
    .on_canvas(label(102., 604., "Dot states", 4))
    .on_canvas(label(102., 768., "Lines", 2))
    .on_canvas(label(370., 78., "Main thread", 2))
    .on_canvas(label(950., 78., "Branches", 2))
    .on_canvas(label(950., 574., "Changes", 1))
    .on_canvas(note(
        470.,
        78.,
        "selected window, full composer, permission card",
    ))
    .on_canvas(note(1050., 78., "unselected windows, compact composer"))
    .on_canvas(note(1050., 574., "tab stack"))
    .on_canvas(note(214., 284., "folded items"))
    .on_canvas(
        at((196., 826., 140., 40.))
            .flex()
            .flex_col()
            .justify_center()
            .child(text(12., TEXT_SECONDARY).child("Attachment"))
            .child(text(11., TEXT_HINT).child("what a message produced")),
    )
    .on_canvas(
        at((196., 886., 140., 40.))
            .flex()
            .flex_col()
            .justify_center()
            .child(text(12., TEXT_SECONDARY).child("Branch"))
            .child(text(11., TEXT_HINT).child("where a thread split")),
    )
    .on_canvas(ctx)
    .on_canvas(ctx2)
    .on_canvas(div().absolute().size_full().children(parked_els))
    .on_canvas(sel)
    .on_canvas(w1)
    .on_canvas(w2)
    .on_canvas(stack)
    .overlay(overlay_rail)
    .overlay(crumb_pop)
    .overlay(bar_pop)
    .overlay(map_head)
    .overlay(div().absolute().size_full().children(tiles))
    .overlay(minimap_viewport((1390., 878., 90., 58.)))
    .overlay(
        at((600., 22., 800., 16.))
            .left(u(1090.))
            .top(u(30.))
            .w(u(300.))
            .child(caption("canvas family: rail, popouts, windows, lines")),
    )
}

// ---- Page 1: menu family ----

fn group(title: &str, w: f32) -> Div {
    div()
        .w(u(w))
        .flex()
        .flex_col()
        .gap(u(10.))
        .child(caption(title))
}

fn row() -> Div {
    div().flex().items_center().gap(u(8.))
}

fn side_row(i: Icon, label: &str, count: Option<u32>, kind: RowKind) -> ListRow {
    let c = if kind == RowKind::Current {
        TEXT
    } else {
        TEXT_SECONDARY
    };
    let mut r = list_row(kind)
        .height(36.)
        .child(icon(i, u(16.), color(c)).into_any_element())
        .child(text(14., c).child(s(label)).into_any_element())
        .child(div().flex_1().into_any_element());
    if let Some(n) = count {
        r = r.child(
            text(12., TEXT_FAINT)
                .child(s(&n.to_string()))
                .into_any_element(),
        );
    }
    r
}

fn table_row(
    kind: RowKind,
    name: &str,
    coll: &str,
    threads: &str,
    when: &str,
    checked: Option<bool>,
) -> ListRow {
    let cursor = kind == RowKind::Cursor;
    let mut r = list_row(kind);
    if let Some(c) = checked {
        r = r.child(checkbox(c).into_any_element());
    }
    // No hollow icon on the cursor row: its accent fill must stay one connected region.
    let lead = if cursor {
        dot(DotState::OnAccent, 7.).into_any_element()
    } else {
        icon(Icon::Folder, u(17.), color(TEXT_HINT)).into_any_element()
    };
    r.child(
        div()
            .w(u(16.))
            .flex()
            .justify_center()
            .child(lead)
            .into_any_element(),
    )
    .child(
        text_w(TYPE_TABLE_ROW, TEXT, WEIGHT_MEDIUM)
            .w(u(160.))
            .child(s(name))
            .into_any_element(),
    )
    .child(
        text(TYPE_TABLE_ROW, if cursor { TEXT } else { TEXT_SECONDARY })
            .w(u(100.))
            .child(s(coll))
            .into_any_element(),
    )
    .child(
        mono(12., if cursor { TEXT } else { TEXT_FAINT })
            .w(u(50.))
            .child(s(threads))
            .into_any_element(),
    )
    .child(
        mono(12., if cursor { TEXT } else { TEXT_FAINT })
            .child(s(when))
            .into_any_element(),
    )
}

/// Detail row: dot, name, right-aligned mono state word.
fn thread_row(state: DotState, name: &str, word: &str, word_c: u32) -> ListRow {
    list_row(RowKind::Plain)
        .height(34.)
        .child(dot(state, 7.).into_any_element())
        .child(
            text_w(13., TEXT, WEIGHT_MEDIUM)
                .child(s(name))
                .into_any_element(),
        )
        .child(div().flex_1().into_any_element())
        .child(mono(11.5, word_c).child(s(word)).into_any_element())
}

/// Decided request: check or cross with a word, the command in mono, the time at the right.
fn decided_row(ok: bool, word: &str, cmd: &str, time: &str) -> ListRow {
    let (i, c) = if ok {
        (Icon::Check, SUCCESS)
    } else {
        (Icon::X, DANGER)
    };
    list_row(RowKind::Plain)
        .height(34.)
        .child(icon(i, u(14.), color(c)).into_any_element())
        .child(text(12.5, c).w(u(110.)).child(s(word)).into_any_element())
        .child(mono(12., TEXT).child(s(cmd)).into_any_element())
        .child(div().flex_1().into_any_element())
        .child(mono(11.5, TEXT_FAINT).child(s(time)).into_any_element())
}

fn menu_page() -> impl IntoElement {
    let buttons = group(
        "buttons: primary, warm, secondary, ghost, danger; focus and disabled",
        430.,
    )
    .child(
        row()
            .child(button("Open", ButtonKind::Primary).key("↵"))
            .child(button("Canvas", ButtonKind::Ghost).key("c"))
            .child(button("Reader", ButtonKind::Ghost).key("r")),
    )
    .child(
        row()
            .child(button("Allow once", ButtonKind::Warm).key("1"))
            .child(button("Always allow clippy", ButtonKind::Secondary).key("2"))
            .child(button("Deny", ButtonKind::Ghost).key("3").muted()),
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
                    .large()
                    .icon(Icon::Plus),
            ),
    );
    let chips = group("chips: dropdown, selected + count, icon, dot", 430.)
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
    let segs = group("segmented toggles and search field", 430.)
        .child(
            row()
                .gap(u(16.))
                .child(segmented(
                    vec![seg_text("Continue"), seg_text("Branch")],
                    0,
                    false,
                ))
                .child(segmented(
                    vec![seg_text("Continue"), seg_text("Branch")],
                    1,
                    false,
                )),
        )
        .child(row().gap(u(16.)).child(seg_icons(0)).child(seg_icons(2)))
        .child(search_field(
            "Search workspaces, threads and files",
            Some("ctrl k"),
            420.,
        ));
    let atoms = group(
        "checkbox, toggle, slider, dropdown, meter, badge, dots, keycaps",
        300.,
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
            .child(mono(13., TEXT).child("60 s")),
    )
    .child(row().child(chip("Deny and keep going").dropdown()))
    .child(context_meter(1, "11.8k"))
    .child(context_meter(5, "58.0k"))
    .child(context_meter(10, "200k"))
    .child(
        row()
            .gap(u(14.))
            .child(dot(DotState::Waiting, 10.))
            .child(dot(DotState::Running, 10.))
            .child(dot(DotState::Idle, 10.))
            .child(dot(DotState::Done, 10.)),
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

    let sidebar = group("sidebar rows: current pill, counts", 232.)
        .child(side_row(Icon::House, "Home", None, RowKind::Current))
        .child(side_row(Icon::Clock, "Recent", None, RowKind::Bare))
        .child(side_row(Icon::Star, "Starred", Some(3), RowKind::Bare))
        .child(side_row(
            Icon::CirclePlay,
            "Running",
            Some(3),
            RowKind::Bare,
        ))
        .child(side_row(
            Icon::CircleAlert,
            "Waiting on you",
            Some(1),
            RowKind::Bare,
        ))
        .child(side_row(Icon::Archive, "Archive", Some(4), RowKind::Bare))
        .child(side_row(Icon::Trash2, "Trash", None, RowKind::Bare));

    let table = group(
        "table rows: plain, cursor (the one accent), marked, indented child",
        660.,
    )
    .child(
        div()
            .w_full()
            .rounded(u(10.))
            .bg(color(SELECTION_BAR))
            .h(u(52.))
            .px(u(16.))
            .flex()
            .items_center()
            .gap(u(12.))
            .child(icon(Icon::X, u(16.), color(TEXT_HINT)))
            .child(text_w(14., TEXT, WEIGHT_MEDIUM).child("3 selected"))
            .child(button("Move to", ButtonKind::Primary).key("m").medium())
            .child(button("Star", ButtonKind::Ghost).key("s").medium())
            .child(button("Archive", ButtonKind::Ghost).key("a").medium())
            .child(
                button("Move to trash", ButtonKind::Danger)
                    .key("d")
                    .medium(),
            ),
    )
    .child(table_row(
        RowKind::Cursor,
        "eecs482-p3-pager",
        "School",
        "7",
        "20 min ago",
        None,
    ))
    .child(table_row(
        RowKind::Plain,
        "quickshell-bar",
        "Desktop",
        "5",
        "12 min ago",
        None,
    ))
    .child(table_row(
        RowKind::Marked,
        "eecs482-p4-fs",
        "Unsorted",
        "2",
        "today 9:12",
        Some(true),
    ))
    .child(table_row(
        RowKind::Marked,
        "linalg-notes",
        "Unsorted",
        "1",
        "Nov 25",
        Some(true),
    ))
    .child(table_row(
        RowKind::Plain,
        "clerse",
        "Clerse",
        "16",
        "4 min ago",
        Some(false),
    ))
    .child(
        list_row(RowKind::Plain)
            .indent(1)
            .child(dot(DotState::Idle, 7.).into_any_element())
            .child(
                text(13., TEXT)
                    .child("Survive a daemon restart")
                    .into_any_element(),
            )
            .child(div().flex_1().into_any_element())
            .child(mono(12., TEXT_FAINT).child("1 h").into_any_element()),
    );
    let details = group("detail rows: thread state, decided requests", 660.)
        .child(thread_row(
            DotState::Waiting,
            "Permission timeouts",
            "waiting",
            ACCENT_TEXT,
        ))
        .child(thread_row(
            DotState::Running,
            "Per-tool timeouts",
            "writing",
            TEXT_FAINT,
        ))
        .child(thread_row(
            DotState::Idle,
            "Permission bridge",
            "3 h",
            TEXT_FAINT,
        ))
        .child(decided_row(
            true,
            "Allowed once",
            "cargo test -p clerse-daemon",
            "10:21",
        ))
        .child(decided_row(
            false,
            "Timed out, denied",
            "rm -rf target/debug",
            "9:47",
        ));

    let left = div()
        .flex()
        .flex_col()
        .gap(u(28.))
        .child(buttons)
        .child(chips)
        .child(segs);
    let mid = div()
        .flex()
        .flex_col()
        .gap(u(28.))
        .child(atoms)
        .child(sidebar);
    let right = div()
        .flex()
        .flex_col()
        .gap(u(28.))
        .child(table)
        .child(details);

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
                    .p(u(32.))
                    .flex()
                    .gap(u(40.))
                    .child(left)
                    .child(mid)
                    .child(right),
            )
            .child(
                div()
                    .w_full()
                    .px(u(32.))
                    .pb(u(4.))
                    .child(caption("status line")),
            )
            .child(status_line(
                "Home",
                "1 of 13",
                "Sorted by last active",
                &[
                    ("j", "move"),
                    ("↵", "open"),
                    ("space", "mark"),
                    ("i", "details"),
                    ("/", "filter"),
                ],
            )),
    )
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .font_family(ui_font())
            .bg(color(CANVAS))
            .child(if self.page == 0 {
                canvas_page().into_any_element()
            } else {
                menu_page().into_any_element()
            })
    }
}
