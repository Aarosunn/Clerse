//! Hover radial (artifact `mkRing`), impls on the workbench. After 90 ms of hover
//! in a 28 px zone just outside a chat's (or a branch's) left edge, an arc fan grows out of that
//! edge: a bump and two round buttons, no labels (the Views list on top, btw history under it).
//! Only the selected chat and its branches have the left fan; none in full screen, on a folded
//! window, or while a left popup hangs from that window. The fan stays while the pointer is on its
//! zone or the fan and closes 200 ms after it left both (`fan.rs` holds that state machine; this
//! file feeds it). Keys for the rest: `ctrl-b` btw history, `B` the btw panel, `X` hide / show
//! all children.
//!
//! "Children" are the windows reached through the window's links (branches and Views); hiding
//! puts them in the workbench's `hidden` set, so each keeps its own open / folded state and
//! comes back as it was.

use crate::state::IdMap;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use crate::chat::side::words;
use crate::state::side_windows::{SideKey, SideKind};
use crate::undo::Local;
use clerse_protocol::NodeId;
use clerse_theme::Icon;
use clerse_theme::components::{self as ui, Badge, RoundButton};
use clerse_theme::tokens::*;
use gpui::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Pixels, Point,
    Styled, Window,
};

use super::fan::{Fan, Sched, Target};
use crate::app::workbench::Workbench;
use crate::btw::{pick_node, root_of};
use crate::canvas::scene::{Rect, Scene, TabStatus, WinId, WinKind};
use crate::state::{Mode, Model};

#[derive(Default)]
pub(crate) struct Radial {
    /// Which fan is open, opening or closing.
    pub fan: Fan,
    /// Children each window's eye hid (shown again by the same eye).
    kids: HashMap<WinId, Vec<WinId>>,
}

// ---------------------------------------------------------------- pure

/// Every window reached from `win` through links (its branches and Views, and theirs).
pub(crate) fn descendants(scene: &Scene, win: WinId) -> Vec<WinId> {
    let mut seen = HashSet::from([win]);
    let mut out = vec![];
    let mut todo = vec![win];
    while let Some(w) = todo.pop() {
        for l in scene.links.iter().filter(|l| l.from_win == w) {
            if seen.insert(l.to_win) {
                out.push(l.to_win);
                todo.push(l.to_win);
            }
        }
    }
    out
}

/// Where the fan of `r` is anchored: the middle of its left edge (world units).
pub(crate) fn fan_anchor(r: Rect) -> Point<f32> {
    gpui::point(r.x, r.y + r.h / 2.)
}

/// The trigger zone left of `r`: 28 px wide, 6 px off the edge, over the middle half.
pub(crate) fn zone_rect(r: Rect) -> Rect {
    Rect {
        x: r.x - RADIAL_ZONE_GAP - RADIAL_ZONE,
        y: r.y + r.h / 4.,
        w: RADIAL_ZONE,
        h: r.h / 2.,
    }
}

/// The pointer `p` is where the open fan of `r` holds: its zone or the fan's hit area.
pub(crate) fn over_fan(r: Rect, p: (f32, f32)) -> bool {
    zone_rect(r).contains(p) || ui::fan_hit(fan_anchor(r), gpui::point(p.0, p.1))
}

/// Whether a fan may show on a window: not on a folded one, and not while a left popup hangs
/// from it. (None shows in full screen: `ring_windows`.)
pub(crate) fn fan_allowed(folded: bool, popup_here: bool) -> bool {
    !folded && !popup_here
}

/// The count badges of the two buttons of window `win`'s fan (artifact `ringDefs` `n`), top
/// button first, none for zero: the Views its Views list shows (`viewer::collection`), on the
/// chat only (a branch's fan counts none), then the window's btws.
pub(crate) fn fan_badges(
    model: &Model,
    win_of_node: &IdMap<NodeId, WinId>,
    sections: &[crate::canvas::section::Drawn],
    win: WinId,
) -> [Option<usize>; 2] {
    let count = |n: usize| (n > 0).then_some(n);
    let btws = crate::btw::window_asides(&model.nodes, win_of_node, &model.asides, win).len();
    let chat = root_of(model, win as NodeId) == win as NodeId;
    let views = if chat {
        crate::viewer::collection(model, win_of_node, sections, win).len()
    } else {
        0
    };
    [count(views), count(btws)]
}

/// The edge of the bump: the window's own border colour (waiting or plain).
pub(crate) fn edge_line(waiting: bool) -> u32 {
    if waiting { WAITING } else { WINDOW_HAIRLINE }
}

// ---------------------------------------------------------------- hover

