use super::*;
use crate::icons::{Icon, icon};
use crate::shapes::TabGeom;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::rc::Rc;

fn folded_pad_right(h: f32) -> f32 {
    f32::from(TabGeom::for_height(px(h)).slant_width(px(h))) + 0.62 * h - 7.
}

/// A minimised View: only its tab. Needs an id scope (`min-restore`, `min-close`).
pub fn minimised_view(
    lead: TabLead,
    title: &str,
    meta: &str,
    on_restore: ClickHandler,
    on_close: Option<ClickHandler>,
) -> Div {
    let tab_h = FOLD_TAB;
    let btn = |name: &'static str, i: Icon| {
        div()
            .id(name)
            .debug_selector(move || name.to_string())
            .flex_none()
            .cursor_pointer()
            .p(u(4.))
            .rounded(u(4.))
            .hover(|s| s.bg(color(ATTACH_OPEN)))
            .child(icon(i, u(14.), color(TEXT_HINT)))
    };
    div()
        .h(u(tab_h))
        .w_full()
        .flex()
        .items_center()
        .gap(u(2.))
        .child({
            let f = on_restore.clone();
            div()
                .id("min-tab")
                .group(TAB_GROUP)
                .cursor_pointer()
                .min_w_0()
                .overflow_hidden()
                .on_click(move |e, w, cx| f(e, w, cx))
                .child(
                    folder_tab(tab_h, false)
                        .viewer(true)
                        .pad_right(folded_pad_right(tab_h))
                        .pad_left(if matches!(lead, TabLead::Icon(_)) {
                            19.
                        } else {
                            17.
                        })
                        .gap(if matches!(lead, TabLead::Icon(_)) {
                            7.
                        } else {
                            9.
                        })
                        .children(tab_label(false, lead, title, Some(meta), None)),
                )
        })
        .child(btn("min-restore", Icon::Plus).on_click(move |e, w, cx| on_restore(e, w, cx)))
        .children(on_close.map(|f| btn("min-close", Icon::X).on_click(move |e, w, cx| f(e, w, cx))))
}

pub struct StackTab {
    pub lead: TabLead,
    pub title: SharedString,
    pub meta: Option<SharedString>,
    pub pill: Option<Pill>,
}

/// Tabs offset to the right and one step lower each; the last one is the front window, whose body
/// and controls show.
#[derive(IntoElement)]
pub struct TabStack {
    tabs: Vec<StackTab>,
    on_tab: Option<TabHandler>,
    on_min: Option<ClickHandler>,
    on_max: Option<ClickHandler>,
    children: Vec<AnyElement>,
}

type TabHandler = Rc<dyn Fn(usize, &ClickEvent, &mut Window, &mut App)>;

pub fn tab_stack(tabs: Vec<StackTab>) -> TabStack {
    TabStack {
        tabs,
        on_tab: None,
        on_min: None,
        on_max: None,
        children: vec![],
    }
}

