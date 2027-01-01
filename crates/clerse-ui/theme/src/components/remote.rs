use super::content::tool_spinner;
use super::qr::qr_code;
use super::views_list::list_head;
use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteLook {
    Off,
    Connecting,
    Connected,
    Lost,
    Ended,
    Failed,
    Unknown,
}

impl RemoteLook {
    fn bad(self) -> bool {
        matches!(self, Self::Lost | Self::Ended | Self::Failed)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RemoteChip {
    pub id: SharedString,
    pub look: RemoteLook,
    pub word: Option<SharedString>,
    pub tip: SharedString,
    pub open: bool,
    pub waits: bool,
}

const SEE_PAD: (f32, f32) = (8., 9.);
const END_PAD: (f32, f32) = (2., 8.);
const END_BACK: f32 = 4.;

impl RemoteChip {
    fn glyph(&self) -> f32 {
        match self.look {
            RemoteLook::Connecting => TOOL_SPIN,
            _ => REMOTE_CHIP_ICON,
        }
    }

    pub(super) fn width(&self) -> f32 {
        let Some(word) = &self.word else {
            return REMOTE_BUTTON_W;
        };
        let word = word.chars().count() as f32 * TYPE_MONO_SMALL * 0.6;
        let see = SEE_PAD.0 + self.glyph() + MODE_PILL_GAP + word + SEE_PAD.1;
        let end = END_PAD.0 + REMOTE_CHIP_X + END_PAD.1 - END_BACK;
        see + if self.open { 0. } else { end }
    }
}

pub(super) fn remote_chip(
    c: &RemoteChip,
    width: f32,
    agent: AgentLook,
    see: RingHandler,
    end: RingHandler,
) -> AnyElement {
    let part = |of: &str, on: RingHandler| {
        let id = SharedString::from(format!("{of}-{}", c.id));
        let sel = id.clone();
        div()
            .id(ElementId::Name(id.clone()))
            .debug_selector(move || sel.to_string())
            .group(id)
            .flex_none()
            .h(u(MODE_PILL_H))
            .flex()
            .items_center()
            .cursor_pointer()
            .keeps_press()
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                on(w, cx);
            })
    };
    let lights = |of: &str| SharedString::from(format!("{of}-{}", c.id));
    let inner = match &c.word {
        None => part("remote", see)
            .w(u(REMOTE_BUTTON_W))
            .justify_center()
            .rounded(u(WIN_CTL_RADIUS))
            .when(c.open, |d| d.bg(color(agent.grey(WIN_CTL_HOVER))))
            .hover(move |s| s.bg(color(agent.grey(WIN_CTL_HOVER))))
            .tooltip(text_tip(c.tip.clone()))
            .child(
                icon(
                    Icon::Phone,
                    u(REMOTE_BUTTON_ICON),
                    color(if c.open { TEXT } else { TEXT_HINT }),
                )
                .group_hover(lights("remote"), |s| s.text_color(color(TEXT))),
            )
            .into_any_element(),
        Some(word) => {
            let bad = c.look.bad();
            let ink = match (bad, c.open) {
                (true, _) => SIDE_HOT_TEXT,
                (_, true) => TEXT,
                _ => SIDE_CHIP_TEXT,
            };
            let glyph = match c.look {
                RemoteLook::Connecting => tool_spinner(1., agent).into_any_element(),
                RemoteLook::Connected => {
                    icon(Icon::Phone, u(REMOTE_CHIP_ICON), color(SIDE_DONE)).into_any_element()
                }
                _ => icon(Icon::Phone, u(REMOTE_CHIP_ICON), color(ink))
                    .when(!bad, |i| {
                        i.group_hover(lights("remote"), |s| s.text_color(color(TEXT)))
                    })
                    .into_any_element(),
            };
            let sees = part("remote", see)
                .gap(u(MODE_PILL_GAP))
                .pl(u(SEE_PAD.0))
                .pr(u(SEE_PAD.1))
                .tooltip(text_tip(c.tip.clone()))
                .child(glyph)
                .child(
                    mono(TYPE_MONO_SMALL, ink)
                        .font_weight(WEIGHT_MEDIUM)
                        .whitespace_nowrap()
                        .when(!bad, |d| {
                            d.group_hover(lights("remote"), |s| s.text_color(color(TEXT)))
                        })
                        .child(word.clone()),
                );
            let ends = (!c.open).then(|| {
                part("remote-end", end)
                    .pl(u(END_PAD.0))
                    .pr(u(END_PAD.1))
                    .ml(u(-END_BACK))
                    .when(c.waits, |d| d.opacity(BUTTON_OFF_OPACITY))
                    .tooltip(text_tip("Switch off"))
                    .child(
                        icon(Icon::X, u(REMOTE_CHIP_X), color(TEXT_PLACEHOLDER))
                            .group_hover(lights("remote-end"), |s| s.text_color(color(TEXT))),
                    )
            });
            div()
                .flex_none()
                .flex()
                .rounded(u(MODE_PILL_H / 2.))
                .bg(color(match c.open {
                    true => agent.grey(SIDE_CHIP_ON),
                    false => SIDE_CHIP_BG,
                }))
                .hover(move |s| s.bg(color(agent.grey(SIDE_CHIP_ON))))
                .child(sees)
                .children(ends)
                .into_any_element()
        }
    };
    div()
        .flex_none()
        .flex()
        .justify_end()
        .h(u(MODE_PILL_H))
        .w(u(width))
        .overflow_hidden()
        .child(inner)
        .into_any_element()
}

