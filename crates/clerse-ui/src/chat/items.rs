//! Item drawing shared by the canvas windows and the menu: tool lines, permission
//! previews, the full composer, copy / edit buttons, turn times and dots.

use std::rc::Rc;

use clerse_theme::{
    Icon,
    components::{self as ui, ComposerHit, DotState, FullComposer},
    tokens::*,
};
use gpui::{
    AnyElement, App, ClickEvent, IntoElement, MouseButton, SharedString, Window, div, prelude::*,
};

use super::live::TurnTime;
use super::slash::{SuggestBody, SuggestView};
use crate::app::ui_state::{ComposerView, Hit, Menu, Row};
use crate::canvas::scene::{Dot, Item};

/// What a click on a tool line means.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolClick {
    /// A summary line: fold or unfold its rows (the index of its first tool use names it).
    Group(usize),
    /// A single line: open or close that tool's attachment window (index into the reply's tools).
    Open(usize),
    /// The dash on a finished line: fold every finished tool line of every chat (D5).
    Minimise,
    /// The chip that stands for a reply's folded lines: bring them all back.
    Restore,
    /// The plan card's Dismiss, or the quiet Progress note that stands for it.
    Plan,
    /// The plan card's "Pin to View" button: open or show the chat's Progress tab.
    PinPlan,
    /// The Retry button of a failed reply: `turn.resend` of its prompt (a new sibling turn).
    Retry,
}

pub type ToolHandler = Rc<dyn Fn(ToolClick, &mut Window, &mut App)>;

fn tool_mark(s: crate::canvas::scene::ToolState) -> ui::ToolMark {
    use crate::canvas::scene::ToolState as S;
    match s {
        S::Running => ui::ToolMark::Running,
        S::Waiting => ui::ToolMark::Stopped,
        S::Done => ui::ToolMark::Done,
        S::Failed => ui::ToolMark::Failed,
        S::Stopped => ui::ToolMark::Stopped,
    }
}

