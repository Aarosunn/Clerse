//! The model picker over the composer's model name (UX page `.cpop.mpick`): one box, three columns
//! side by side. The accounts; the models of the account shown, a rule and Effort; the levels, dim
//! until the cursor is on Effort or in them.
//!
//! The box is as big for every account: a shorter list ends in blanks, and the models' column is as
//! wide as its widest model of any account. So nothing slides under the pointer. It only draws: the
//! rows, the cursor and what a click does are the caller's.

use super::popover::{backdrop, close_fade, panel_box, unroll};
use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::{
    AnyElement, App, Corner, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder,
};
use std::sync::Arc;

/// `.mrow`: 14 px text on a 1.5 line, 8 px above and below.
const ROW_H: f32 = 37.;
/// `.mcol` padding, each side.
const PAD: f32 = 6.;
/// `hr`: 1 px, 5 px above and below.
const RULE_H: f32 = 11.;
/// `.mcol`, `.macc`, `.mlev`: `min-width`.
const MODELS_W: f32 = 186.;
const SIDE_W: f32 = 150.;
/// The longest account name that shows whole (a name may have 40 letters).
const NAME_W: f32 = 180.;
/// A name with more letters may be cut, here or in the box's pill: the pointer on it shows it whole.
pub(super) const LONG_NAME: usize = 18;
/// The check and the chevron.
const MARK: f32 = 15.;
/// `.mrow { gap }`: between a row's name and its mark.
const MARK_GAP: f32 = 22.;
/// How far the box stands above the model name: 48 px above the text box's bottom edge
/// (`.cpop { bottom: 48px }`), clear of the send button.
const ABOVE: f32 = 10.;
/// `.mlev { opacity }`.
const DIM: f32 = 0.4;

/// A row of the picker: the account, the shown account's model or the level with this index, or the
/// row that leads into the levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickAt {
    Account(usize),
    Model(usize),
    Effort,
    Level(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PickerAccount {
    pub look: AgentLook,
    pub name: SharedString,
    pub models: Vec<SharedString>,
}

/// Everything the picker can show while it is open: moving in it changes only [`PickerView`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickerRows {
    pub accounts: Vec<PickerAccount>,
    /// The rows the models' column has room for: the most models any account had when the picker
    /// opened. A longer list scrolls, so the box keeps its size while it is open.
    pub model_rows: usize,
    /// The levels of the chat's own model, whichever account is shown.
    pub levels: Vec<SharedString>,
    /// The most levels any model had then.
    pub level_rows: usize,
    /// The chat's own account, model (of that account) and level: their rows have the check.
    pub account: Option<usize>,
    pub model: Option<usize>,
    pub level: Option<usize>,
    /// The chat's effort in words, beside `Effort`.
    pub effort: SharedString,
}

impl PickerRows {
    /// The height of its tallest column.
    fn inside(&self) -> f32 {
        let rows = |n: usize| n as f32 * ROW_H;
        let models = rows(self.model_rows + 1) + RULE_H;
        let sides = rows(self.accounts.len().max(self.level_rows));
        models.max(sides)
    }

