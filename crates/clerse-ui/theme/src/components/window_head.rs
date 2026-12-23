//! A window's head: its folder tab, and the buttons at its other end. Each is kept
//! ([`gpui::kept`]) for as long as it shows the same, so a reply that grows or a list that scrolls
//! under them does not lay them out again.

use super::name_field::NAME_FIELD_PAD;
use super::window::{HeadButtons, HeadLook, controls, ctl_box, keep_press};
use super::*;
use crate::icons::{Icon, icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div,
    px,
};
use std::{cell::RefCell, rc::Rc};

/// What the parts of a head do.
#[derive(Default)]
pub(super) struct Does {
    pub tab: Option<ClickHandler>,
    pub tab_down: Option<DownHandler>,
    pub head_down: Option<DownHandler>,
    pub title_dbl: Option<ClickHandler>,
    pub from: Option<ClickHandler>,
    pub min: Option<ClickHandler>,
    pub max: Option<ClickHandler>,
    pub close: Option<ClickHandler>,
    pub owner: Option<ClickHandler>,
    pub mode: Option<RingHandler>,
    pub chips: Vec<RingHandler>,
}

/// The handlers of a head. They stand in a cell that is filled in every frame, and a part looks
/// there when it is pressed: one that is kept does what the last frame said, not what the frame
/// did that drew it. Two are equal when they are one cell and the same parts do something.
#[derive(Clone)]
pub(super) struct Acts {
    does: Rc<RefCell<Does>>,
    has: [bool; 10],
}

impl PartialEq for Acts {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.does, &other.does) && self.has == other.has
    }
}

impl Acts {
    /// `does`, in the cell of the window `id`. Without an id nothing is kept, nor needs a cell.
    pub(super) fn of(id: &Option<ElementId>, does: Does, window: &mut Window) -> Self {
        let has = [
            does.tab.is_some(),
            does.tab_down.is_some(),
            does.head_down.is_some(),
            does.title_dbl.is_some(),
            does.from.is_some(),
            does.min.is_some(),
            does.max.is_some(),
            does.close.is_some(),
            does.owner.is_some(),
            does.mode.is_some(),
        ];
        let cell = match id {
            Some(id) => {
                let key = ElementId::from((id.clone(), "head-acts"));
                window.with_global_id(key, |key, window| {
                    window.with_element_state(key, |cell: Option<Rc<RefCell<Does>>>, _| {
                        let cell = cell.unwrap_or_default();
                        (cell.clone(), cell)
                    })
                })
            }
            None => Rc::default(),
        };
        *cell.borrow_mut() = does;
        Acts { does: cell, has }
    }

    /// The click of the part `of` names, if it has one.
    fn click(
        &self,
        of: fn(&Does) -> &Option<ClickHandler>,
    ) -> Option<impl Fn(&ClickEvent, &mut Window, &mut App) + use<>> {
        of(&self.does.borrow()).as_ref()?;
        let does = self.does.clone();
        Some(move |e: &ClickEvent, w: &mut Window, cx: &mut App| {
            let act = of(&does.borrow()).clone();
            if let Some(act) = act {
                act(e, w, cx)
            }
        })
    }

    /// The press of the part `of` names, if it has one.
    fn down(
        &self,
        of: fn(&Does) -> &Option<DownHandler>,
    ) -> Option<impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<>> {
        of(&self.does.borrow()).as_ref()?;
        let does = self.does.clone();
        Some(move |e: &MouseDownEvent, w: &mut Window, cx: &mut App| {
            let act = of(&does.borrow()).clone();
            if let Some(act) = act {
                act(e, w, cx)
            }
        })
    }

    /// The click of a pill or a chip.
    fn ring(&self, of: impl Fn(&Does) -> Option<RingHandler> + 'static) -> RingHandler {
        let does = self.does.clone();
        Rc::new(move |w, cx| {
            let act = of(&does.borrow());
            if let Some(act) = act {
                act(w, cx)
            }
        })
    }
}

/// How a head looks, by the kind of its window.
fn look(card: bool, full: bool, clay: bool) -> HeadLook {
    if card {
        HeadLook::card()
    } else {
        HeadLook::thread(full).clay(clay)
    }
}