/// The tool lines of a thread item. `key` tells this item's
/// lines apart from the others'; `on` is the live click handler (none: lines are plain);
/// `can_open`: a single line may open its attachment window (canvas only).
pub fn tool_view(
    it: &Item,
    size: f32,
    key: &str,
    on: Option<ToolHandler>,
    can_open: bool,
) -> AnyElement {
    let note = |stat: &Option<String>, time: &Option<String>| {
        [stat.as_deref(), time.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("  ")
    };
    // The dash of a finished line. It acts on mouse down and stops there, so the line's own
    // click (open / unfold) does not also fire.
    let dash = |id: String, finished: bool| -> Option<AnyElement> {
        let on = on.clone().filter(|_| finished)?;
        Some(
            ui::tool_dash(size)
                .debug_selector({
                    let sel = id.clone();
                    move || sel.clone()
                })
                .id(SharedString::from(id))
                .cursor_pointer()
                .hover(|s| s.bg(color(WINDOW_RAISED)))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    on(ToolClick::Minimise, w, cx)
                })
                .into_any_element(),
        )
    };
    let line = |row: gpui::Div, id: String, click: Option<ToolClick>| -> AnyElement {
        let (Some(on), Some(click)) = (on.clone(), click) else {
            return row.into_any_element();
        };
        let sel = id.clone();
        row.debug_selector(move || sel.clone())
            .id(SharedString::from(id))
            .cursor_pointer()
            .hover(|s| s.bg(color(WINDOW_RAISED)))
            .on_click(move |_, w, cx| on(click, w, cx))
            .into_any_element()
    };
    let one = |r: &crate::canvas::scene::ToolRow, wrench: bool, n: usize| {
        let row = ui::tool_row(
            size,
            wrench,
            [&r.verb, &r.target, &note(&r.stat, &r.time)],
            dash(format!("tool-min-{key}-{}", r.index), !r.state.busy()),
            tool_mark(r.state),
            n,
        );
        line(
            row,
            format!("tool-{key}-{}", r.index),
            (r.opens && can_open).then_some(ToolClick::Open(r.index)),
        )
    };
    // A spinner's id: unique per line (`n` tells the lines of one item apart), whatever `key` is.
    let spin = |n: usize| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (key, n).hash(&mut h);
        h.finish() as usize
    };
    match it {
        Item::Tool(r) => one(r, true, spin(r.index)),
        Item::ToolGroup(g) => {
            let head = ui::tool_row(
                size,
                true,
                [&g.lead, &g.rest, &note(&g.stat, &None)],
                dash(format!("tools-min-{key}"), !g.state.busy()),
                tool_mark(g.state),
                spin(usize::MAX),
            );
            let head = line(
                head,
                format!("tools-{key}"),
                Some(ToolClick::Group(g.rows[0].index)),
            );
            let rows = g.open.then(|| {
                div()
                    .w_full()
                    .pl(u(size * 1.7))
                    .flex()
                    .flex_col()
                    .children(g.rows.iter().map(|r| one(r, false, spin(r.index))))
            });
            div().w_full().child(head).children(rows).into_any_element()
        }
        Item::Plan(steps) => {
            use crate::canvas::scene::PlanState as P;
            let rows = steps
                .iter()
                .map(|s| {
                    let mark = match s.state {
                        P::Todo => ui::PlanMark::Todo,
                        P::Doing => ui::PlanMark::Doing,
                        P::Done => ui::PlanMark::Done,
                    };
                    (s.text.clone(), mark)
                })
                .collect();
            let pin = on.clone().map(|on| {
                Rc::new(move |w: &mut Window, cx: &mut App| on(ToolClick::PinPlan, w, cx)) as _
            });
            let x = on.clone().map(|on| {
                Rc::new(move |w: &mut Window, cx: &mut App| on(ToolClick::Plan, w, cx)) as _
            });
            ui::plan_card_with(size, rows, spin(0), pin, x).into_any_element()
        }
        Item::PlanNote { done, total } => {
            let note = ui::plan_note(size, *done, *total);
            let Some(on) = on else {
                return div().flex().child(note).into_any_element();
            };
            let note = note
                .id(SharedString::from(format!("plan-note-{key}")))
                .debug_selector(|| "plan-note".to_string())
                .cursor_pointer()
                .hover(|s| s.bg(color(ATTACH_OPEN)))
                .on_click(move |_, w, cx| on(ToolClick::Plan, w, cx));
            div().flex().child(note).into_any_element()
        }
        Item::Stopped(t) => {
            ui::quiet_row(size, None, "stopped", t.as_deref().unwrap_or("")).into_any_element()
        }
        Item::Cleared { fresh } => ui::divider_row(
            size,
            if *fresh {
                "cleared \u{b7} next message starts a fresh session"
            } else {
                "cleared"
            },
        )
        .into_any_element(),
        Item::Description { text, by_agent } => {
            let by = if *by_agent { "  · by Claude" } else { "" };
            ui::quiet_row(size, None, "About", &format!("{text}{by}")).into_any_element()
        }
        Item::Failed(why) => {
            let row = ui::quiet_row(size, Some(Icon::X), "Failed", why);
            let Some(on) = on else {
                return row.into_any_element();
            };
            let retry = div()
                .id(SharedString::from(format!("retry-{key}")))
                .debug_selector(|| "retry".to_string())
                .flex_none()
                .flex()
                .items_center()
                .gap(u(size * 0.5))
                .px(u(size * 0.6))
                .py(u(size * 0.2))
                .rounded(u(5.))
                .cursor_pointer()
                .hover(|s| s.bg(color(WINDOW_RAISED)))
                .child(clerse_theme::icons::icon(
                    Icon::RotateCw,
                    u(size),
                    color(TEXT_HINT),
                ))
                .child(ui::mono(size, TEXT_SECONDARY).child("Retry"))
                .on_click(move |_, w, cx| on(ToolClick::Retry, w, cx));
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(u(size))
                .child(row.min_w_0())
                .child(retry)
                .into_any_element()
        }
        Item::ToolsFolded(n) => {
            let chip = ui::tool_folded(size, *n);
            // The chip alone takes the click (and the hover), not the whole row.
            let Some(on) = on else {
                return div().flex().child(chip).into_any_element();
            };
            let chip = chip
                .id(SharedString::from(format!("tools-folded-{key}")))
                .debug_selector({
                    let sel = format!("tools-folded-{key}");
                    move || sel.clone()
                })
                .cursor_pointer()
                .hover(|s| s.bg(color(ATTACH_OPEN)))
                .on_click(move |_, w, cx| on(ToolClick::Restore, w, cx));
            div().flex().child(chip).into_any_element()
        }
        _ => div().into_any_element(),
    }
}