    /// The box's height: that and the border.
    fn height(&self) -> f32 {
        self.inside() + 2. * PAD + 2.
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PickerView {
    pub rows: Arc<PickerRows>,
    /// The account whose models show.
    pub shown: usize,
    pub cursor: PickAt,
    /// The cursor went there by key: a column that scrolls brings its row into view.
    pub by_key: bool,
}

impl PickerView {
    /// The levels are lit: the cursor is on Effort or in them.
    fn levels_lit(&self) -> bool {
        matches!(self.cursor, PickAt::Effort | PickAt::Level(_))
    }

    /// The fill of row `at`: the cursor's, or fainter where the cursor's column hangs from (the
    /// account shown, Effort while the cursor is in the levels).
    fn fill(&self, at: PickAt) -> Option<u32> {
        let open = match at {
            PickAt::Account(i) => i == self.shown,
            PickAt::Effort => matches!(self.cursor, PickAt::Level(_)),
            _ => false,
        };
        (at == self.cursor)
            .then_some(CONTROL_FILL)
            .or(open.then_some(WINDOW_RAISED))
    }
}

/// `anchor` (the model name) with the picker over it while there is a `view`, and rolling up for a
/// moment after.
#[derive(IntoElement)]
pub struct ModelPicker {
    anchor: AnyElement,
    view: Option<PickerView>,
    on_hit: Option<HitHandler>,
}

pub fn model_picker(
    anchor: impl IntoElement,
    view: Option<PickerView>,
    on_hit: Option<HitHandler>,
) -> ModelPicker {
    ModelPicker {
        anchor: anchor.into_any_element(),
        view,
        on_hit,
    }
}

impl RenderOnce for ModelPicker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = ElementId::from("composer-model-menu");
        let open = self.view.is_some();
        let fade = close_fade(&id, open, window, cx);
        if !open && fade.is_none() {
            return self.anchor;
        }
        // What it showed last is what rolls up.
        let last = window.use_keyed_state("composer-model-last", cx, |_, _| None);
        let view = last.update(cx, |last: &mut Option<PickerView>, _| {
            if self.view.is_some() {
                *last = self.view;
            }
            last.clone()
        });
        let Some(view) = view else {
            return self.anchor;
        };
        let on = self.on_hit.filter(|_| open);
        let to = if view.levels_lit() { 1. } else { DIM };
        let light = motion::glide("composer-model-levels", to, motion::EFFORT_FADE, window, cx);
        let columns = [
            accounts(&view, &on),
            models(&view, &on),
            levels(&view, &on).opacity(light),
        ];
        let panel = panel_box(id, open)
            .debug_selector(|| "picker-panel".into())
            .children(columns);
        let panel = unroll(panel, view.rows.height(), fade);
        let backdrop = on.map(|f| backdrop(move |w, cx| f(ComposerHit::Dismiss, w, cx), window));
        let marker = div().absolute().left_0().top(u(-ABOVE)).child(
            deferred(
                anchored()
                    .anchor(Corner::BottomLeft)
                    .snap_to_window()
                    .child(panel),
            )
            .with_priority(2),
        );
        // No flex box: one measures a name that may shrink as if it had none, and the row then gives
        // it no room.
        (div().relative().min_w_0())
            .child(self.anchor)
            .children(backdrop)
            .child(marker)
            .into_any_element()
    }
}

fn column(min_w: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .min_w(u(min_w))
        .p(u(PAD))
}

fn blanks(shown: usize, of: usize) -> Option<Div> {
    (shown < of).then(|| div().flex_none().h(u((of - shown) as f32 * ROW_H)))
}

/// The `rows` of a column with room for `room` of them; more of them scroll.
fn listed(
    key: &'static str,
    rows: Vec<Stateful<Div>>,
    room: usize,
    cursor: Option<usize>,
) -> AnyElement {
    let list = div().flex().flex_col();
    if rows.len() <= room {
        return list.children(rows).into_any_element();
    }
    let list = (list.id(key).h(u(room as f32 * ROW_H)))
        .overflow_y_scroll()
        .children(rows);
    scroll_list((key, 1_usize), div().flex_none(), list)
        .in_view(cursor)
        .into_any_element()
}

fn accounts(view: &PickerView, on: &Option<HitHandler>) -> Div {
    let rows = view.rows.accounts.iter().enumerate().map(|(i, a)| {
        let name = div()
            .flex()
            .items_center()
            .gap(u(9.))
            .child(a.look.colour_icon())
            .child(
                label(a.name.clone())
                    .max_w(u(NAME_W))
                    .overflow_hidden()
                    .text_ellipsis(),
            );
        // The pointer lights an account but does not move the cursor: that would show its models.
        row(PickAt::Account(i), view, on)
            .when(a.name.chars().count() > LONG_NAME, |d| {
                d.tooltip(text_tip(a.name.clone()))
            })
            .hover(|s| s.bg(color(CONTROL_FILL)))
            .child(name)
            .children((view.rows.account == Some(i)).then(check))
    });
    column(SIDE_W)
        .border_r_1()
        .border_color(color(CONTROL_BORDER))
        .children(rows)
}

fn models(view: &PickerView, on: &Option<HitHandler>) -> Div {
    let all = &view.rows;
    let shown = all
        .accounts
        .get(view.shown)
        .map_or(&[][..], |a| a.models.as_slice());
    let own = all.model.filter(|_| all.account == Some(view.shown));
    let rows = shown.iter().enumerate().map(|(i, name)| {
        row(PickAt::Model(i), view, on)
            .child(label(name.clone()))
            .children((own == Some(i)).then(check))
    });
    let cursor = match view.cursor {
        PickAt::Model(i) if view.by_key => Some(i),
        _ => None,
    };
    let effort = row(PickAt::Effort, view, on)
        .child(label("Effort".into()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(4.))
                .child(text(TYPE_BODY, TEXT_HINT).child(all.effort.clone()))
                .child(icon(Icon::ChevronRight, u(MARK), color(TEXT_HINT))),
        );
    // Every account's models with a check, without height: they hold the column's width.
    let widths = (all.accounts.iter().flat_map(|a| &a.models)).map(|name| {
        div()
            .flex()
            .gap(u(MARK_GAP))
            .px(u(11.))
            .child(label(name.clone()))
            .child(div().flex_none().w(u(MARK)))
    });
    let rule = div()
        .h(u(RULE_H))
        .flex_none()
        .py(u(5.))
        .px(u(4.))
        .child(div().h(gpui::px(1.)).w_full().bg(color(CONTROL_BORDER)));
    column(MODELS_W)
        .child(listed(
            "picker-models",
            rows.collect(),
            all.model_rows,
            cursor,
        ))
        .children(blanks(shown.len(), all.model_rows))
        .child(rule)
        .child(effort)
        .child(div().flex_none().h_0().overflow_hidden().children(widths))
}