impl TabStack {
    /// Tab `i`, back to front. Call inside an id scope.
    pub fn on_tab(
        mut self,
        f: impl Fn(usize, &ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tab = Some(Rc::new(f));
        self
    }
    pub fn on_controls(
        mut self,
        min: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        max: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_min = Some(Rc::new(min));
        self.on_max = Some(Rc::new(max));
        self
    }
}

impl ParentElement for TabStack {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for TabStack {
    fn render(mut self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let zoom = f32::from(window.rem_size()) / 16.;
        let (h, step, x_step, r) = (TAB_STACK, STACK_STEP, 140., 10.);
        let n = self.tabs.len();
        let front = n.saturating_sub(1);
        let mut root = div().relative().size_full();
        for (i, t) in std::mem::take(&mut self.tabs).into_iter().enumerate() {
            let x = x_step * i as f32;
            let top = step * i as f32;
            let pad_right =
                f32::from(TabGeom::for_height(px(h)).slant_width(px(h))) + 0.62 * h + 8.;
            let mut tab = folder_tab(h, false)
                .pad_left(if i == 0 { 14. } else { 26. })
                .pad_right(pad_right)
                .gap(11.);
            if i > 0 {
                tab = tab.two_sided();
            }
            let tab = tab.children(tab_label_at(
                false,
                TYPE_BODY,
                t.lead,
                &t.title,
                t.meta.as_ref().map(|m| m.as_ref()),
                t.pill,
            ));
            if i < front {
                root = root.child(
                    div()
                        .absolute()
                        .top(u(top + h))
                        .left_0()
                        .right_0()
                        .h(u(step + r))
                        .bg(color(WINDOW))
                        .border_1()
                        .border_color(color(WINDOW_HAIRLINE))
                        .rounded_tr(u(r))
                        .when(i > 0, |d| d.rounded_tl(u(r))),
                );
            } else {
                root = root.child(
                    window_body(WINDOW, zoom)
                        .absolute()
                        .top(u(top + h))
                        .left_0()
                        .right_0()
                        .rounded_tl(u(14.))
                        .child(
                            div()
                                .size_full()
                                .children(std::mem::take(&mut self.children)),
                        ),
                );
            }
            root = root.child(self.tab_at(i, div().absolute().top(u(top)).left(u(x)).child(tab)));
        }
        let id = (self.on_min.is_some() || self.on_max.is_some())
            .then(|| ElementId::from("stack-controls"));
        let act = |on: &Option<ClickHandler>| {
            let on = on.clone()?;
            Some(move |e: &ClickEvent, w: &mut Window, cx: &mut App| on(e, w, cx))
        };
        root.child(
            controls(
                None,
                h,
                HeadLook::of(false, false),
                &id,
                act(&self.on_min),
                act(&self.on_max),
                HeadButtons {
                    fold: true,
                    arrows: true,
                    folded: false,
                    tips: fold_expand_tips(false, false),
                },
            )
            .absolute()
            .top(u(step * front as f32))
            .right_0(),
        )
        .into_any_element()
    }
}

impl TabStack {
    fn tab_at(&self, i: usize, tab: Div) -> AnyElement {
        match &self.on_tab {
            Some(h) => {
                let h = h.clone();
                tab.id(("stack-tab", i))
                    .group(TAB_GROUP)
                    .cursor_pointer()
                    .on_click(move |e, w, cx| h(i, e, w, cx))
                    .into_any_element()
            }
            None => tab.into_any_element(),
        }
    }
}

/// Fill the parent; its last child should be [`section_fill`].
pub fn section(label: &str, count: Option<u32>) -> Div {
    let mut head = div()
        .flex()
        .items_center()
        .gap(u(8.))
        .h(u(17.))
        .mb(u(9.))
        .px(u(6.))
        .child(text(TYPE_LABEL, TEXT_SECONDARY).child(SharedString::from(label.to_string())));
    if let Some(n) = count {
        head = head.child(mono(TYPE_META, TEXT_FAINT).child(SharedString::from(n.to_string())));
    }
    div().flex().flex_col().child(head)
}

pub fn section_fill() -> Div {
    div()
        .flex_1()
        .rounded(u(16.))
        .bg(color_a(SECTION_FILL_A))
        .p(u(14.))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub label: SharedString,
    pub count: Option<u32>,
    pub detail: Option<SharedString>,
    pub dot: DotState,
    pub inset: f32,
    /// With its head, in design px.
    pub size: (f32, f32),
}

/// `id` tells it from its neighbours.
pub fn lane(id: impl Into<ElementId>, lane: Lane) -> gpui::Kept<Lane> {
    gpui::kept(id, px(lane.size.0), lane, |lane, _, _| {
        let head = div()
            .flex()
            .items_center()
            .gap(u(8.))
            .h(u(17.))
            .mb(u(9.))
            .pl(u(6. + lane.inset))
            .pr(u(6.))
            .children((lane.dot != DotState::None).then(|| dot(lane.dot)))
            .child(text(TYPE_LABEL + 0.5, TEXT_SECONDARY).child(lane.label.clone()))
            .children(
                (lane.count)
                    .map(|n| mono(TYPE_META, TEXT_FAINT).child(SharedString::from(n.to_string()))),
            )
            .children((lane.detail.clone()).map(|d| text(TYPE_META, TEXT_FAINT).child(d)));
        (div().w(u(lane.size.0)).h(u(lane.size.1)))
            .flex()
            .flex_col()
            .child(head)
            .child(section_fill())
            .into_any_element()
    })
}
