//! Button, chip, segmented toggle.

use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Transformation, Window, div,
    radians,
};
use std::rc::Rc;

/// An icon that turns to `angle` radians when that changes (a CSS `transition: transform`);
/// first drawn, it is just there.
#[derive(IntoElement)]
pub struct TurningIcon {
    id: ElementId,
    icon: Icon,
    size: f32,
    color: u32,
    angle: f32,
    ms: u64,
    ease: fn(f32) -> f32,
}

pub fn turning_icon(
    id: impl Into<ElementId>,
    icon: Icon,
    size: f32,
    color: u32,
    angle: f32,
    ms: u64,
    ease: fn(f32) -> f32,
) -> TurningIcon {
    TurningIcon {
        id: id.into(),
        icon,
        size,
        color,
        angle,
        ms,
        ease,
    }
}

impl RenderOnce for TurningIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let angle = crate::motion::tween(self.id, self.angle, self.ms, self.ease, window, cx);
        icon(self.icon, u(self.size), color(self.color))
            .with_transformation(Transformation::rotate(radians(angle)))
    }
}

/// How much of a pressed button shows (`brightness(.88)` on the dark surface).
const PRESSED_OPACITY: f32 = 0.88;

/// Look of a [`Button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// Raised fill and outline: the focused action of a bar ("Move to").
    Raised,
    /// Menu "Open": raised grey fill with an outline.
    Primary,
    /// "Allow once": the lighter warm orange. Not the selection accent.
    Warm,
    /// "Always allow clippy", "New": filled but quiet.
    Secondary,
    /// No fill: "Canvas", "Archive".
    Ghost,
    /// Ghost with danger-coloured text: "Delete".
    Danger,
}

/// Size of a [`Button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSize {
    /// 32 px tall, 12.7 px label.
    Default,
    /// "New": 117 px wide, 44 tall, 14 px label, content from the left.
    Large,
}

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Button {
    label: SharedString,
    kind: ButtonKind,
    key: Option<SharedString>,
    icon: Option<Icon>,
    icon_size: f32,
    size: ButtonSize,
    focused: bool,
    disabled: bool,
    muted: bool,
    hover: bool,
    on_click: Option<(ElementId, Handler)>,
}

pub fn button(label: impl Into<SharedString>, kind: ButtonKind) -> Button {
    Button {
        label: label.into(),
        kind,
        key: None,
        icon: None,
        icon_size: 16.,
        size: ButtonSize::Default,
        focused: false,
        disabled: false,
        muted: false,
        hover: false,
        on_click: None,
    }
}

