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

/// The numbers behind the gallery's context panel.
fn context_sample() -> ContextData {
    let row = |name: &str, tokens: &str, share: f32, color: u32, icon: Icon| CtxRow {
        name: name.into(),
        tokens: tokens.into(),
        share,
        color,
        icon,
        items: vec![],
    };
    let mut skills = row("Skills", "10k", 0.14, CTX_SKILLS, Icon::CtxSkills);
    skills.items = vec![
        ("artifact-design".into(), "3.4k".into()),
        ("caveman".into(), "1.8k".into()),
    ];
    let bar = |kind, frac| CtxBar { kind, frac };
    ContextData {
        model: "Opus 5.5".into(),
        used: "108k".into(),
        window: "1M".into(),
        age: "2 min ago".into(),
        verdict: "11% used".into(),
        warn: false,
        old: false,
        bar: vec![
            bar(CtxBarKind::Row(0), 0.073),
            bar(CtxBarKind::Row(1), 0.017),
            bar(CtxBarKind::Row(2), 0.01),
            bar(CtxBarKind::Free, 0.866),
            bar(CtxBarKind::Reserve, 0.033),
        ],
        rows: vec![
            row("Messages", "73.5k", 1., CTX_MSG, Icon::CtxMessages),
            row("System tools", "17.1k", 0.23, CTX_TOOLS, Icon::CtxTools),
            skills,
        ],
        dim: vec![
            CtxDim {
                name: "Free".into(),
                tokens: "859k".into(),
                swatch: CtxSwatch::Free,
            },
            CtxDim {
                name: "Reserved for auto-compact".into(),
                tokens: "33k".into(),
                swatch: CtxSwatch::Reserve,
            },
        ],
        note: None,
    }
}

pub(super) fn menu_page() -> impl IntoElement {
    let moving = spaced("moving: brand mark, turning chevron, list thumb", 420., 8.).child(
        row()
            .child(brand_mark(24., TEXT_SECONDARY, 1.))
            .child(turning_icon(
                "gallery-chevron",
                Icon::ChevronDown,
                13.,
                TEXT_HINT,
                0.,
                crate::motion::CHOICE_CHEVRON,
            ))
            .child(thin_scroll(
                "gallery-thumb",
                gpui::ScrollHandle::new(),
                div().w(u(120.)).h(u(40.)),
                div(),
            )),
    );
    let buttons = spaced(
        "buttons: primary, warm, secondary, ghost, danger; focus and disabled",
        420.,
        10.,
    )
    .child(
        row()
            .child(button("Open", ButtonKind::Primary).key("↵"))
            .child(button("Canvas", ButtonKind::Ghost).key("c")),
    )
    .child(
        row()
            .child(button("Allow once", ButtonKind::Warm).key("y"))
            .child(button("Always allow clippy", ButtonKind::Secondary).key("a"))
            .child(button("Deny", ButtonKind::Ghost).key("n").muted()),
    )
    .child(
        row()
            .child(button("Archive", ButtonKind::Ghost).key("d"))
            .child(button("Delete", ButtonKind::Danger).key("x")),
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
    let search = spaced("search field", 420., 10.).child(search_field_sized(
        "Search Recent",
        Some("/"),
        400.,
        TYPE_BODY,
    ));
    let atoms = spaced(
        "toggle, slider, dropdown, meter, badge, dots, keycaps",
        300.,
        10.,
    )
    .child(
        row()
            .gap(u(14.))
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
    .child(meter(0.06, None, "11.8k"))
    .child(meter(0.5, Some(0.2), "100k"))
    .child(meter(0.8, None, "160k"))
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
            .child(kbd("ctrl r")),
    );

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

    let agents = spaced(
        "agents: mark, coloured mark, limit bar at 55 and 100; the others' pill",
        420.,
        10.,
    )
    .children(AgentLook::ALL.map(|a| {
        row()
            .gap(u(14.))
            .child(crate::icon(a.icon(), u(14.), color(TEXT_SECONDARY)))
            .child(a.colour_icon())
            .children([55, 100].map(|p| usage_bar(a, p)))
    }))
    .child(row().child(agents_pill(vec![AgentLook::Codex, AgentLook::Antigravity])));
    let fields = group(
        "name fields the app types into: with the keys, idle, empty",
        420.,
    )
    .child(
        row()
            .gap(u(14.))
            .child(typed_name_field("Claude 2", "Name", true))
            .child(typed_name_field("Claude 2", "Name", false))
            .child(typed_name_field("", "Name", true)),
    );
    let left = div()
        .flex()
        .flex_col()
        .gap(u(26.))
        .child(buttons)
        .child(chips)
        .child(search)
        .child(agents)
        .child(fields);
    let panel = group("context panel: used rows, hatched reserve, free", 340.)
        .child(context_panel("gallery-context-panel", context_sample()));
    let mid = div()
        .flex()
        .flex_col()
        .gap(u(26.))
        .child(atoms)
        .child(panel);
    let right = div()
        .flex()
        .flex_col()
        .gap(u(12.))
        .child(page_title("Home"))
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
                    .child(right.child(moving)),
            ),
    )
}
