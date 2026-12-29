use super::*;
use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, FontWeight, GlobalElementId,
    InspectorElementId, InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement, Style, Styled, TextRun, Window, deferred,
    div, font, prelude::FluentBuilder, relative, size,
};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub struct SwitcherRow {
    pub group: Option<SharedString>,
    pub title: SharedString,
    pub branches: SharedString,
    pub status: SharedString,
    pub state: SectionState,
    pub current: bool,
}

type PickFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type DismissFn = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ChatSwitcher {
    rows: Vec<SwitcherRow>,
    cursor: Option<usize>,
    max_h: f32,
    on_pick: Option<PickFn>,
    on_dismiss: Option<DismissFn>,
}

pub fn chat_switcher(rows: Vec<SwitcherRow>, cursor: Option<usize>, max_h: f32) -> ChatSwitcher {
    ChatSwitcher {
        rows,
        cursor,
        max_h,
        on_pick: None,
        on_dismiss: None,
    }
}

impl ChatSwitcher {
    pub fn on_pick(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
    pub fn on_dismiss(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
}

fn group_title(says: SharedString) -> Div {
    text_w(11., TEXT_HINT, WEIGHT_MEDIUM)
        .flex_none()
        .line_height(relative(1.))
        .px(u(10.))
        .pb(u(5.))
        .child(says)
}

const ROW_PAD_X: f32 = 10.;
const ROW_PAD_Y: f32 = 8.;
const ROW_GAP: f32 = 10.;

fn title_weight(current: bool) -> FontWeight {
    match current {
        true => WEIGHT_MEDIUM,
        false => FontWeight::NORMAL,
    }
}

struct RowInSight {
    i: usize,
    shows: SwitcherRow,
    on: bool,
    on_pick: Option<PickFn>,
}

impl RowInSight {
    fn natural_width(&self, window: &Window) -> Pixels {
        let wide = |words: &SharedString, design_px: f32, weight: FontWeight| {
            if words.is_empty() {
                return Pixels::ZERO;
            }
            let run = TextRun {
                len: words.len(),
                font: gpui::Font {
                    weight,
                    ..font(ui_font())
                },
                color: Default::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let text_size = u(design_px).to_pixels(window.rem_size());
            let line = (window.text_system()).layout_line(words.clone(), text_size, &[run], None);
            line.width.ceil()
        };
        let r = &self.shows;
        let status_w = u(SWITCHER_STATUS_W).to_pixels(window.rem_size());
        let around = u(2. * ROW_PAD_X + SWITCHER_DOT + 3. * ROW_GAP).to_pixels(window.rem_size());
        let words = wide(&r.title, TYPE_BODY, title_weight(r.current))
            + wide(&r.branches, TYPE_META, WEIGHT_REGULAR)
            + wide(&r.status, TYPE_META, WEIGHT_REGULAR).max(status_w);
        (around + words).ceil()
    }

    fn draw(&self) -> Div {
        let (i, on, r) = (self.i, self.on, &self.shows);
        let ink = if r.current { TEXT } else { SWITCHER_INK };
        let row = div()
            .id(i)
            .debug_selector(move || match on {
                true => format!("switcher-row-{i}-on"),
                false => format!("switcher-row-{i}"),
            })
            .flex()
            .items_center()
            .gap(u(ROW_GAP))
            .px(u(ROW_PAD_X))
            .py(u(ROW_PAD_Y))
            .rounded(u(9.))
            .cursor_pointer()
            .when(on, |d| d.bg(color(SWITCHER_ROW_ON)))
            .hover(|s| s.bg(color(SWITCHER_ROW_ON)))
            .child(
                div()
                    .flex_none()
                    .size(u(SWITCHER_DOT))
                    .rounded_full()
                    .bg(color(r.state.dot())),
            )
            .child(
                text_w(TYPE_BODY, ink, title_weight(r.current))
                    .line_height(u(SWITCHER_LINE))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(r.title.clone()),
            )
            .child(
                text(TYPE_META, TEXT_HINT)
                    .flex_none()
                    .child(r.branches.clone()),
            )
            .child(
                text(TYPE_META, TEXT_HINT)
                    .flex_none()
                    .min_w(u(SWITCHER_STATUS_W))
                    .text_right()
                    .child(r.status.clone()),
            );
        let row = match self.on_pick.clone() {
            Some(f) => row.on_click(move |_, w, cx| f(i, w, cx)),
            None => row,
        };
        div().flex().flex_col().child(row)
    }
}

impl Element for RowInSight {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let natural = self.natural_width(window);
        let style = Style {
            flex_shrink: 0.,
            ..Style::default()
        };
        let layout = window.request_measured_layout(style, move |known, _, window, _| {
            let height = u(SWITCHER_LINE + 2. * ROW_PAD_Y).to_pixels(window.rem_size());
            size(known.width.unwrap_or(natural), height)
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let seen = window.content_mask().bounds.intersect(&bounds);
        if seen.is_empty() {
            return None;
        }
        let mut row = self.draw().w(bounds.size.width).into_any_element();
        row.layout_as_root(bounds.size.map(Into::into), window, cx);
        row.prepaint_at(bounds.origin, window, cx);
        Some(row)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        row: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(row) = row {
            row.paint(window, cx);
        }
    }
}

impl RenderOnce for ChatSwitcher {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let cursor = self.cursor;
        let in_view = cursor.or_else(|| self.rows.iter().position(|r| r.current));
        let on_pick = self.on_pick;
        let rows = self.rows.into_iter().enumerate().map(|(i, mut shows)| {
            let group = shows.group.take();
            let row = RowInSight {
                i,
                shows,
                on: Some(i) == cursor,
                on_pick: on_pick.clone(),
            };
            match group {
                Some(g) => div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .child(group_title(g).pt(u(12.)))
                    .child(row)
                    .into_any_element(),
                None => row.into_any_element(),
            }
        });
        let list = div()
            .id("switcher-list")
            .flex()
            .flex_col()
            .gap(u(1.))
            .min_h_0()
            .overflow_y_scroll()
            .children(rows);
        let panel = div()
            .id("chat-switcher")
            .debug_selector(|| "chat-switcher".to_string())
            .occlude()
            .min_w(u(SWITCHER_MIN_W))
            .max_h(u(self.max_h))
            .p(u(6.))
            .flex()
            .flex_col()
            .gap(u(1.))
            .rounded(u(14.))
            .bg(color(FRAME))
            .shadow(vec![gpui::BoxShadow {
                color: color_a(SWITCHER_SHADOW_A),
                offset: gpui::point(gpui::px(0.), gpui::px(10.)),
                blur_radius: gpui::px(30.),
                spread_radius: gpui::px(0.),
                inset: false,
            }])
            .child(group_title("CHATS".into()).pt(u(6.)))
            .child(scroll_list("switcher-thumb", div(), list).in_view(in_view));
        let backdrop = self
            .on_dismiss
            .map(|f| super::popover::backdrop(move |w, cx| f(w, cx), window));
        div()
            .children(backdrop)
            .child(deferred(panel).with_priority(2))
    }
}