#[derive(Clone)]
pub struct RemoteLink {
    pub qr: Option<Rc<Qr>>,
    pub shown: SharedString,
    pub copied: bool,
}

#[derive(Clone)]
pub struct RemoteSays {
    pub state: SharedString,
    pub text: SharedString,
    pub why: Option<SharedString>,
    pub switch: SharedString,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteHit {
    Copy,
    Switch,
    Close,
}

pub type RemoteHandler = Rc<dyn Fn(RemoteHit, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct RemotePanel {
    pub id: ElementId,
    pub look: RemoteLook,
    pub says: RemoteSays,
    pub link: Option<RemoteLink>,
    pub switches: bool,
    pub agent: AgentLook,
    pub on: RemoteHandler,
}

const GAP: f32 = 10.;
const STATE_UP: f32 = 4.;

impl RemotePanel {
    fn sign(&self) -> AnyElement {
        let round = div()
            .flex_none()
            .size(u(SIDE_MARK))
            .flex()
            .items_center()
            .justify_center();
        match self.look {
            RemoteLook::Off => side_mark(SideMark::Stopped, false),
            RemoteLook::Ended | RemoteLook::Failed => side_mark(SideMark::Failed, false),
            RemoteLook::Connecting | RemoteLook::Lost => {
                round.child(tool_spinner(1., self.agent)).into_any_element()
            }
            RemoteLook::Connected => round
                .child(icon(Icon::Check, u(REMOTE_CHECK), color(SIDE_DONE)))
                .into_any_element(),
            RemoteLook::Unknown => round
                .child(text_w(TYPE_SIDE_MARK, SIDE_STOPPED, WEIGHT_BOLD).child("?"))
                .into_any_element(),
        }
    }

    fn words(&self) -> Div {
        let ink = match self.look {
            RemoteLook::Connected => TEXT,
            look if look.bad() => SIDE_HOT_TEXT,
            _ => TEXT_SECONDARY,
        };
        let says = |ink: u32, words: SharedString| {
            text(TYPE_LABEL, ink)
                .line_height(gpui::relative(1.5))
                .whitespace_normal()
                .child(words)
        };
        let state = text_w(TYPE_LABEL, ink, WEIGHT_MEDIUM)
            .debug_selector(|| "remote-state".into())
            .flex()
            .items_center()
            .gap(u(7.))
            .min_h(u(18.))
            .child(self.sign())
            .child(self.says.state.clone());
        let plate = (self.link.as_ref().and_then(|l| l.qr.clone())).map(|qr| {
            div()
                .debug_selector(|| "remote-qr".into())
                .flex_none()
                .h(u(REMOTE_PLATE_H))
                .rounded(u(10.))
                .bg(color(QR_PLATE))
                .flex()
                .items_center()
                .justify_center()
                .child(qr_code(qr, REMOTE_QR))
        });
        let link = self.link.as_ref().map(|l| {
            mono(TYPE_MONO_SMALL, REMOTE_LINK)
                .debug_selector(|| "remote-link".into())
                .flex_none()
                .h(u(30.))
                .line_height(u(30.))
                .px(u(10.))
                .rounded(u(6.))
                .bg(color(self.agent.grey(FIGURE_PANEL)))
                .truncate()
                .child(l.shown.clone())
        });
        let hit = |h: RemoteHit| {
            let on = self.on.clone();
            move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| on(h, w, cx)
        };
        let copy = self.link.as_ref().map(|l| {
            let (glyph, word) = match l.copied {
                true => (Icon::Check, "Copied"),
                false => (Icon::Copy, "Copy link"),
            };
            button(word)
                .icon(glyph)
                .icon_size(REMOTE_CHIP_ICON)
                .shares_row()
                .on_click("remote-copy", hit(RemoteHit::Copy))
        });
        let switch = button(self.says.switch.clone())
            .shares_row()
            .off(!self.switches)
            .on_click("remote-switch", hit(RemoteHit::Switch));
        div()
            .flex()
            .flex_col()
            .gap(u(GAP))
            .child(state)
            .children(plate)
            .child(says(TEXT_PROSE, self.says.text.clone()))
            .children((self.says.why.clone()).map(|why| says(TEXT_SECONDARY, why)))
            .children(link)
            .child(
                div()
                    .flex()
                    .gap(u(8.))
                    .mt(u(2.))
                    .children(copy)
                    .child(switch),
            )
    }
}

impl RenderOnce for RemotePanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = |of: &'static str| ElementId::from((self.id.clone(), of));
        let tall = window.use_keyed_state(key("tall"), cx, |_, _| None::<f32>);
        let height = (*tall.read(cx))
            .map(|h| motion::glide(key("height"), h, motion::REMOTE_GROWS, window, cx));
        let measured = canvas(
            move |b: Bounds<Pixels>, window, cx| {
                let k = f32::from(window.rem_size()) / 16.;
                let h = f32::from(b.size.height) / k;
                if *tall.read(cx) != Some(h) {
                    tall.update(cx, |t, _| *t = Some(h));
                    window.request_animation_frame();
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full();
        let said = match &self.says.why {
            Some(why) => format!("{}\n{why}", self.says.state),
            None => self.says.state.to_string(),
        };
        let words = swap(key("words"), said, motion::REMOTE_WORDS, self.words()).rise(0.);
        let natural = div().relative().flex_none().child(measured).child(words);
        let list = div()
            .id("remote-list")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .overflow_hidden()
                    .when_some(height, |d, h| d.h(u(h)))
                    .child(natural),
            );
        let on = self.on.clone();
        let close = move |w: &mut Window, cx: &mut App| on(RemoteHit::Close, w, cx);
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap(u(GAP - STATE_UP))
            .child(list_head(
                "Remote control",
                "remote-close",
                "Close",
                self.agent,
                Rc::new(close),
            ))
            .child(scroll_list(key("thumb"), div(), list))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chip(look: RemoteLook, word: Option<&'static str>, open: bool) -> RemoteChip {
        RemoteChip {
            id: "1".into(),
            look,
            word: word.map(Into::into),
            tip: "".into(),
            open,
            waits: false,
        }
    }

    #[test]
    fn the_chip_is_as_wide_as_its_parts_and_loses_the_cross_while_its_popup_is_open() {
        let w = |look, word, open| (chip(look, word, open).width() * 10.).round() / 10.;
        assert_eq!(w(RemoteLook::Off, None, false), 21.);
        assert_eq!(w(RemoteLook::Off, None, true), 21.);
        let on = |open| w(RemoteLook::Connected, Some("remote"), open);
        assert_eq!((on(false), on(true)), (95.2, 79.2));
        assert_eq!(w(RemoteLook::Connecting, Some("connecting"), true), 104.);
    }
}
