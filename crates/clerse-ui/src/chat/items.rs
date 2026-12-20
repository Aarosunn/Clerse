//! Item drawing shared by the canvas windows and the menu: tool lines, permission
//! previews, the full composer, turn times and dots.

use std::rc::Rc;

use clerse_theme::{
    components::{self as ui, ComposerHit, DotState, FullComposer},
    tokens::*,
};
use gpui::{AnyElement, App, IntoElement, MouseButton, SharedString, Window, div, prelude::*};

use super::live::TurnTime;
use super::slash::{SuggestBody, SuggestView};
use crate::app::ui_state::{ComposerView, Hit, Menu, Row};
use crate::canvas::scene::{Dot, Item, WinId};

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
    /// "also edited in X" on an edit row (M55): go to that window.
    Window(WinId),
    /// The plan card's "Pin to View" button: open or show the chat's Progress tab.
    PinPlan,
    /// The Retry button of a failed reply: `turn.resend` of its prompt (a new sibling turn).
    Retry,
}

/// The tooltips the UX page puts on a tool line's dash (`.tfold`), the chip a folded line leaves
/// (`.tunfold`) and a failed reply's Retry button.
pub const MINIMISE_TIP: &str = "Minimise to a wrench";
pub const UNFOLD_TIP: &str = "Show the full line";
pub const RETRY_TIP: &str = "Ask the same message again";
/// A finished turn's time (`.tdur`).
pub const TURN_TIME_TIP: &str = "How long this turn took";

pub type ToolHandler = Rc<dyn Fn(ToolClick, &mut Window, &mut App)>;