impl Button {
    /// Hover feedback without a click action (a button the mouse does not run, e.g. a decision
    /// button: the keys answer). A clickable button (`on_click`) always has it.
    pub fn hover_only(mut self) -> Self {
        self.hover = true;
        self
    }
    /// Keycap shown before the label.
    pub fn key(mut self, k: impl Into<SharedString>) -> Self {
        self.key = Some(k.into());
        self
    }
    pub fn icon(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self
    }
    /// The icon's side in design px (16 unless set; the Hub's `.cm-btn` icons are 14).
    pub fn icon_size(mut self, px: f32) -> Self {
        self.icon_size = px;
        self
    }
    pub fn size(mut self, s: ButtonSize) -> Self {
        self.size = s;
        self
    }
    /// Keyboard focus: the strong accent outline.
    pub fn focused(mut self, f: bool) -> Self {
        self.focused = f;
        self
    }
    pub fn disabled(mut self, d: bool) -> Self {
        self.disabled = d;
        self
    }
    /// Hint-grey label (the quiet "Deny").
    pub fn muted(mut self) -> Self {
        self.muted = true;
        self
    }
    /// Click handler. `id` must be unique among siblings; it is the element id (never the label).
    pub fn on_click(
        mut self,
        id: impl Into<ElementId>,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some((id.into(), Rc::new(f)));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (fill, border, label_c) = match self.kind {
            ButtonKind::Primary => (Some(CONTROL_FILL), Some(KEYCAP_BORDER), TEXT),
            ButtonKind::Raised => (Some(RAISED_BUTTON_FILL), Some(RAISED_BUTTON_BORDER), TEXT),
            ButtonKind::Warm => (Some(PRIMARY_WARM), None, TEXT),
            ButtonKind::Secondary if self.size == ButtonSize::Large => {
                (Some(RAISED_CARD), Some(CONTROL_BORDER), TEXT)
            }
            ButtonKind::Secondary => (Some(CONTROL_FILL), Some(KEYCAP_BORDER), TEXT),
            ButtonKind::Ghost => (None, None, TEXT_SECONDARY),
            ButtonKind::Danger => (None, None, DANGER),
        };
        let label_c = if self.disabled {
            TEXT_FAINT
        } else if self.muted {
            TEXT_HINT
        } else {
            label_c
        };
        let large = self.size == ButtonSize::Large;
        let (h, radius, size, pad, gap) = if large {
            (44., 10., TYPE_CONTROL_LARGE, 19., 10.)
        } else {
            (32., 8., TYPE_CONTROL, 12., 8.)
        };
        let mut key = self.key.map(kbd);
        if self.kind == ButtonKind::Warm {
            key = key.map(Kbd::on_warm);
        } else if self.disabled {
            key = key.map(Kbd::bare);
        }
        let mut b = text_w(size, label_c, WEIGHT_MEDIUM)
            .h(u(h))
            .px(u(pad))
            .flex()
            .items_center()
            .gap(u(gap))
            .rounded(u(radius))
            .flex_none();
        if large {
            b = b.w(u(117.)).justify_start();
        }
        if let Some(f) = fill {
            b = b.bg(color(f));
        }
        if self.focused {
            b = b.border_1().border_color(color(ACCENT_OUTLINE));
        } else if let Some(c) = border {
            b = b.border_1().border_color(color(c));
        }
        if let Some(i) = self.icon {
            b = b.child(icon(i, u(self.icon_size), color(label_c)));
        }
        if let Some(k) = key {
            b = b.child(k);
        }
        let hid = SharedString::from(format!("hover-{}", self.label));
        let b = b.child(self.label);
        // One step lighter on hover, from existing tokens; no glow, no second solid accent.
        let hover_fill = match self.kind {
            ButtonKind::Primary | ButtonKind::Secondary => TAG_FILL,
            ButtonKind::Raised => ATTACH_OPEN,
            ButtonKind::Warm => ACCENT_OUTLINE,
            ButtonKind::Ghost | ButtonKind::Danger => PILL,
        };
        let hoverable = (self.hover || self.on_click.is_some()) && !self.disabled;
        match self.on_click {
            Some((id, h)) if !self.disabled => b
                .id(id)
                .cursor_pointer()
                .hover(|s| s.bg(color(hover_fill)))
                // `.cm-btn:active`: dimmer (the dark behind shows through) and half a px down.
                .active(|s| s.opacity(PRESSED_OPACITY).top(u(0.5)))
                .relative()
                .on_click(move |e, w, cx| h(e, w, cx))
                .into_any_element(),
            _ if hoverable => b
                .id(hid)
                .hover(|s| s.bg(color(hover_fill)))
                .into_any_element(),
            _ => b.into_any_element(),
        }
    }
}

/// Filter/status chip: plain, with a count, with a leading dot or icon, or a dropdown.
#[derive(IntoElement)]
pub struct Chip {
    label: SharedString,
    count: Option<u32>,
    dot: Option<DotState>,
    icon: Option<Icon>,
    dropdown: bool,
    selected: bool,
    tall: bool,
    on_click: Option<(ElementId, Handler)>,
}

pub fn chip(label: impl Into<SharedString>) -> Chip {
    Chip {
        label: label.into(),
        count: None,
        dot: None,
        icon: None,
        dropdown: false,
        selected: false,
        tall: false,
        on_click: None,
    }
}

impl Chip {
    /// Click handler (a filter dropdown): pointer cursor and a lighter fill on hover.
    pub fn on_click(
        mut self,
        id: impl Into<ElementId>,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some((id.into(), Rc::new(f)));
        self
    }
    pub fn count(mut self, n: u32) -> Self {
        self.count = Some(n);
        self
    }
    pub fn dot(mut self, d: DotState) -> Self {
        self.dot = Some(d);
        self
    }
    pub fn icon(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self
    }
    /// Trailing chevron: this chip opens a menu.
    pub fn dropdown(mut self) -> Self {
        self.dropdown = true;
        self
    }
    pub fn selected(mut self, s: bool) -> Self {
        self.selected = s;
        self
    }
    /// 36 px tall (the "4 live" chip in the top bar).
    pub fn tall(mut self) -> Self {
        self.tall = true;
        self
    }
}