impl Workbench {
    /// Windows that may show fans: live, on the canvas in Normal mode or while a request waits
    /// (request mode: the fans are mouse only, and y / a / n still answer only the drawn card,
    /// `Model::key_modal`), thread windows of the selected chat that the Focus stage has not
    /// dimmed, none in full screen or under a modal overlay. A window's fans hang off its own
    /// edges even beside the rail (the rail covers them there; pan to reach them, as in the
    /// artifact).
    fn ring_windows(&self) -> Vec<(WinId, Rect)> {
        let Some(l) = self.live_ref() else {
            return vec![];
        };
        // A modal overlay over the canvas (help, the Add drawer, the chat switcher, a composer's
        // controls popover, the launch splash) takes the pointer: no fan opens, and an open one
        // closes.
        let modal = l.model.help
            || l.model.shell_ask.is_some()
            || self.add_open
            || self.switcher.is_some()
            || self.controls.open.is_some()
            || self.splash.is_some();
        if !self.on_canvas()
            || self.scene.is_expanded()
            || modal
            || !matches!(l.model.mode, Mode::Normal | Mode::Modal)
        {
            return vec![];
        }
        let Some(chat) = l.selected_section() else {
            return vec![];
        };
        // Asked on each move of the pointer: no search of all windows for each of them.
        let threads: HashSet<WinId> = (self.scene.windows.iter())
            .filter(|w| w.kind == WinKind::Thread && !w.dimmed)
            .map(|w| w.id)
            .collect();
        let in_chat = l.in_section(chat);
        crate::canvas::select::drawn_rects(&self.scene, &self.hidden)
            .into_iter()
            .filter(|(id, _)| threads.contains(id) && in_chat(*id as NodeId))
            .map(|(id, r)| (id, self.under_tab(id, r)))
            .collect()
    }

    /// The window the open left popup (btw panel, tool panel or Views list) hangs from.
    pub(crate) fn left_popup_owner(&self) -> Option<WinId> {
        if self.btw_mode().is_some() {
            return self.btw.panel.as_ref().map(|p| p.win);
        }
        if let Some(p) = &self.tools.panel {
            return Some(p.win);
        }
        (self.side_list_owner().map(|k| k.owner as WinId)).or_else(|| self.views_owner())
    }

    /// Every window whose fan may show now, with its rect.
    fn allowed_fans(&self) -> Vec<(Target, Rect)> {
        let popup = self.left_popup_owner();
        let mut out = vec![];
        for (id, r) in self.ring_windows() {
            let folded = self.scene.windows.iter().any(|w| w.id == id && w.folded);
            if fan_allowed(folded, popup == Some(id)) {
                out.push((id, r));
            }
        }
        out
    }

    /// The pointer moved (`pressed` = a button is held: no fan opens then). Fed by the canvas
    /// and, while a fan is open, by every move in the window (occluding chrome hides canvas
    /// moves from the canvas).
    pub(crate) fn radial_move(&mut self, at: Point<Pixels>, pressed: bool, cx: &mut Context<Self>) {
        // The rail covers the canvas under it (a fan hangs off a window's own edge, so a zone
        // or fan can lie there): a pointer on the rail is over no zone and no fan.
        let on_rail = f32::from(at.x) < crate::canvas::fit::canvas_rect(0., 0.).x;
        let fans = if on_rail { vec![] } else { self.allowed_fans() };
        let p = self.drawn_camera().world(at);
        let zone = if pressed {
            None
        } else {
            fans.iter()
                .find(|(_, r)| zone_rect(*r).contains(p))
                .map(|(t, _)| *t)
        };
        let over = self
            .radial
            .fan
            .shown()
            .is_some_and(|t| fans.iter().any(|(f, r)| *f == t && over_fan(*r, p)));
        let timers = self.radial.fan.pointer(zone, over);
        self.run_fan(timers, cx);
    }

    /// Follow the model each frame: a fan that may not show any more (a Views list or the btw
    /// panel took the left, the window folded, full screen) starts closing.
    pub(crate) fn sync_radial(&mut self, cx: &mut Context<Self>) {
        let ok: Vec<Target> = self.allowed_fans().into_iter().map(|(t, _)| t).collect();
        let timers = self.radial.fan.retain(|t| ok.contains(&t));
        self.run_fan(timers, cx);
    }

