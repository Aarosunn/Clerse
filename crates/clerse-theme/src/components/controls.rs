//! Button, chip, segmented toggle.

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
};
use std::rc::Rc;

/// Look of a [`Button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// Menu "Open": raised grey fill with an outline.
    Primary,
    /// "Allow once": the lighter warm orange. Not the selection accent.
    Warm,
    /// "Always allow clippy", "New": filled but quiet.
    Secondary,
    /// No fill: "Canvas", "Reader", "Star".
    Ghost,
    /// Ghost with danger-coloured text: "Move to trash".
    Danger,
}

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Button {
    label: SharedString,
    kind: ButtonKind,
    key: Option<SharedString>,
    icon: Option<Icon>,
    large: bool,
    medium: bool,
    focused: bool,
    disabled: bool,
    muted: bool,
    on_click: Option<Handler>,
}

pub fn button(label: impl Into<SharedString>, kind: ButtonKind) -> Button {
    Button {
        label: label.into(),
        kind,
        key: None,
        icon: None,
        large: false,
        medium: false,
        focused: false,
        disabled: false,
        muted: false,
        on_click: None,
    }
}

impl Button {
    /// Keycap shown before the label.
    pub fn key(mut self, k: impl Into<SharedString>) -> Self {
        self.key = Some(k.into());
        self
    }
    pub fn icon(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self
    }
    /// 44 px tall, 14 px label ("New" in the sidebar).
    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }
    /// 34 px tall, 14 px label (the selection bar's buttons).
    pub fn medium(mut self) -> Self {
        self.medium = true;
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
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (fill, border, label_c) = match self.kind {
            ButtonKind::Primary => (Some(CONTROL_FILL), Some(KEYCAP_BORDER), TEXT),
            ButtonKind::Warm => (Some(PRIMARY_WARM), None, TEXT),
            ButtonKind::Secondary if self.large => (Some(RAISED_CARD), Some(CONTROL_BORDER), TEXT),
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
        let (h, radius, size, pad, gap) = if self.large {
            (44., 10., 14., 18., 10.)
        } else if self.medium {
            (34., 8., 14., 14., 9.)
        } else {
            (31., 8., 13., 12., 8.)
        };
        let mut key = self.key.map(kbd);
        if self.kind == ButtonKind::Warm {
            key = key.map(Kbd::on_warm);
        } else if self.disabled {
            key = key.map(Kbd::bare);
        }
        let mut b = text_w(size, label_c, WEIGHT_MEDIUM)
            .id(ElementId::Name(self.label.clone()))
            .h(u(h))
            .px(u(pad))
            .flex()
            .items_center()
            .gap(u(gap))
            .rounded(u(radius))
            .flex_none();
        if let Some(f) = fill {
            b = b.bg(color(f));
        }
        if self.focused {
            b = b.border_1().border_color(color(ACCENT_OUTLINE));
        } else if let Some(c) = border {
            b = b.border_1().border_color(color(c));
        }
        if let Some(i) = self.icon {
            b = b.child(icon(i, u(16.), color(label_c)));
        }
        if let Some(k) = key {
            b = b.child(k);
        }
        let b = b.child(self.label);
        match self.on_click {
            Some(h) => b
                .cursor_pointer()
                .on_click(move |e, w, cx| h(e, w, cx))
                .into_any_element(),
            None => b.into_any_element(),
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
    }
}

impl Chip {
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
        let mut b = text(13., c)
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
            b = b.child(dot(d, 10.));
        }
        if let Some(i) = self.icon {
            b = b.child(icon(i, u(14.), color(TEXT_SECONDARY)));
        }
        b = b.child(self.label);
        if let Some(n) = self.count {
            b = b.child(text(12., TEXT_FAINT).child(SharedString::from(n.to_string())));
        }
        if self.dropdown {
            b = b.child(icon(Icon::ChevronDown, u(13.), color(TEXT_HINT)));
        }
        b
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

/// Segmented toggle. `bordered` is the icon view switch (outlined container, 36 x 29 segments);
/// otherwise the filled track of Continue / Branch.
pub fn segmented(items: Vec<SegItem>, selected: usize, bordered: bool) -> Div {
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
        match item {
            SegItem::Text(t) => s
                .child(text(13., if on { TEXT } else { TEXT_HINT }).child(t))
                .into_any_element(),
            SegItem::Icon(ic) => s
                .child(icon(ic, u(16.), color(if on { TEXT } else { TEXT_HINT })))
                .into_any_element(),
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
    c.children(items.into_iter().enumerate().map(|(i, it)| seg(i, it)))
}

/// Search field: icon, placeholder, optional keycap at the right. `width` in design px.
pub fn search_field(placeholder: &str, key: Option<&str>, width: f32) -> Div {
    let mut f = div()
        .w(u(width))
        .h(u(42.))
        .px(u(14.))
        .flex()
        .items_center()
        .gap(u(12.))
        .rounded(u(10.))
        .bg(color(PILL))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .child(icon(Icon::Search, u(16.), color(TEXT_HINT)))
        .child(
            text(14., TEXT_HINT)
                .flex_1()
                .child(SharedString::from(placeholder.to_string())),
        );
    if let Some(k) = key {
        f = f.child(kbd(SharedString::from(k.to_string())));
    }
    f
}
