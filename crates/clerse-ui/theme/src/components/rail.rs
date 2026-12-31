use super::*;
use crate::icons::{Icon, WORDMARK_PATH, icon};
use crate::mark::{MarkPose, mark};
use crate::motion::{self, Mix};
use crate::shapes;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, InteractiveElement, IntoElement, Live, ParentElement,
    RenderOnce, Stateful, StatefulInteractiveElement, Styled, Svg, Window, anchored, canvas,
    deferred, div, point, prelude::FluentBuilder, px, size, svg,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailAction {
    Home,
    New,
    Keys,
    Inbox,
    Clerse,
    Settings,
}

impl RailAction {
    pub const fn tip(self) -> &'static str {
        match self {
            RailAction::Home | RailAction::Clerse => "Clerse",
            RailAction::New => "Add",
            RailAction::Keys => "Keys (?)",
            RailAction::Inbox => "Waiting on you",
            RailAction::Settings => "Settings",
        }
    }
}

const LOGO_SIZE: f32 = 24.;
const LOGO_PRESSED: f32 = 0.84;
const LOGO_TURN_FROM: (f32, f32) = (-90., 0.8);

type RailHandler = Rc<dyn Fn(RailAction, &mut Window, &mut App)>;
type ChatHandler = Rc<dyn Fn(i64, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RailChat {
    pub id: i64,
    pub number: u8,
    pub here: bool,
    pub dot: DotState,
}

const TOP: f32 = 4.;
const BOTTOM: f32 = 8.;
const LOGO: f32 = 40.;
const WORD_H: f32 = 48.9;
const WORD_GAP: f32 = 17.;
const GROUP_PAD: f32 = 4.;
const GROUP_GAP: f32 = 2.;
const CHATS_GAP: f32 = 8.;
const OFFLINE_H: f32 = 14.;
const LEAST_GAP: f32 = 6.;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sizes {
    button: f32,
    dot_top: f32,
    dot_right: f32,
}

const TALL: Sizes = Sizes {
    button: 40.,
    dot_top: 6.,
    dot_right: 6.,
};
const LOW: Sizes = Sizes {
    button: 34.,
    dot_top: 4.,
    dot_right: 3.,
};

fn sizes(height: f32, chats: usize) -> Sizes {
    let group = |n: usize| {
        let gaps = n.saturating_sub(1) as f32 * GROUP_GAP;
        n as f32 * TALL.button + gaps + 2. * GROUP_PAD
    };
    let numbers = if chats == 0 {
        0.
    } else {
        CHATS_GAP + group(chats)
    };
    let above = TOP + LOGO + WORD_GAP + WORD_H + WORD_GAP + group(1) + numbers;
    let below = OFFLINE_H + group(1) + TALL.button + group(2) + BOTTOM;
    if above + below + 4. * LEAST_GAP <= height {
        TALL
    } else {
        LOW
    }
}

#[derive(IntoElement)]
pub struct Rail {
    drawer: Option<AddDrawer>,
    inbox: Option<u32>,
    disconnected: bool,
    logo_turn: u64,
    on_action: Option<RailHandler>,
    chats: Vec<RailChat>,
    on_chat: Option<ChatHandler>,
}

pub fn rail(inbox: Option<u32>) -> Rail {
    Rail {
        drawer: None,
        inbox,
        disconnected: false,
        logo_turn: 0,
        on_action: None,
        chats: vec![],
        on_chat: None,
    }
}

impl Rail {
    pub fn logo_turn(mut self, n: u64) -> Self {
        self.logo_turn = n;
        self
    }

    pub fn disconnected(mut self, off: bool) -> Self {
        self.disconnected = off;
        self
    }
    pub fn on_action(mut self, f: impl Fn(RailAction, &mut Window, &mut App) + 'static) -> Self {
        self.on_action = Some(Rc::new(f));
        self
    }

    pub fn chats(mut self, chats: Vec<RailChat>) -> Self {
        self.chats = chats;
        self
    }

    pub fn on_chat(mut self, f: impl Fn(i64, &mut Window, &mut App) + 'static) -> Self {
        self.on_chat = Some(Rc::new(f));
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawerRow {
    pub label: &'static str,
    pub icon: Icon,
    pub disabled: bool,
}

impl DrawerRow {
    pub const fn new(label: &'static str, icon: Icon, disabled: bool) -> Self {
        Self {
            label,
            icon,
            disabled,
        }
    }
}

const DRAWER_RADIUS: f32 = 16.;

type DrawerPick = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type DrawerDismiss = Rc<dyn Fn(&mut Window, &mut App)>;

struct AddDrawer {
    rows: Vec<DrawerRow>,
    on: Option<(DrawerPick, DrawerDismiss)>,
}

impl Rail {
    pub fn add_drawer(
        mut self,
        rows: Vec<DrawerRow>,
        on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
        on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.drawer = Some(AddDrawer {
            rows,
            on: Some((Rc::new(on_pick), Rc::new(on_dismiss))),
        });
        self
    }

    pub fn add_drawer_leaving(mut self, rows: Vec<DrawerRow>) -> Self {
        self.drawer = Some(AddDrawer { rows, on: None });
        self
    }
}

fn drawer_element(d: AddDrawer, side: f32, window: &Window) -> AnyElement {
    let leaving = d.on.is_none();
    let (pick, dismiss) = match d.on {
        Some((p, x)) => (Some(p), Some(x)),
        None => (None, None),
    };
    let backdrop = dismiss.map(|f| super::popover::backdrop(move |w, cx| f(w, cx), window));
    let rows = d.rows.into_iter().enumerate().map(|(i, r)| {
        let group = gpui::SharedString::from(format!("add-row-group-{i}"));
        let live = !r.disabled;
        let row = div()
            .id(gpui::ElementId::Name(format!("add-row-{i}").into()))
            .debug_selector(move || format!("add-row-{i}"))
            .group(group.clone())
            .flex()
            .items_center()
            .gap(u(11.))
            .px(u(12.))
            .py(u(8.))
            .rounded(u(9.))
            .child({
                let glyph = icon(
                    r.icon,
                    u(16.),
                    color(if live { TEXT_PLACEHOLDER } else { TEXT_FAINT }),
                );
                if live {
                    glyph.group_hover(group.clone(), |s| s.text_color(color(TEXT)))
                } else {
                    glyph
                }
            })
            .child({
                let label = text(TYPE_BODY, if live { TEXT_SECONDARY } else { TEXT_FAINT })
                    .child(gpui::SharedString::from(r.label));
                if live {
                    label.group_hover(group, |s| s.text_color(color(TEXT)))
                } else {
                    label
                }
            });
        let Some(pick) = pick.clone().filter(|_| live) else {
            return row.into_any_element();
        };
        row.cursor_pointer()
            .hover(|s| s.bg(color(RAIL_BUTTON)))
            .on_click(move |_: &ClickEvent, w, cx| pick(i, w, cx))
            .into_any_element()
    });
    let panel = div()
        .id(if leaving {
            "add-drawer-out"
        } else {
            "add-drawer"
        })
        .debug_selector(move || {
            if leaving {
                "add-drawer-out"
            } else {
                "add-drawer"
            }
            .into()
        })
        .flex_none()
        .w(u(DRAWER_W))
        .flex()
        .flex_col()
        .gap(u(1.))
        .py(u(8.))
        .pl(u(4.))
        .pr(u(8.))
        .relative()
        .child(
            canvas(
                |_, _, _| {},
                |bounds, _, window, _| {
                    let k = f32::from(window.rem_size()) / 16.;
                    let (r, fl) = (px(DRAWER_RADIUS * k), px(DRAWER_RADIUS * k));
                    let panel = Bounds::new(
                        bounds.origin + point(px(0.), fl),
                        size(bounds.size.width, bounds.size.height - fl * 2.),
                    );
                    shapes::paint_rail_drawer(window, panel, r, fl, color_a(FRAME_A));
                },
            )
            .absolute()
            .top(u(-DRAWER_RADIUS))
            .bottom(u(-DRAWER_RADIUS))
            .left_0()
            .right_0(),
        )
        .children(rows);
    let panel = if leaving { panel } else { panel.occlude() };
    let clip = div()
        .flex_none()
        .overflow_hidden()
        .py(u(DRAWER_RADIUS))
        .child(panel);
    let clip = motion::play(
        clip,
        if leaving {
            "add-drawer-out-clip"
        } else {
            "add-drawer-clip"
        },
        if leaving {
            motion::DRAWER_OUT
        } else {
            motion::DRAWER_IN
        },
        move |el, t| {
            let open = if leaving { 1. - t } else { t };
            el.w(u(DRAWER_W * open))
        },
    );
    let marker = div()
        .absolute()
        .left(u((RAIL_WIDTH + side) / 2.))
        .top(u(-8. - DRAWER_RADIUS));
    div()
        .absolute()
        .inset_0()
        .children(backdrop)
        .child(
            marker.child(
                deferred(anchored().anchor(gpui::Anchor::TopLeft).child(clip)).with_priority(2),
            ),
        )
        .into_any_element()
}

const DRAWER_W: f32 = 168.;

fn rail_button(
    a: RailAction,
    side: f32,
    face: impl IntoElement,
    open: bool,
    on: &Option<RailHandler>,
) -> AnyElement {
    let b = rail_cell(a, side).flex_none().child(face);
    let b = if open {
        b.bg(color(RAIL_BUTTON))
    } else {
        b.hover(|s| s.bg(color(hover_fill(RAIL_GROUP))))
    };
    clickable(b, a, on)
}

fn cell(side: f32) -> Div {
    div()
        .size(u(side))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(10.))
}

fn rail_cell(a: RailAction, side: f32) -> Stateful<Div> {
    cell(side)
        .id(gpui::ElementId::Name(format!("rail-{a:?}").into()))
        .debug_selector(move || format!("rail-{a:?}"))
        .tooltip(text_tip(a.tip()))
}

const DIGIT: f32 = 15.;
const DIGIT_GROWS: f32 = 0.18;
const CHAT_DOT: f32 = 7.;
const CHAT_RING: f32 = 0.55;

fn chat_button(
    chat: RailChat,
    sizes: Sizes,
    on: &Option<ChatHandler>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let RailChat { id, number, .. } = chat;
    let key = id as usize;
    let hovered = window.use_keyed_state(("rail-chat-hovered", key), cx, |_, _| false);
    let to = if *hovered.read(cx) { 1. } else { 0. };
    let grown = motion::glide(("rail-digit", key), to, motion::RAIL_DIGIT, window, cx);
    let rest = if chat.here { TEXT } else { TEXT_SECONDARY };
    let digit = text_w(DIGIT * (1. + DIGIT_GROWS * grown), rest, WEIGHT_MEDIUM)
        .text_color(color(rest).mix(color(TEXT), grown))
        .when(chat.here, |d| {
            d.debug_selector(move || format!("rail-chat-{number}-here"))
        })
        .child(gpui::SharedString::from(number.to_string()));
    let dot = |word: &'static str, dot: Live| {
        div()
            .debug_selector(move || format!("rail-chat-{number}-{word}"))
            .absolute()
            .top(u(sizes.dot_top))
            .right(u(sizes.dot_right))
            .size(u(CHAT_DOT))
            .child(dot)
    };
    let dot = match chat.dot {
        DotState::Running => Some(dot("works", breathing_dot(color(CREAM)))),
        DotState::Waiting => {
            let ink = color(PILL_ROW_WAITING_CURSOR);
            let ringing = ringing_dot(CHAT_DOT, ink, ink.opacity(CHAT_RING));
            Some(dot("waits", ringing))
        }
        DotState::None | DotState::Idle | DotState::OnAccent => None,
    };
    let button = cell(sizes.button)
        .id(("rail-chat", key))
        .debug_selector(move || format!("rail-chat-{number}"))
        .flex_none()
        .relative()
        .when(chat.here, |b| b.bg(color(RAIL_SELECTED)))
        .on_hover(move |is, _, cx| {
            hovered.update(cx, |h, cx| {
                *h = *is;
                cx.notify();
            });
        })
        .child(digit)
        .children(dot);
    match on.clone() {
        Some(on) => button
            .cursor_pointer()
            .on_click(move |_: &ClickEvent, w, cx| on(id, w, cx))
            .into_any_element(),
        None => button.into_any_element(),
    }
}

fn clickable(b: Stateful<Div>, a: RailAction, on: &Option<RailHandler>) -> AnyElement {
    match on {
        Some(h) => {
            let h = h.clone();
            b.cursor_pointer()
                .on_click(move |_: &ClickEvent, w, cx| h(a, w, cx))
                .into_any_element()
        }
        None => b.into_any_element(),
    }
}

fn glyph(i: Icon, c: u32) -> Svg {
    icon(i, u(RAIL_GLYPH), color(c))
}

fn logo(turn: u64, on: &Option<RailHandler>) -> AnyElement {
    const GROUP: &str = "rail-logo";
    let layer = |id: &'static str, c: u32| {
        div()
            .id(id)
            .absolute()
            .inset_0()
            .child(RailMark { turn, color: c })
    };
    let b = rail_cell(RailAction::Home, LOGO)
        .relative()
        .group(GROUP)
        .child(layer("logo-rest", TEXT_SECONDARY).group_hover(GROUP, gpui::Styled::invisible))
        .child(
            layer("logo-hover", TEXT_PROSE)
                .invisible()
                .group_hover(GROUP, gpui::Styled::visible),
        );
    clickable(b, RailAction::Home, on)
}

