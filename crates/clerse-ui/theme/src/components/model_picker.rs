use super::popover::{backdrop, close_fade, panel_box, unroll};
use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::{
    Anchor, AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder,
};
use std::sync::Arc;

const ROW_H: f32 = 37.;
const PAD: f32 = 6.;
const RULE_H: f32 = 11.;
const MODELS_W: f32 = 186.;
const SIDE_W: f32 = 150.;
const NAME_W: f32 = 180.;
pub(super) const LONG_NAME: usize = 18;
const MARK: f32 = 15.;
const MARK_GAP: f32 = 22.;
const ABOVE: f32 = 10.;
const DIM: f32 = 0.4;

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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickerRows {
    pub accounts: Vec<PickerAccount>,
    pub model_rows: usize,
    pub levels: Vec<SharedString>,
    pub level_rows: usize,
    pub account: Option<usize>,
    pub model: Option<usize>,
    pub level: Option<usize>,
    pub effort: SharedString,
}

impl PickerRows {
    fn inside(&self) -> f32 {
        let rows = |n: usize| n as f32 * ROW_H;
        let models = rows(self.model_rows + 1) + RULE_H;
        let sides = rows(self.accounts.len().max(self.level_rows));
        models.max(sides)
    }

    fn height(&self) -> f32 {
        self.inside() + 2. * PAD + 2.
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PickerView {
    pub rows: Arc<PickerRows>,
    pub shown: usize,
    pub cursor: PickAt,
    pub by_key: bool,
}

impl PickerView {
    fn levels_lit(&self) -> bool {
        matches!(self.cursor, PickAt::Effort | PickAt::Level(_))
    }

    fn fill(&self, at: PickAt) -> Option<Grey> {
        let open = match at {
            PickAt::Account(i) => i == self.shown,
            PickAt::Effort => matches!(self.cursor, PickAt::Level(_)),
            _ => false,
        };
        (at == self.cursor)
            .then_some(CHAT_CONTROL)
            .or(open.then_some(RAISED_CARD_OPEN))
    }
}

#[derive(IntoElement)]
pub struct ModelPicker {
    anchor: AnyElement,
    view: Option<PickerView>,
    agent: AgentLook,
    on_hit: Option<HitHandler>,
}

pub fn model_picker(
    anchor: impl IntoElement,
    view: Option<PickerView>,
    agent: AgentLook,
    on_hit: Option<HitHandler>,
) -> ModelPicker {
    ModelPicker {
        anchor: anchor.into_any_element(),
        view,
        agent,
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
        let agent = self.agent;
        let on = self.on_hit.filter(|_| open);
        let to = if view.levels_lit() { 1. } else { DIM };
        let light = motion::glide("composer-model-levels", to, motion::EFFORT_FADE, window, cx);
        let columns = [
            accounts(&view, agent, &on),
            models(&view, agent, &on),
            levels(&view, agent, &on).opacity(light),
        ];
        let panel = panel_box(id, open, agent)
            .debug_selector(|| "picker-panel".into())
            .children(columns);
        let panel = unroll(panel, view.rows.height(), fade);
        let backdrop = on.map(|f| backdrop(move |w, cx| f(ComposerHit::Dismiss, w, cx), window));
        let marker = div().absolute().left_0().top(u(-ABOVE)).child(
            deferred(
                anchored()
                    .anchor(Anchor::BottomLeft)
                    .snap_to_window()
                    .child(panel),
            )
            .with_priority(2),
        );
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

fn accounts(view: &PickerView, agent: AgentLook, on: &Option<HitHandler>) -> Div {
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
        row(PickAt::Account(i), view, agent, on)
            .when(a.name.chars().count() > LONG_NAME, |d| {
                d.tooltip(text_tip(a.name.clone()))
            })
            .hover(move |s| s.bg(color(agent.grey(CHAT_CONTROL))))
            .child(name)
            .children((view.rows.account == Some(i)).then(check))
    });
    column(SIDE_W)
        .border_r_1()
        .border_color(color(agent.grey(MENU_LINE)))
        .children(rows)
}

fn models(view: &PickerView, agent: AgentLook, on: &Option<HitHandler>) -> Div {
    let all = &view.rows;
    let shown = all
        .accounts
        .get(view.shown)
        .map_or(&[][..], |a| a.models.as_slice());
    let own = all.model.filter(|_| all.account == Some(view.shown));
    let rows = shown.iter().enumerate().map(|(i, name)| {
        row(PickAt::Model(i), view, agent, on)
            .child(label(name.clone()))
            .children((own == Some(i)).then(check))
    });
    let cursor = match view.cursor {
        PickAt::Model(i) if view.by_key => Some(i),
        _ => None,
    };
    let effort = row(PickAt::Effort, view, agent, on)
        .child(label("Effort".into()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(4.))
                .child(text(TYPE_BODY, TEXT_HINT).child(all.effort.clone()))
                .child(icon(Icon::ChevronRight, u(MARK), color(TEXT_HINT))),
        );
    let widths = (all.accounts.iter().flat_map(|a| &a.models)).map(|name| {
        div()
            .flex()
            .gap(u(MARK_GAP))
            .px(u(11.))
            .child(label(name.clone()))
            .child(div().flex_none().w(u(MARK)))
    });
    let rule = div().h(u(RULE_H)).flex_none().py(u(5.)).px(u(4.)).child(
        (div()
            .h(gpui::px(1.))
            .w_full()
            .bg(color(agent.grey(MENU_LINE))))
        .debug_selector(|| "picker-rule".into()),
    );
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

fn levels(view: &PickerView, agent: AgentLook, on: &Option<HitHandler>) -> Div {
    let rows = view.rows.levels.iter().enumerate().map(|(i, name)| {
        row(PickAt::Level(i), view, agent, on)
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
        .border_color(color(agent.grey(MENU_LINE)))
        .child(listed("picker-levels", rows.collect(), room, cursor))
}

fn row(at: PickAt, view: &PickerView, agent: AgentLook, on: &Option<HitHandler>) -> Stateful<Div> {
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
        .when_some(view.fill(at), |d, fill| d.bg(color(agent.grey(fill))))
        .when_some(on.clone(), |d, f| {
            let hover = f.clone();
            d.on_click(move |_, w, cx| f(ComposerHit::Picker(at), w, cx))
                .on_hover(move |over, w, cx| {
                    if *over {
                        hover(ComposerHit::PickerHover(at), w, cx);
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
        assert_eq!(v.fill(PickAt::Model(0)), Some(CHAT_CONTROL));
        assert_eq!(v.fill(PickAt::Account(1)), Some(RAISED_CARD_OPEN));
        assert_eq!(v.fill(PickAt::Account(0)), None);
        assert_eq!((v.fill(PickAt::Effort), v.levels_lit()), (None, false));
        let v = at(PickAt::Level(2));
        assert_eq!(v.fill(PickAt::Effort), Some(RAISED_CARD_OPEN));
        assert!(v.levels_lit());
        assert_eq!(
            at(PickAt::Account(1)).fill(PickAt::Account(1)),
            Some(CHAT_CONTROL)
        );
    }
}