/// The diff under an edit request's file path (canvas).
pub fn perm_preview(p: &crate::canvas::scene::PermissionCard) -> Option<AnyElement> {
    use crate::canvas::scene::DiffKind as K;
    (!p.preview.is_empty()).then(|| {
        let rows = p.preview.iter().map(|l| {
            let kind = match l.kind {
                K::Added => ui::DiffKind::Added,
                K::Removed => ui::DiffKind::Removed,
                K::Context => ui::DiffKind::Context,
            };
            ui::diff_line(l.number, l.text.clone(), kind)
        });
        ui::diff_preview(rows.collect(), p.preview_more).into_any_element()
    })
}

/// The key a click on option `o` of card `p` stands for. Only the four decisions of a
/// permission card (the one that offers `y`): a question card's options stay keys-only.
pub(super) fn decision_key(
    p: &crate::canvas::scene::PermissionCard,
    o: &crate::canvas::scene::PermOption,
) -> Option<&'static str> {
    let decisions = p.options.iter().any(|o| o.key == "y");
    ["y", "a", "n", "d"]
        .into_iter()
        .find(|k| decisions && *k == o.key)
}

/// The theme's composer click, minus sending, in `ui_state` terms.
pub fn hit(h: ComposerHit) -> Option<Hit> {
    Some(match h {
        ComposerHit::Send
        | ComposerHit::Stop
        | ComposerHit::QueueEdit
        | ComposerHit::QueueClear
        | ComposerHit::Chip(_)
        | ComposerHit::Suggest(_) => return None,
        ComposerHit::Attach => Hit::Attach,
        ComposerHit::Model => Hit::Model,
        ComposerHit::Context => Hit::Context,
        ComposerHit::Pick(i) => Hit::Pick(i),
        ComposerHit::Dismiss => Hit::Dismiss,
    })
}

/// The full composer with this thread's UI-only state (model label, the open
/// popover) and its clicks going to `on_hit`.
pub fn full_composer(
    slot: AnyElement,
    mut state: FullComposer,
    view: Option<&ComposerView>,
    context_rows: &[(String, String)],
    composer_w: f32,
    on_hit: impl Fn(ComposerHit, &mut Window, &mut App) + 'static,
) -> ui::Composer {
    let on_hit = Rc::new(on_hit);
    let hit = on_hit.clone();
    let Some(v) = view else {
        return ui::Composer::full(slot, state).on_hit(move |h, w, cx| hit(h, w, cx));
    };
    state.model = v.model.clone().into();
    let mut c = ui::Composer::full(slot, state)
        .chips(v.chips.iter().map(|c| c.clone().into()).collect())
        .on_hit(move |h, w, cx| hit(h, w, cx));
    if let Some(s) = &v.suggest {
        let (list, at) = suggest_list(s, composer_w, on_hit);
        c = c.suggest(list, at);
    }
    match &v.menu {
        Some((m, rows, cursor)) => c.menu(
            match m {
                Menu::Model => ui::ComposerMenu::Model,
                Menu::Attach => ui::ComposerMenu::Attach,
                Menu::Context => ui::ComposerMenu::Context,
            },
            match m {
                // Display-only rows from the scene: the header, then the categories.
                Menu::Context => context_rows
                    .iter()
                    .map(|(k, v)| ui::popover_row(k.clone()).right(v.clone()).disabled(true))
                    .collect(),
                _ => rows.iter().map(popover_row).collect(),
            },
            *cursor,
        ),
        None => c,
    }
}