    /// Sleep each timer, then hand it back to the state machine.
    fn run_fan(&mut self, timers: Vec<Sched>, cx: &mut Context<Self>) {
        for s in timers {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(s.ms))
                    .await;
                this.update(cx, |t, cx| {
                    let next = t.radial.fan.fire(s);
                    t.run_fan(next, cx);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    // ---------------------------------------------------------------- actions

    /// The node a ring action on `win` is about; selects it, so "the selected chat" is this one.
    fn ring_select(&mut self, win: WinId) {
        if let Some(l) = self.live_mut() {
            let n = pick_node(&l.model.nodes, &l.win_of_node, l.model.selected, win);
            if n.is_some() && n != l.model.selected {
                l.model.select(n);
            }
            l.dirty = true;
        }
    }

    /// The Views list of `win` (`views_list` draws it from `Model::left_popup` beside
    /// the selected window). The list showing `win`'s Views closes; otherwise it opens on `win`,
    /// or moves there from another window (artifact `toggleLib(o)`).
    fn ring_collection(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.views_owner() == Some(win);
        self.ring_select(win);
        self.with_live(window, cx, |l| {
            if here || !l.model.views_open() {
                l.model.toggle_collection();
            }
        });
    }

    /// `X`: hide every child of `win`, or show the ones it hid. One undo step
    /// (artifact "hide all children" / "show all children").
    pub(crate) fn toggle_kids(&mut self, win: WinId, cx: &mut Context<Self>) {
        let step = match self.radial.kids.get(&win) {
            Some(back) => Local::Kids {
                win,
                ids: back.clone(),
                hide: false,
            },
            None => {
                let hide: Vec<WinId> = descendants(&self.scene, win)
                    .into_iter()
                    .filter(|id| !self.hidden.contains(id))
                    .collect();
                if hide.is_empty() {
                    return;
                }
                Local::Kids {
                    win,
                    ids: hide,
                    hide: true,
                }
            }
        };
        let label = match step {
            Local::Kids { hide: true, .. } => "hide all children",
            _ => "show all children",
        };
        if let Some(l) = self.live_mut() {
            l.model.act_local(label, step.clone());
        }
        self.apply_local(step, cx);
    }

    /// Do a UI-only step: `X`'s own, or one an undo / redo hands back (`Model::local_steps`).
    pub(crate) fn apply_local(&mut self, step: Local, cx: &mut Context<Self>) {
        match step {
            Local::Kids { win, ids, hide } => {
                if hide {
                    self.hidden.extend(ids.iter().copied());
                    self.radial.kids.insert(win, ids);
                } else {
                    for id in &ids {
                        self.hidden.remove(id);
                    }
                    self.radial.kids.remove(&win);
                }
            }
            Local::Title { .. } => {
                if let Some(l) = self.live_mut() {
                    l.ui.apply_name(step);
                    l.dirty = true;
                }
            }
            Local::Side { step, back } => self.apply_side(&step, back),
            Local::Queue { cleared, back } => self.apply_queue(&cleared, back, cx),
        }
        self.sync(cx);
        cx.notify();
    }

    /// Canvas keys for what has no other key (`B` btw panel, `ctrl-b` btw history, `X` hide / show
    /// children). True when the key was used.
    pub(crate) fn g3_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let normal = self
            .live_ref()
            .is_some_and(|l| l.model.mode == Mode::Normal);
        if !normal || !self.on_canvas() {
            return false;
        }
        let sel = self.scene.selected;
        match (key, sel) {
            ("B", _) => self.open_btw(window, cx),
            ("ctrl-b", Some(w)) => self.toggle_btw_history(w, window, cx),
            ("X", Some(w)) => self.toggle_kids(w, cx),
            _ => return false,
        }
        true
    }

    // ---------------------------------------------------------------- drawing

    /// The open fan and those closing, in world units (the caller zooms and pans them).
    pub(crate) fn radial_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(l) = self.live_ref() else {
            return vec![];
        };
        let rects = self.ring_windows();
        let mut out = vec![];
        for (id, closing, key) in self.radial.fan.drawn() {
            let Some((_, r)) = rects.iter().find(|(w, _)| *w == id) else {
                continue;
            };
            let waiting = self
                .scene
                .windows
                .iter()
                .any(|w| w.id == id && w.status == TabStatus::Waiting);
            let edge = edge_line(waiting);
            let buttons = self.fan_buttons(l, id, cx);
            let at = fan_anchor(*r);
            out.push(
                gpui::div()
                    .id("radial-fan")
                    .debug_selector(|| "radial-fan".into())
                    .absolute()
                    .left(u(at.x))
                    .top(u(at.y))
                    .size_0()
                    .child(ui::arc_fan(
                        buttons,
                        edge,
                        closing,
                        ("radial", key as usize),
                        self.drawn_camera().zoom,
                    ))
                    .into_any_element(),
            );
        }
        // While a fan is open or about to open: a pointer that leaves onto chrome during the
        // open delay must cancel the open too.
        if self.radial.fan.shown().is_some() || self.radial.fan.is_pending() {
            out.push(self.follow_pointer(cx));
        }
        out
    }

    /// Reports every pointer move in the window, wherever it lands: occluding chrome hides
    /// canvas moves from the canvas, and the fan must close (or not open) once the pointer is
    /// off it.
    fn follow_pointer(&self, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        gpui::canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let this = this.clone();
                window.on_mouse_event(move |e: &gpui::MouseMoveEvent, _, _, cx| {
                    this.update(cx, |t, cx| {
                        t.radial_move(e.position, e.pressed_button.is_some(), cx)
                    })
                    .ok();
                });
            },
        )
        .absolute()
        .size_full()
        .into_any_element()
    }

    /// The round buttons of window `id`'s fan.
    fn fan_buttons(
        &self,
        l: &crate::chat::live::Live,
        id: WinId,
        cx: &mut Context<Self>,
    ) -> Vec<RoundButton> {
        let this = cx.entity().downgrade();
        let act = |f: fn(&mut Workbench, WinId, &mut Window, &mut Context<Workbench>)| {
            let this = this.clone();
            let h: ui::RingHandler = Rc::new(move |w: &mut Window, cx: &mut App| {
                this.update(cx, |t, cx| {
                    f(t, id, w, cx);
                    cx.notify();
                })
                .ok();
            });
            h
        };
        let badges = fan_badges(&l.model, &l.win_of_node, &l.sections, id);
        let mut out = vec![RoundButton {
            id: "radial-views".into(),
            tip: "Views".into(),
            icon: Icon::ViewsPanel,
            lit: self.views_owner() == Some(id),
            badge: badges[0].and_then(Badge::count),
            on_click: act(|t, w, win, cx| t.ring_collection(w, win, cx)),
        }];
        let kinds = (crate::chat::side::FAN.into_iter()).filter(|k| match k {
            // Those of before a change of CLI stay in reach.
            SideKind::Agents => {
                let key = SideKey {
                    kind: *k,
                    owner: id as NodeId,
                };
                l.model.has_agents(id as NodeId)
                    || l.sides.get(&key).is_some_and(|of| !of.is_empty())
            }
            SideKind::Shells => l.model.has_shells(id as NodeId),
        });
        out.extend(kinds.map(|kind| {
            let this = this.clone();
            let key = SideKey {
                kind,
                owner: id as NodeId,
            };
            let of = l.sides.get(&key).map_or(&[][..], Vec::as_slice);
            RoundButton {
                id: words(kind).fan.into(),
                tip: words(kind).title.into(),
                icon: match kind {
                    SideKind::Agents => Icon::Bot,
                    SideKind::Shells => Icon::ShellPrompt,
                },
                lit: self.side_list_owner() == Some(key),
                badge: crate::chat::side::badge(kind, of).map(|(text, hot)| Badge {
                    text: text.into(),
                    hot,
                }),
                on_click: Rc::new(move |_, cx| {
                    this.update(cx, |t, cx| t.toggle_side_list(key, cx)).ok();
                }),
            }
        }));
        out.push(RoundButton {
            id: "radial-history".into(),
            tip: "btw history".into(),
            icon: Icon::History,
            lit: self.btw.panel.as_ref().is_some_and(|p| p.win == id)
                && matches!(
                    l.model.btw_mode(),
                    Some(crate::state::BtwMode::History { .. })
                ),
            badge: badges[1].and_then(Badge::count),
            on_click: act(|t, w, win, cx| t.toggle_btw_history(w, win, cx)),
        });
        out
    }
}