/// The folder tab a window's head is, and the free head behind it.
#[derive(Clone, PartialEq)]
pub(super) struct Head {
    pub id: Option<ElementId>,
    pub selected: bool,
    /// A View card's.
    pub card: bool,
    /// The low tab of a tile, or of a chat in full screen.
    pub full: bool,
    pub picked: bool,
    pub own: bool,
    pub clay: bool,
    pub waiting: bool,
    pub lead: TabLead,
    pub title: SharedString,
    pub meta: Option<SharedString>,
    pub pill: Option<Pill>,
    pub time: Option<SharedString>,
    /// The tooltip of the chip that leads to the message it branches from.
    pub from: Option<SharedString>,
    pub cut_from: Option<(SharedString, SharedString)>,
    pub label_opacity: f32,
    pub acts: Acts,
}

impl Head {
    /// The head across what it is in; `field`: its name is being edited.
    pub(super) fn kept(self, field: Option<NameField>) -> AnyElement {
        if self.id.is_none() {
            return self.draw(field);
        }
        // A field takes keys, which nothing kept can.
        let edited = field.map(|f| self.draw(Some(f)));
        let head = gpui::kept("head", px(0.), self, |head, _, _| head.draw(None));
        match edited {
            Some(edited) => head.instead(edited).into_any_element(),
            None => head.into_any_element(),
        }
    }

    fn look(&self) -> HeadLook {
        look(self.card, self.full, self.clay)
    }

    fn draw(&self, field: Option<NameField>) -> AnyElement {
        let sel = |part: &str| {
            let sel = format!("{part}-{}", self.id.clone().unwrap_or("frame".into()));
            move || sel.clone()
        };
        let named = self.id.is_some();
        let head_down = self.acts.down(|a| &a.head_down).filter(|_| named);
        let drags = head_down.is_some();
        // Never wider than the head; a tile's or a card's fills it.
        let tab = (div().min_w_0().child(self.folder(field)))
            .when(self.full || self.card, |d| d.flex_1());
        // A press on the tab itself, when it has its own handler, does not reach the head.
        let tab = match self.acts.down(|a| &a.tab_down).filter(|_| drags) {
            Some(down) => tab
                .debug_selector(sel("win-tab"))
                .on_mouse_down(MouseButton::Left, down),
            None => tab,
        };
        let tab = clickable_tab(tab, &self.id, self.acts.click(|a| &a.tab), drags);
        let head = div().h(u(self.look().tab)).flex().child(tab);
        match head_down {
            Some(down) => head
                .id("win-head")
                .debug_selector(sel("win-head"))
                .cursor(HitZone::Head.cursor())
                .on_mouse_down(MouseButton::Left, down)
                .into_any_element(),
            None => head.into_any_element(),
        }
    }