/// The `/` list for a composer box `composer_w` wide, and where it goes from the box's top
/// left; a picked row reports `ComposerHit::Suggest`.
fn suggest_list(
    s: &SuggestView,
    composer_w: f32,
    on_hit: ui::HitHandler,
) -> (AnyElement, gpui::Point<f32>) {
    let at_zero = gpui::Bounds::new(gpui::point(0., 0.), gpui::size(composer_w, 0.));
    let key = gpui::ElementId::NamedInteger("composer-suggest".into(), s.opened);
    match &s.body {
        SuggestBody::Rows {
            rows,
            cursor,
            scroll,
        } => {
            let content_w = ui::suggest_content_w(rows);
            let g = ui::suggest_geom(
                at_zero,
                content_w,
                rows.len(),
                SUGGEST_ROW_H,
                SUGGEST_MAX_ROWS,
            );
            let pick: ui::PickHandler =
                Rc::new(move |i, w, cx| on_hit(ComposerHit::Suggest(i), w, cx));
            let list = ui::suggest_list(g, rows.clone(), *cursor, *scroll, false, key, pick);
            (list, g.origin())
        }
        SuggestBody::Message(text) => {
            let g = ui::suggest_message_geom(at_zero, text);
            (ui::suggest_message(g, text.clone(), false, key), g.origin())
        }
    }
}

fn popover_row(r: &Row) -> ui::PopoverRow {
    let mut p = ui::popover_row(r.label)
        .selected(r.selected)
        .disabled(r.disabled);
    if let Some(h) = r.hint {
        p = p.right(h);
    }
    p
}

pub fn dot_state(d: Dot) -> DotState {
    match d {
        Dot::None => DotState::None,
        Dot::Waiting => DotState::Waiting,
        Dot::Running => DotState::Running,
        Dot::Idle => DotState::Idle,
        Dot::Done => DotState::Done,
    }
}

/// Hover group of a message row: a finished turn's time shows again while the pointer is over
/// its reply. (gpui resolves a group name to the nearest enclosing row, so one name serves all.)
pub const TURN_GROUP: &str = "clerse-turn";

/// How long a finished turn took, right-aligned in the gap under its reply. It hangs below the
/// row (no layout height: nothing moves when it appears). It shows for a few seconds after the
/// turn ends, then only while the pointer is over the row (`TURN_GROUP`); with motion off it
/// is always shown.
pub fn turn_time(t: &TurnTime, big: bool) -> AnyElement {
    use clerse_theme::motion;
    let (size, drop) = if big {
        (TYPE_TURN_TIME, 16.)
    } else {
        (TYPE_TOOL_LINE, 12.)
    };
    let label = ui::mono(size, TEXT_HINT)
        .absolute()
        .right_0()
        .bottom(u(-drop))
        .child(SharedString::from(t.text.clone()));
    if motion::disabled() {
        return label.into_any_element();
    }
    let label = label.opacity(0.).group_hover(TURN_GROUP, |s| s.opacity(1.));
    // Only a turn that has just ended plays the linger; an older one (a window opened later, a
    // re-render) stays hidden until hovered.
    if crate::chat::live::unix_ms() - t.ended_ms < motion::LINGER_MS as i64 {
        motion::linger(label, ("turn-time", t.node as usize), |l, o| l.opacity(o))
    } else {
        label.into_any_element()
    }
}

/// Copy button of a message of the user's: at the right end of the gap under its bubble. It
/// has no layout height and is as tall as that gap (`h`), so it never reaches the next row
/// (whose mouse-down would take the click). Hidden until the pointer is over the message row
/// (`TURN_GROUP`) or over the button.
pub fn copy_button(
    h: f32,
    selector: String,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    message_button(Icon::Copy, "copy", 0., h, selector, on_click)
}

/// Edit button, left of the copy button (same hover rules): the sent message goes back into the
/// box to be sent again as a new sibling turn.
pub fn edit_button(
    h: f32,
    selector: String,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    message_button(Icon::Pencil, "edit", h + 6., h, selector, on_click)
}

fn message_button(
    glyph: Icon,
    id: &'static str,
    right: f32,
    h: f32,
    selector: String,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || selector)
        .absolute()
        .right(u(right))
        .top(gpui::relative(1.))
        .h(u(h))
        .w(u(h + 6.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(5.))
        .cursor_pointer()
        .opacity(0.)
        .group_hover(TURN_GROUP, |s| s.opacity(1.))
        .hover(|s| s.opacity(1.).bg(color(WINDOW_RAISED)))
        .child(clerse_theme::icons::icon(
            glyph,
            u(h - 4.),
            color(TEXT_HINT),
        ))
        .on_click(on_click)
        .into_any_element()
}