fn levels(view: &PickerView, on: &Option<HitHandler>) -> Div {
    let rows = view.rows.levels.iter().enumerate().map(|(i, name)| {
        row(PickAt::Level(i), view, on)
            .child(label(name.clone()))
            .children((view.rows.level == Some(i)).then(check))
    });
    let cursor = match view.cursor {
        PickAt::Level(i) if view.by_key => Some(i),
        _ => None,
    };
    let room = (view.rows.inside() / ROW_H) as usize;
    column(SIDE_W)
        .border_l_1()
        .border_color(color(CONTROL_BORDER))
        .child(listed("picker-levels", rows.collect(), room, cursor))
}

/// `.mrow`: its fill, and the click and the pointer told to `on`.
fn row(at: PickAt, view: &PickerView, on: &Option<HitHandler>) -> Stateful<Div> {
    let (part, i) = match at {
        PickAt::Account(i) => ("picker-account", i),
        PickAt::Model(i) => ("picker-model", i),
        PickAt::Effort => ("picker-effort", 0),
        PickAt::Level(i) => ("picker-level", i),
    };
    div()
        .id((part, i))
        .debug_selector(move || format!("{part}-{i}"))
        .h(u(ROW_H))
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .gap(u(MARK_GAP))
        .px(u(11.))
        .rounded(u(7.))
        .cursor_pointer()
        .when_some(view.fill(at), |d, fill| d.bg(color(fill)))
        .when_some(on.clone(), |d, f| {
            let hover = f.clone();
            d.on_click(move |_, w, cx| f(ComposerHit::Picker(at), w, cx))
                .on_hover(move |over, w, cx| {
                    if *over {
                        hover(ComposerHit::PickerHover(at), w, cx)
                    }
                })
        })
}

fn label(name: SharedString) -> Div {
    text(TYPE_BODY, TEXT).whitespace_nowrap().child(name)
}

fn check() -> impl IntoElement {
    icon(Icon::Check, u(MARK), color(ACCENT_TEXT))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> PickerRows {
        let account = |name: &'static str, n: usize| PickerAccount {
            look: AgentLook::Claude,
            name: name.into(),
            models: vec!["m".into(); n],
        };
        PickerRows {
            accounts: vec![account("a", 4), account("b", 2)],
            model_rows: 4,
            level_rows: 5,
            ..Default::default()
        }
    }

    #[test]
    fn the_box_is_as_tall_as_its_tallest_column() {
        let mut r = rows();
        // Four models, the rule and Effort beat five levels: 5 * 37 + 11, padding, border.
        assert_eq!(r.height(), 210.);
        r.level_rows = 6;
        assert_eq!(r.height(), 6. * 37. + 14.);
        r.accounts = vec![r.accounts[1].clone(); 8];
        assert_eq!(r.height(), 8. * 37. + 14.);
    }

    #[test]
    fn the_row_the_cursors_column_hangs_from_keeps_a_fainter_fill() {
        let at = |cursor| PickerView {
            rows: Arc::new(rows()),
            shown: 1,
            cursor,
            by_key: false,
        };
        let v = at(PickAt::Model(0));
        assert_eq!(v.fill(PickAt::Model(0)), Some(CONTROL_FILL));
        assert_eq!(v.fill(PickAt::Account(1)), Some(WINDOW_RAISED));
        assert_eq!(v.fill(PickAt::Account(0)), None);
        assert_eq!((v.fill(PickAt::Effort), v.levels_lit()), (None, false));
        let v = at(PickAt::Level(2));
        assert_eq!(v.fill(PickAt::Effort), Some(WINDOW_RAISED));
        assert!(v.levels_lit());
        assert_eq!(
            at(PickAt::Account(1)).fill(PickAt::Account(1)),
            Some(CONTROL_FILL)
        );
    }
}