fn turned_mark(turn: u64, size: f32, c: u32) -> AnyElement {
    let plain = mark(u(size)).mono(color(c));
    if turn == 0 {
        return plain.into_any_element();
    }
    motion::play(
        plain,
        ("logo-turn", turn as usize),
        motion::LOGO_TURN,
        |m, t| {
            let (deg, k) = LOGO_TURN_FROM;
            m.pose(Some(MarkPose::turned(deg * (1. - t), k + (1. - k) * t)))
        },
    )
}

fn rail_group(buttons: Vec<AnyElement>) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(u(GROUP_GAP))
        .p(u(GROUP_PAD))
        .rounded(u(14.))
        .bg(color(RAIL_GROUP))
        .children(buttons)
}

#[derive(IntoElement)]
pub struct BrandMark {
    size: f32,
    color: u32,
    turn: f32,
    hover: Option<(&'static str, u32)>,
}

pub fn brand_mark(size: f32, color: u32, turn: f32) -> BrandMark {
    BrandMark {
        size,
        color,
        turn,
        hover: None,
    }
}

impl BrandMark {
    pub fn hover_in(mut self, group: &'static str, color: u32) -> Self {
        self.hover = Some((group, color));
        self
    }
}

impl RenderOnce for BrandMark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = (motion::HUB_TURN.ease)(self.turn);
        let (deg, from) = (-LOGO_TURN_FROM.0, LOGO_TURN_FROM.1);
        let pose =
            (self.turn < 1.).then(|| MarkPose::turned(deg * (1. - t), from + (1. - from) * t));
        let (k, button) = press_scale(window, cx);
        let face = |c: u32| mark(u(self.size * k)).mono(color(c)).pose(pose.clone());
        button
            .relative()
            .size(u(self.size))
            .flex()
            .items_center()
            .justify_center()
            .child(face(self.color))
            .children(self.hover.map(|(group, c)| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .invisible()
                    .group_hover(group, gpui::Styled::visible)
                    .child(face(c))
            }))
    }
}