    /// The tab: the title with what stands around it.
    fn folder(&self, field: Option<NameField>) -> impl IntoElement + use<> {
        let (full_tab, card, look) = (self.full, self.card, self.look());
        // A tile's (or expanded chat's) label is the same size selected or not; a chat's or
        // branch's full tab is the big one selected or not (UX page `.play .ctab`).
        let big = !full_tab && (self.selected || !card);
        let tab = folder_tab(look.tab, self.selected)
            .waiting(self.waiting)
            .viewer(card)
            .picked(self.picked)
            .tile(full_tab)
            .window(!full_tab && !card)
            .clay(self.clay)
            .card(card)
            .own(self.own)
            .pad_left(look.pad_left)
            .when(!full_tab && !card, |t| t.pad_right(WINDOW_TAB_TAIL))
            .gap(match (card, big) {
                (false, true) => 11.,
                (_, true) => 9.,
                _ => 7.,
            });
        let tsize = if big { TYPE_WINDOW_TITLE } else { TYPE_LABEL };
        let mut label = if card {
            // A card's head is its file name alone, quiet mono.
            let ink = if self.own {
                VIEW_CARD_OWN_TEXT
            } else {
                VIEW_CARD_TAB_TEXT
            };
            mono(TYPE_MONO_SMALL, ink)
                .font_weight(WEIGHT_MEDIUM)
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(self.title.clone())
        } else {
            title_text(tsize, &self.title)
        };
        if !card {
            label = label.font_weight(WEIGHT_BOLD);
        }
        if self.clay {
            label = label.text_color(color(CLAY_INK));
        } else if !card {
            // Cream on the brick tab and on the grey one (UX page `.ctab { color: var(--cream) }`).
            label = label.text_color(color(CREAM));
        }
        let editing = field.is_some();
        let title = match (field, self.id.is_some(), self.acts.click(|a| &a.title_dbl)) {
            (Some(f), _, _) => div()
                .ml(u(-NAME_FIELD_PAD))
                .min_w_0()
                .child(f)
                .into_any_element(),
            (None, true, Some(h)) => label
                .id("win-title")
                .debug_selector(|| "win-title".to_string())
                .on_click(move |e, w, cx| {
                    if e.click_count() == 2 {
                        cx.stop_propagation();
                        h(e, w, cx);
                    }
                })
                .into_any_element(),
            _ => {
                let sel = format!("tab-title-{}", self.title);
                label.debug_selector(move || sel.clone()).into_any_element()
            }
        };
        // A chat's or branch's age: quiet mono on the tab (UX page `.ctab span`, `.bw-meta[idle]`).
        let age = (!card && self.pill.is_none())
            .then(|| self.meta.clone())
            .flatten();
        let meta = if age.is_some() {
            None
        } else {
            self.meta.as_ref()
        };
        if card {
            // The curve takes the right end of the tab: the name stops before it.
            // Whose card it is gives way first.
            tab.pad_right(30.)
                .gap(5.)
                .child(title)
                .children(self.meta.as_ref().map(|m| {
                    let ink = if self.own {
                        VIEW_CARD_OWN_OWNER
                    } else {
                        VIEW_CARD_OWNER
                    };
                    let owner = text_w(TYPE_VIEW_CARD_OWNER, ink, gpui::FontWeight::NORMAL)
                        .debug_selector(|| "card-owner".to_string())
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .map(|mut d| {
                            d.style().flex_shrink = Some(META_SHRINK);
                            d
                        })
                        .child(m.clone());
                    let tip = format!("Opened from {m}");
                    owner.id("card-owner").tooltip(text_tip(tip))
                }))
        } else if editing {
            tab.child(title)
        } else {
            tab.children(tab_label_with(
                big,
                self.lead,
                (self.title.as_ref(), title),
                meta.map(|m| m.as_ref()),
                self.pill,
                self.clay,
            ))
            .children(age.map(|m| {
                let age = mono(if full_tab { TYPE_TAB_META } else { TYPE_META }, TAB_AGE)
                    .when(self.clay, |d| d.text_color(color(CLAY_INK)))
                    .flex_none()
                    .opacity(TAB_AGE_OPACITY)
                    .line_height(u(AGE_LINE))
                    .whitespace_nowrap()
                    .debug_selector(|| "tab-age".into())
                    .child(m);
                // Whole or not at all: with too little room it wraps to a second line, which is
                // out of sight. (An item wraps only after another one: the empty one, a line high.)
                div()
                    .debug_selector(|| "tab-age-room".into())
                    .min_w_0()
                    .h(u(AGE_LINE))
                    .overflow_hidden()
                    .flex()
                    .flex_wrap()
                    .map(|mut d| {
                        d.style().flex_shrink = Some(META_SHRINK);
                        d
                    })
                    .child(div().flex_none().h_full())
                    .child(age)
            }))
            .children(self.time.as_ref().map(|t| {
                let t = tab_time(big, t);
                if self.clay {
                    t.text_color(color(CLAY_INK))
                } else {
                    t
                }
            }))
            .children(
                (self.from.clone().filter(|_| self.id.is_some()))
                    .zip(self.acts.click(|a| &a.from))
                    .map(|(tip, h)| {
                        let sel = format!("win-from-{}", self.id.clone().unwrap_or("frame".into()));
                        div()
                            .id("win-from")
                            .opacity(self.label_opacity)
                            .debug_selector(move || sel.clone())
                            .flex_none()
                            .h(u(18.))
                            .px(u(6.))
                            // 3 px after the title, whichever gap the tab has.
                            .ml(u(if big { -7. } else { -4. }))
                            .flex()
                            .items_center()
                            .rounded(u(6.))
                            .bg(color_a(BRANCH_CHIP_FILL_A))
                            .hover(|s| s.bg(color_a(BRANCH_CHIP_HOVER_A)))
                            .cursor_pointer()
                            .tooltip(text_tip(tip))
                            .on_mouse_down(gpui::MouseButton::Left, keep_press)
                            .on_click(h)
                            .child(icon(Icon::ArrowUpLeft, u(12.), color(BRANCH_CHIP_ICON)))
                    }),
            )
            .children(
                self.cut_from
                    .clone()
                    .filter(|_| self.id.is_some())
                    .map(|(label, tip)| {
                        let sel = format!("win-cut-{}", self.id.clone().unwrap_or("frame".into()));
                        mono(TYPE_TAB_META, CREAM)
                            .font_weight(WEIGHT_SEMIBOLD)
                            .id("win-cut")
                            .opacity(self.label_opacity)
                            .debug_selector(move || sel.clone())
                            .min_w_0()
                            .h(u(18.))
                            .line_height(u(18.))
                            .px(u(6.))
                            // 4 px after the title, whichever gap the tab has.
                            .ml(u(if big { -7. } else { -3. }))
                            .rounded(u(6.))
                            .bg(color_a(BRANCH_CHIP_FILL_A))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .tooltip(text_tip(tip))
                            .child(label)
                    }),
            )
        }
    }
}