fn tool_mark(s: crate::canvas::scene::ToolState) -> ui::ToolMark {
    use crate::canvas::scene::ToolState as S;
    match s {
        S::Running => ui::ToolMark::Running,
        S::Waiting => ui::ToolMark::Waiting,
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
                .tooltip(ui::text_tip(MINIMISE_TIP))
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
    // The amber "also edited in X" on an edit row: a click goes to X, not to the row's own action.
    let also = |r: &crate::canvas::scene::ToolRow| -> Option<AnyElement> {
        let a = r.also.as_ref()?;
        let line = ui::also_edited_line(size, &format!("also edited in {}", a.name))
            .id(SharedString::from(format!("also-{key}-{}", r.index)))
            .debug_selector({
                let sel = format!("also-{key}-{}", r.index);
                move || sel.clone()
            });
        let Some(on) = on.clone() else {
            return Some(line.into_any_element());
        };
        let win = a.win;
        Some(
            line.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on(ToolClick::Window(win), w, cx)
                })
                .into_any_element(),
        )
    };
    let one = |r: &crate::canvas::scene::ToolRow, wrench: bool, n: usize| {
        let row = ui::tool_row_warned(
            size,
            wrench,
            [&r.verb, &r.target, &note(&r.stat, &r.time)],
            dash(format!("tool-min-{key}-{}", r.index), !r.state.busy()),
            tool_mark(r.state),
            n,
            also(r),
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
        Item::Tool(r) if r.verb == "You chose:" => ui::text(size, TEXT_SECONDARY)
            .child(SharedString::from(format!("{} {}", r.verb, r.target)))
            .into_any_element(),
        Item::Tool(r) => one(r, true, spin(r.index)),
        Item::ToolGroup(g) => {
            let mark = g.warn.as_ref().map(|tip| {
                ui::warn_mark(size)
                    .id(SharedString::from(format!("tools-warn-{key}")))
                    .debug_selector({
                        let sel = format!("tools-warn-{key}");
                        move || sel.clone()
                    })
                    .tooltip(ui::text_tip(tip.clone()))
                    .into_any_element()
            });
            let head = ui::tool_row_warned(
                size,
                true,
                [&g.lead, &g.rest, &note(&g.stat, &None)],
                dash(format!("tools-min-{key}"), !g.state.busy()),
                tool_mark(g.state),
                spin(usize::MAX),
                mark,
            );
            let head = line(
                head,
                format!("tools-{key}"),
                Some(ToolClick::Group(g.rows[0].index)),
            );
            // UX page `.trows { gap: 1px; padding-left: 23px }` at 13 px.
            let rows = g.open.then(|| {
                div()
                    .w_full()
                    .pl(u(23. * size / TOOL_ROW_TYPE))
                    .flex()
                    .flex_col()
                    .gap(u(1.))
                    .children(g.rows.iter().map(|r| one(r, false, spin(r.index))))
            });
            div().w_full().child(head).children(rows).into_any_element()
        }
        Item::Plan(steps) => {
            let done = steps
                .iter()
                .filter(|s| s.state == crate::canvas::scene::PlanState::Done)
                .count();
            let note = ui::plan_note(size, done, steps.len());
            div().flex().child(note).into_any_element()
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
        // "stopped · 12s", small and right-aligned like a turn's time (UX page `.tdur.stopped`).
        Item::Stopped(t) => ui::stopped_row(size, t.as_deref()).into_any_element(),
        Item::Failed(why) => {
            let retry = on.map(|on| {
                ui::failed_retry(size)
                    .id(SharedString::from(format!("retry-{key}")))
                    .debug_selector(|| "retry".to_string())
                    .tooltip(ui::text_tip(RETRY_TIP))
                    .on_click(move |_, w, cx| on(ToolClick::Retry, w, cx))
                    .into_any_element()
            });
            ui::failed_row(size, why).children(retry).into_any_element()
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
                .tooltip(ui::text_tip(UNFOLD_TIP))
                .on_click(move |_, w, cx| on(ToolClick::Restore, w, cx));
            div().flex().child(chip).into_any_element()
        }
        _ => div().into_any_element(),
    }
}

/// A line's runs with their colours: the theme's syntax colour for each kind, `plain` for text
/// that is no token (the code colour in a View, the card's text in a permission preview).
pub fn syntax_runs(runs: crate::viewer::highlight::Runs<'_>, plain: u32) -> Vec<ui::CodeRun> {
    use crate::viewer::highlight::Tok;
    runs.into_iter()
        .map(|(tok, text)| {
            let c = match tok {
                Tok::Plain => plain,
                Tok::Comment => SYN_COMMENT,
                Tok::Str => SYN_STRING,
                Tok::Attr => SYN_ATTR,
                Tok::Keyword => SYN_KEYWORD,
                Tok::Macro => SYN_MACRO,
                Tok::Type => SYN_TYPE,
                Tok::Number => SYN_NUMBER,
                Tok::Heading => SYN_HEADING,
                Tok::Prompt => SYN_PROMPT,
                Tok::Ok => SYN_OK,
            };
            ui::CodeRun {
                italic: tok == Tok::Comment,
                bold: tok == Tok::Heading,
                ..ui::CodeRun::new(text.to_string(), c)
            }
        })
        .collect()
}

/// The diff under an edit request's file path (canvas), in the colours of the file's language
/// (UX page `askEdit`: `highlight(line, lang)` by the path's extension, as the diff View does).
pub fn perm_preview(p: &crate::canvas::scene::PermissionCard) -> Option<AnyElement> {
    use crate::canvas::scene::{CodeLang, DiffKind as K};
    let lang = CodeLang::of_path(&p.command);
    (!p.preview.is_empty()).then(|| {
        let rows = p.preview.iter().map(|l| {
            let kind = match l.kind {
                K::Added => ui::DiffKind::Added,
                K::Removed => ui::DiffKind::Removed,
                K::Context => ui::DiffKind::Context,
                K::Gap => ui::DiffKind::Gap,
            };
            let mut line = ui::diff_line(l.number, l.text.clone(), kind);
            if kind != ui::DiffKind::Gap {
                let runs = crate::viewer::highlight::highlight(&l.text, lang);
                line.runs = syntax_runs(runs, PERM_CARD_TEXT);
            }
            line
        });
        ui::diff_preview(rows.collect(), p.preview_more).into_any_element()
    })
}

/// The key a click on option `o` of card `p` stands for: permission card decisions (`y`, `a`, `n`,
/// `d`, `r` for commands) and question card options (`1`..`9`, `n`).
pub(super) fn decision_key(
    p: &crate::canvas::scene::PermissionCard,
    o: &crate::canvas::scene::PermOption,
) -> Option<&'static str> {
    let decisions = p.options.iter().any(|o| o.key == "y");
    if decisions {
        ["y", "a", "n", "d", "r"].into_iter().find(|k| *k == o.key)
    } else {
        ["1", "2", "3", "4", "5", "6", "7", "8", "9", "n"]
            .into_iter()
            .find(|k| *k == o.key)
    }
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
    context: &clerse_theme::components::ContextData,
    composer_w: f32,
    on_hit: impl Fn(ComposerHit, &mut Window, &mut App) + 'static,
) -> ui::Composer {
    let on_hit = Rc::new(on_hit);
    let hit = on_hit.clone();
    let Some(v) = view else {
        return ui::Composer::full(slot, state).on_hit(move |h, w, cx| hit(h, w, cx));
    };
    state.model = v.model.clone().into();
    state.effort = v.effort.clone().unwrap_or_default().into();
    let mut c = ui::Composer::full(slot, state)
        .chips(v.chips.iter().map(|c| c.clone().into()).collect())
        .cue(v.cue.as_ref().map(|s| SharedString::from(s.clone())))
        .on_hit(move |h, w, cx| hit(h, w, cx));
    if let Some(s) = &v.suggest {
        let (list, at) = suggest_list(s, v.suggest_closing, composer_w, on_hit);
        c = c.suggest(list, at);
    }
    // The panel names the model the box shows (a pick changes it before the next turn).
    let mut context = context.clone();
    context.model = v.model.clone();
    c = c.context(context);
    match &v.menu {
        Some((m, rows, cursor)) => {
            c.menu(
                match m {
                    Menu::Model => ui::ComposerMenu::Model,
                    Menu::Attach => ui::ComposerMenu::Attach,
                    Menu::Context => ui::ComposerMenu::Context,
                },
                match m {
                    // The panel draws itself from the scene's numbers.
                    Menu::Context => vec![],
                    _ => rows.iter().map(popover_row).collect(),
                },
                *cursor,
            )
        }
        None => c,
    }
}