// ---------------------------------------------------------------- the layer

impl Workbench {
    /// The open ring and the btw panel (box or history) as one canvas layer: world units under
    /// the canvas zoom and pan (like the windows), clipped to the canvas, under the clay frame.
    /// The fans paint first, so a panel covers them: a closing fan under the panel opening in
    /// its place, or a neighbour's fan beside the panel (popups and panels sit over fans).
    pub(crate) fn side_layer(
        &self,
        c: Rect,
        rects: &[(WinId, Rect)],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut items = self.radial_items(cx);
        items.extend(self.collection_items(rects, cx));
        items.extend(self.side_list_items(rects, cx));
        items.extend(self.btw_items(rects, window, cx));
        items.extend(self.tools_items(rects, cx));
        if items.is_empty() {
            return gpui::div().into_any_element();
        }
        let cam = self.drawn_camera();
        let world = gpui::div()
            .absolute()
            .left(gpui::px(cam.pan.x))
            .top(gpui::px(cam.pan.y))
            .size_full()
            .children(items);
        gpui::div()
            .absolute()
            .left(gpui::px(c.x))
            .top(gpui::px(c.y))
            .w(gpui::px(c.w))
            .h(gpui::px(c.h))
            .overflow_hidden()
            .child(
                gpui::div()
                    .absolute()
                    .left(gpui::px(-c.x))
                    .top(gpui::px(-c.y))
                    .w(gpui::px(c.x + c.w))
                    .h(gpui::px(c.y + c.h))
                    .child(crate::canvas::paint::ZoomScope {
                        scale: cam.zoom,
                        glyphs: Some(self.picture_zoom()),
                        child: Some(world.into_any_element()),
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