/// The line a chat's age stands on in its tab.
const AGE_LINE: f32 = 18.;

/// The buttons at the right end of a head.
#[derive(Clone, PartialEq)]
pub(super) struct Buttons {
    pub id: Option<ElementId>,
    /// These three as in [`Head`].
    pub card: bool,
    pub full: bool,
    pub clay: bool,
    pub chips: Vec<SideChip>,
    pub pill: Option<ModePill>,
    /// The tooltip of the arrow to the window this one belongs to.
    pub owner: Option<SharedString>,
    /// A View's chain, and whether it is linked.
    pub chain: Option<bool>,
    /// A View card in its Views window: the chain stands first.
    pub tiled_view: bool,
    pub close: Option<Icon>,
    pub close_says: &'static str,
    pub shown: HeadButtons,
    pub acts: Acts,
}

impl Buttons {
    /// The buttons at the right end of what they are in.
    pub(super) fn kept(self) -> AnyElement {
        if self.id.is_none() {
            return self.draw();
        }
        gpui::kept("head-buttons", px(0.), self, |b, _, _| b.draw()).into_any_element()
    }

    fn draw(&self) -> AnyElement {
        let look = look(self.card, self.full, self.clay);
        let id = self.id.clone().unwrap_or("frame".into());
        // A button with the glyph `i`, which brightens under the pointer unless it is lit.
        let button = |name: &'static str, i: Icon, ink: u32, lit: bool| {
            ctl_box(look)
                .id(name)
                .group(name)
                .on_mouse_down(MouseButton::Left, keep_press)
                .child(
                    icon(i, u(look.glyph), color(ink))
                        .when(!lit, |i| i.group_hover(name, |s| s.text_color(color(TEXT)))),
                )
        };
        let chips = self.chips.iter().enumerate().map(|(i, c)| {
            let act = self.acts.ring(move |a| a.chips.get(i).cloned());
            side_chip(c.clone(), act)
        });
        let pill = self.pill.clone().map(|p| {
            mode_pill(
                format!("win-mode-{id}"),
                p.label,
                p.tone,
                Some(p.tip),
                self.acts.ring(|a| a.mode.clone()),
            )
            .into_any_element()
        });
        let owner = (self.owner.clone().zip(self.acts.click(|a| &a.owner))).map(|(tip, h)| {
            button("win-owner", Icon::ArrowUpLeft, look.ink, false)
                .debug_selector(|| "win-owner".to_string())
                .cursor_pointer()
                .tooltip(text_tip(tip))
                .on_click(h)
                .into_any_element()
        });
        let lead: Vec<AnyElement> = chips.chain(pill).chain(owner).collect();
        let lead = (!lead.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(u(look.gap))
                .children(lead)
                .into_any_element()
        });
        let (chain_on, chain_off) = if self.card {
            (VIEW_CHAIN_ON, VIEW_CHAIN_OFF)
        } else {
            (TEXT, look.ink)
        };
        let mut link = self.chain.map(|on| {
            let ink = if on { chain_on } else { chain_off };
            button("win-link", Icon::Link, ink, on)
                .debug_selector(|| "win-link".to_string())
                .into_any_element()
        });
        let lead = if self.tiled_view {
            link.take().or(lead)
        } else {
            lead
        };
        let close = (self.close.zip(self.acts.click(|a| &a.close))).map(|(i, h)| {
            let sel = format!("win-close-{id}");
            button("win-close", i, look.ink, false)
                .debug_selector(move || sel.clone())
                .cursor_pointer()
                .tooltip(text_tip(self.close_says))
                .on_click(h)
        });
        let (min, max) = (self.acts.click(|a| &a.min), self.acts.click(|a| &a.max));
        controls(lead, look.tab, look, &self.id, min, max, self.shown)
            .children(link)
            .children(close)
            .into_any_element()
    }
}