/// The `/` list for a composer box `composer_w` wide, and where it goes from the box's top
/// left; a picked row reports `ComposerHit::Suggest`.
fn suggest_list(
    s: &SuggestView,
    closing: bool,
    composer_w: f32,
    on_hit: ui::HitHandler,
) -> (AnyElement, gpui::Point<f32>) {
    let at_zero = gpui::Bounds::new(gpui::point(0., 0.), gpui::size(composer_w, 0.));
    let key = gpui::ElementId::NamedInteger(
        if closing {
            "composer-suggest-out"
        } else {
            "composer-suggest"
        }
        .into(),
        s.opened,
    );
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
            let list = ui::suggest_list(g, rows, *cursor, *scroll, closing, key, pick);
            (list, g.origin())
        }
        SuggestBody::Message(text) => {
            let g = ui::suggest_message_geom(at_zero, text);
            (
                ui::suggest_message(g, text.clone(), closing, key),
                g.origin(),
            )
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

/// Whether the pointer is on a finished turn's reply, as its time sees it: on it, just off it
/// (still fading out), or not for a while.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnHover {
    On,
    Leaving,
    Off,
}

/// A finished turn's time fading in as the pointer comes to its reply and out as it leaves
/// (page `.tdur { transition: opacity .3s }`).
pub const TURN_FADE_MS: u64 = 300;

/// The time's opacity at eased progress `e` of a fade: in when the pointer is on the reply, out
/// when it just left, never there at rest.
pub fn turn_time_opacity(hover: TurnHover, e: f32) -> f32 {
    match hover {
        TurnHover::On => e,
        TurnHover::Leaving => 1. - e,
        TurnHover::Off => 0.,
    }
}

/// The room a finished turn's time takes under its reply (UX page `.tdur`: `margin: -18px 0
/// -8px; padding: 8px 0` around an 11.5 px line in a column with 20 px gaps, so finished turns
/// stand 25 px further apart), and how far below the reply its text starts (10 px), in a big
/// window; a small one scales both with its type.
pub fn turn_time_room(big: bool) -> (f32, f32) {
    let k = if big {
        1.
    } else {
        TYPE_TOOL_LINE / TYPE_TURN_TIME
    };
    (TURN_TIME_ROOM * k, TURN_TIME_DROP * k)
}

/// How long a finished turn took, right-aligned in the room under its reply
/// ([`turn_time_room`], which the row keeps whether the time shows or not: nothing moves when it
/// appears). It shows for a few seconds after the turn ends, then only while the pointer is over
/// the reply, fading in and out; with motion off it is always shown.
pub fn turn_time(t: &TurnTime, big: bool, hover: TurnHover) -> AnyElement {
    use clerse_theme::motion;
    let size = if big { TYPE_TURN_TIME } else { TYPE_TOOL_LINE };
    let (room, drop) = turn_time_room(big);
    let label = div()
        .absolute()
        .right_0()
        .bottom(u(-room))
        .h(u(room))
        .pt(u(drop))
        .id(("turn-time", t.node as usize))
        .tooltip(ui::text_tip(TURN_TIME_TIP))
        .child(ui::mono(size, TEXT_HINT).child(SharedString::from(t.text.clone())));
    if motion::disabled() {
        return label.into_any_element();
    }
    if hover != TurnHover::Off {
        let id = gpui::ElementId::Name(
            format!(
                "turn-fade-{}-{}",
                t.node,
                if hover == TurnHover::On { "in" } else { "out" }
            )
            .into(),
        );
        return motion::animate_eased(
            label,
            id,
            motion::dur(TURN_FADE_MS),
            motion::ease_css,
            move |l, e| l.opacity(turn_time_opacity(hover, e)),
        );
    }
    let label = label.opacity(0.);
    // Only a turn that has just ended plays the linger; an older one (a window opened later, a
    // re-render) stays hidden until hovered.
    if crate::chat::live::unix_ms() - t.ended_ms < motion::LINGER_MS as i64 {
        motion::linger(label, ("turn-time", t.node as usize), |l, o| l.opacity(o))
    } else {
        label.into_any_element()
    }
}

#[cfg(test)]
mod turn_time_tests {
    use super::*;

    #[test]
    fn the_time_fades_in_on_hover_and_out_after_it_and_is_gone_at_rest() {
        assert_eq!(turn_time_opacity(TurnHover::On, 0.25), 0.25);
        assert_eq!(turn_time_opacity(TurnHover::Leaving, 0.25), 0.75);
        assert_eq!(turn_time_opacity(TurnHover::Off, 0.5), 0.);
        assert_eq!(TURN_FADE_MS, 300);
    }
}