fn press_scale(window: &mut Window, cx: &mut App) -> (f32, Stateful<Div>) {
    let pressed = window.use_keyed_state("logo-pressed", cx, |_, _| false);
    let k = motion::glide(
        "logo-press",
        if *pressed.read(cx) { LOGO_PRESSED } else { 1. },
        motion::LOGO_PRESS,
        window,
        cx,
    );
    let set = |v: bool| {
        let pressed = pressed.clone();
        move |cx: &mut App| {
            pressed.update(cx, |p, cx| {
                *p = v;
                cx.notify();
            });
        }
    };
    let (on, off, out) = (set(true), set(false), set(false));
    let button = div()
        .id("logo-face")
        .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| on(cx))
        .on_mouse_up(gpui::MouseButton::Left, move |_, _, cx| off(cx))
        .on_mouse_up_out(gpui::MouseButton::Left, move |_, _, cx| out(cx));
    (k, button)
}

#[derive(IntoElement)]
struct RailMark {
    turn: u64,
    color: u32,
}

impl RenderOnce for RailMark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (k, button) = press_scale(window, cx);
        button
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(turned_mark(self.turn, LOGO_SIZE * k, self.color))
    }
}

pub fn badge_count(inbox: Option<u32>) -> Option<u32> {
    inbox.filter(|&n| n > 0)
}