impl RenderOnce for Chip {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (c, border) = if self.selected {
            (TEXT, KEYCAP_BORDER)
        } else {
            (TEXT_SECONDARY, CONTROL_BORDER)
        };
        let mut b = text(TYPE_LABEL, c)
            .h(u(if self.tall { 36. } else { 32. }))
            .px(u(13.))
            .flex()
            .items_center()
            .gap(u(7.))
            .rounded(u(if self.tall { 10. } else { 9. }))
            .border_1()
            .border_color(color(border))
            .flex_none();
        if self.selected {
            b = b.bg(color(PILL));
        }
        if let Some(d) = self.dot {
            b = b.child(dot_sized(d, 6.));
        }
        if let Some(i) = self.icon {
            b = b.child(icon(i, u(14.), color(TEXT_SECONDARY)));
        }
        b = b.child(self.label);
        if let Some(n) = self.count {
            b = b.child(mono(TYPE_META, TEXT_HINT).child(SharedString::from(n.to_string())));
        }
        if self.dropdown {
            b = b.child(icon(Icon::ChevronDown, u(13.), color(TEXT_HINT)));
        }
        match self.on_click {
            Some((id, h)) => {
                let fill = if self.selected { CONTROL_FILL } else { PILL };
                b.id(id)
                    .cursor_pointer()
                    .hover(|s| s.bg(color(fill)))
                    .on_click(move |e, w, cx| h(e, w, cx))
                    .into_any_element()
            }
            None => b.into_any_element(),
        }
    }
}

/// One segment of a [`segmented`] toggle.
pub enum SegItem {
    Text(SharedString),
    Icon(Icon),
}

pub fn seg_text(s: impl Into<SharedString>) -> SegItem {
    SegItem::Text(s.into())
}

type SelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Segmented toggle. `bordered` is the icon view switch (outlined container, 36 x 29 segments);
/// otherwise a filled track of text labels. Optional click handler: give an id (segments
/// get `(id, index)` element ids) and `f(index)`.
#[derive(IntoElement)]
pub struct Segmented {
    items: Vec<SegItem>,
    selected: usize,
    bordered: bool,
    on_select: Option<(SharedString, SelectHandler)>,
}

pub fn segmented(items: Vec<SegItem>, selected: usize, bordered: bool) -> Segmented {
    Segmented {
        items,
        selected,
        bordered,
        on_select: None,
    }
}

impl Segmented {
    pub fn on_select(
        mut self,
        id: impl Into<SharedString>,
        f: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some((id.into(), Rc::new(f)));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (selected, bordered, handler) = (self.selected, self.bordered, self.on_select);
        let seg = |i: usize, item: SegItem| -> AnyElement {
            let on = i == selected;
            let s = div()
                .flex()
                .items_center()
                .justify_center()
                .flex_none()
                .rounded(u(7.));
            let s = if bordered {
                s.w(u(36.)).h(u(29.))
            } else {
                s.h(u(24.)).px(u(9.25))
            };
            let s = if on {
                s.bg(color(if bordered {
                    CONTROL_FILL
                } else {
                    SEGMENT_SELECTED
                }))
            } else {
                s
            };
            let s = match item {
                SegItem::Text(t) => {
                    s.child(text(TYPE_SEGMENT, if on { TEXT } else { TEXT_HINT }).child(t))
                }
                SegItem::Icon(ic) => {
                    s.child(icon(ic, u(16.), color(if on { TEXT } else { TEXT_HINT })))
                }
            };
            match &handler {
                Some((id, f)) => {
                    let f = f.clone();
                    s.id(ElementId::NamedInteger(id.clone(), i as u64))
                        .cursor_pointer()
                        .when(!on, |s| s.hover(|s| s.bg(color(PILL))))
                        .on_click(move |_, w, cx| f(i, w, cx))
                        .into_any_element()
                }
                None => s.into_any_element(),
            }
        };
        let c = div()
            .flex()
            .items_center()
            .flex_none()
            .p(u(if bordered { 3. } else { 2. }))
            .gap(u(if bordered { 3. } else { 0. }))
            .rounded(u(if bordered { 10. } else { 9. }));
        let c = if bordered {
            c.border_1().border_color(color(CONTROL_BORDER))
        } else {
            c.bg(color(SEGMENT_TRACK))
        };
        c.children(self.items.into_iter().enumerate().map(|(i, it)| seg(i, it)))
    }
}

/// Search field: icon, placeholder, optional keycap at the right. `width` in design px.
pub fn search_field(placeholder: &str, key: Option<&str>, width: f32) -> Div {
    search_field_sized(placeholder, key, width, TYPE_BODY)
}

/// [`search_field`] with the placeholder at `size` px (the Hub's top bar: 13.5).
pub fn search_field_sized(placeholder: &str, key: Option<&str>, width: f32, size: f32) -> Div {
    let mut f = div()
        .w(u(width))
        .h(u(42.))
        .px(u(14.))
        .flex()
        .items_center()
        .gap(u(12.))
        .rounded(u(10.))
        .cursor_text()
        .bg(color(PILL))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .child(icon(Icon::Search, u(15.), color(TEXT_HINT)))
        .child(
            text(size, TEXT_HINT)
                .flex_1()
                .child(SharedString::from(placeholder.to_string())),
        );
    if let Some(k) = key {
        f = f.child(kbd(SharedString::from(k.to_string())));
    }
    f
}