impl RenderOnce for Rail {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let on = self.on_action;
        let height = window.viewport_size().height / u(1.).to_pixels(window.rem_size());
        let sizes = sizes(height, self.chats.len());
        let side = sizes.button;
        let numbers = (self.chats.into_iter())
            .map(|c| chat_button(c, sizes, &self.on_chat, window, cx))
            .collect::<Vec<_>>();
        let open = self.drawer.as_ref().is_some_and(|d| d.on.is_some());
        let plus = glyph(Icon::Plus, if open { TEXT } else { TEXT_SECONDARY });
        let new = div()
            .relative()
            .child(rail_button(RailAction::New, side, plus, open, &on))
            .children(self.drawer.map(|d| drawer_element(d, side, window)));
        let word = svg()
            .path(WORDMARK_PATH)
            .w(u(16.2))
            .h(u(WORD_H))
            .flex_none()
            .text_color(color(TEXT_SECONDARY));
        let word = div()
            .id("rail-wordmark")
            .debug_selector(|| "rail-wordmark".into())
            .child(word);
        let keys = mono(15., TEXT_SECONDARY)
            .font_weight(WEIGHT_MEDIUM)
            .child("?");
        let inbox = div()
            .relative()
            .flex_none()
            .child(rail_button(
                RailAction::Inbox,
                side,
                glyph(Icon::CircleAlert, TEXT_SECONDARY),
                false,
                &on,
            ))
            .children(badge_count(self.inbox).map(|n| {
                badge(n)
                    .debug_selector(move || format!("rail-badge-{n}"))
                    .absolute()
                    .top(u(2.))
                    .left(u(side - 19.))
            }));
        let button = |a, i| rail_button(a, side, glyph(i, TEXT_SECONDARY), false, &on);
        let gap = |most: f32| div().flex_1().max_h(u(most));
        div()
            .absolute()
            .left_0()
            .top_0()
            .w(u(RAIL_WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(u(TOP))
            .pb(u(BOTTOM))
            .child(logo(self.logo_turn, &on))
            .child(
                div()
                    .flex_none()
                    .mt(u(WORD_GAP))
                    .child(clickable(word, RailAction::Home, &on)),
            )
            .child(rail_group(vec![new.into_any_element()]).mt(u(WORD_GAP)))
            .when(!numbers.is_empty(), |bar| {
                bar.child(rail_group(numbers).mt(u(CHATS_GAP)))
            })
            .child(div().flex_1())
            .when(self.disconnected, |bar| {
                let offline = text(TYPE_TAB_META, TEXT_FAINT)
                    .debug_selector(|| "rail-offline".into())
                    .flex_none()
                    .line_height(u(OFFLINE_H))
                    .child("offline");
                bar.child(offline).child(gap(8.))
            })
            .child(rail_group(vec![rail_button(
                RailAction::Keys,
                side,
                keys,
                false,
                &on,
            )]))
            .child(gap(22.))
            .child(inbox)
            .child(gap(11.))
            .child(rail_group(vec![
                button(RailAction::Clerse, Icon::ClerseOutline),
                button(RailAction::Settings, Icon::Settings),
            ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rail_buttons_carry_the_pages_titles() {
        let tips: Vec<_> = [
            RailAction::Home,
            RailAction::New,
            RailAction::Keys,
            RailAction::Inbox,
            RailAction::Clerse,
            RailAction::Settings,
        ]
        .map(RailAction::tip)
        .to_vec();
        assert_eq!(
            tips,
            [
                "Clerse",
                "Add",
                "Keys (?)",
                "Waiting on you",
                "Clerse",
                "Settings"
            ]
        );
    }

    #[test]
    fn waiting_badge_hides_at_zero_and_none() {
        assert_eq!(badge_count(None), None);
        assert_eq!(badge_count(Some(0)), None);
        assert_eq!(badge_count(Some(1)), Some(1));
        assert_eq!(badge_count(Some(12)), Some(12));
    }
}
