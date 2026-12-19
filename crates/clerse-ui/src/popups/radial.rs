//! Hover radials (V010-SPEC 7, artifact `mkRing`), impls on the workbench. After 90 ms of hover
//! in a 28 px zone just outside a chat's (or a branch's) left or right edge, an arc fan grows out
//! of that edge: a bump and two round buttons, no labels. Left: btw history + the Views list.
//! Right: New branch + hide / show all children (`X`). Only the selected chat and its branches
//! have fans; none in full screen, on a folded window, or on the left while a left popup hangs
//! from that window. The fan stays while the pointer is on its zone or the fan and closes
//! 200 ms after it left both (`fan.rs` holds that state machine; this file feeds it).
//! Keys for the rest: `ctrl-b` btw history, `B` the btw panel (`H` would be `h`, the pan).
//!
//! "Children" are the windows reached through the window's links (branches and Views); hiding
//! puts them in the workbench's `hidden` set, so each keeps its own open / folded state and
//! comes back as it was.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use crate::undo::Local;
use clerse_protocol::NodeId;
use clerse_theme::Icon;
use clerse_theme::components::{self as ui, RoundButton};
use clerse_theme::shapes::Side;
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

/// Where the fan on `side` of `r` is anchored: the middle of that edge (world units).
pub(crate) fn fan_anchor(r: Rect, side: Side) -> Point<f32> {
    gpui::point(
        match side {
            Side::Left => r.x,
            Side::Right => r.x + r.w,
        },
        r.y + r.h / 2.,
    )
}

/// The trigger zone beside `r`: 28 px wide, 6 px off the edge, over the middle half.
pub(crate) fn zone_rect(r: Rect, side: Side) -> Rect {
    Rect {
        x: match side {
            Side::Left => r.x - RADIAL_ZONE_GAP - RADIAL_ZONE,
            Side::Right => r.x + r.w + RADIAL_ZONE_GAP,
        },
        y: r.y + r.h / 4.,
        w: RADIAL_ZONE,
        h: r.h / 2.,
    }
}

fn inside(r: Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 <= r.x + r.w && p.1 >= r.y && p.1 <= r.y + r.h
}

/// The pointer `p` is where the open fan of `r` on `side` holds: its zone or the fan's hit area.
pub(crate) fn over_fan(r: Rect, side: Side, p: (f32, f32)) -> bool {
    inside(zone_rect(r, side), p) || ui::fan_hit(side, fan_anchor(r, side), gpui::point(p.0, p.1))
}

/// Whether a fan may show on `side` of a window: not in full screen, not on a folded window,
/// and not on the left while a left popup hangs from this window (it takes that spot).
pub(crate) fn fan_allowed(side: Side, expanded: bool, folded: bool, popup_here: bool) -> bool {
    !expanded && !folded && !(side == Side::Left && popup_here)
}

/// The count badges of the two buttons of the fan on `side` of window `win` (artifact
/// `ringDefs` `n` / `hot`), `(count, hot)` or none for zero. Left: the window's btws, and the
/// Views its Views list shows (`viewer::collection`), on the chat only: a branch's fan counts
/// none. Right: New branch has none; the eye counts the window's children, hot when a branch
/// among them waits on a request.
pub(crate) fn fan_badges(
    model: &Model,
    win_of_node: &HashMap<NodeId, WinId>,
    scene: &Scene,
    win: WinId,
    side: Side,
) -> [Option<(usize, bool)>; 2] {
    let count = |n: usize, hot: bool| (n > 0).then_some((n, hot));
    match side {
        Side::Left => {
            let btws =
                crate::btw::window_asides(&model.nodes, win_of_node, &model.asides, win).len();
            let chat = root_of(&model.nodes, win as NodeId) == win as NodeId;
            let views = if chat {
                crate::viewer::collection(model, win_of_node, win).len()
            } else {
                0
            };
            [count(btws, false), count(views, false)]
        }
        Side::Right => {
            let kids = descendants(scene, win);
            let waiting = kids.iter().any(|k| {
                (scene.windows.iter()).any(|w| w.id == *k && w.status == TabStatus::Waiting)
            });
            [None, count(kids.len(), waiting)]
        }
    }
}

/// The edge of the bump: the window's own border colour (waiting, selected, or plain).
pub(crate) fn edge_line(selected: bool, waiting: bool) -> u32 {
    if waiting {
        WAITING
    } else if selected {
        SELECTED_BODY_BORDER
    } else {
        WINDOW_HAIRLINE
    }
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
        let Some(chat) = l.model.selected.map(|s| root_of(&l.model.nodes, s)) else {
            return vec![];
        };
        crate::canvas::select::drawn_rects(&self.scene, &self.hidden)
            .into_iter()
            .filter(|(id, _)| {
                self.scene
                    .windows
                    .iter()
                    .any(|w| w.id == *id && w.kind == WinKind::Thread && !w.dimmed)
                    && root_of(&l.model.nodes, *id as NodeId) == chat
            })
            .collect()
    }

    /// The window the open left popup (btw panel or Views list) hangs from.
    fn left_popup_owner(&self) -> Option<WinId> {
        if self.btw_mode().is_some() {
            return self.btw.panel.as_ref().map(|p| p.win);
        }
        self.views_owner()
    }

    /// Every fan that may show now, with the window's rect.
    fn allowed_fans(&self) -> Vec<(Target, Rect)> {
        let popup = self.left_popup_owner();
        let mut out = vec![];
        for (id, r) in self.ring_windows() {
            let folded = self.scene.windows.iter().any(|w| w.id == id && w.folded);
            for side in [Side::Left, Side::Right] {
                if fan_allowed(side, false, folded, popup == Some(id)) {
                    out.push(((id, side), r));
                }
            }
        }
        out
    }

    fn world_point(&self, p: Point<Pixels>) -> (f32, f32) {
        let z = self.camera.zoom;
        (
            (f32::from(p.x) - self.camera.pan.x) / z,
            (f32::from(p.y) - self.camera.pan.y) / z,
        )
    }

    /// The pointer moved (`pressed` = a button is held: no fan opens then). Fed by the canvas
    /// and, while a fan is open, by every move in the window (occluding chrome hides canvas
    /// moves from the canvas).
    pub(crate) fn radial_move(&mut self, at: Point<Pixels>, pressed: bool, cx: &mut Context<Self>) {
        // The rail covers the canvas under it (a fan hangs off a window's own edge, so a zone
        // or fan can lie there): a pointer on the rail is over no zone and no fan.
        let on_rail = f32::from(at.x) < crate::canvas::fit::canvas_rect(0., 0.).x;
        let fans = if on_rail { vec![] } else { self.allowed_fans() };
        let p = self.world_point(at);
        let zone = if pressed {
            None
        } else {
            fans.iter()
                .find(|((_, s), r)| inside(zone_rect(*r, *s), p))
                .map(|(t, _)| *t)
        };
        let over = self
            .radial
            .fan
            .shown()
            .is_some_and(|t| fans.iter().any(|(f, r)| *f == t && over_fan(*r, t.1, p)));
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

    /// Right ring / `b`: New branch from the window's picked (or newest) reply.
    fn ring_branch(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        self.ring_select(win);
        self.with_live(window, cx, |l| {
            let calls = l.model.branch();
            l.send_all(calls);
        });
    }

    /// Left ring: the Views list of `win` (`views_list` draws it from `Model::left_popup` beside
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

    /// Right ring / `X`: hide every child of `win`, or show the ones it hid. One undo step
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
            Local::Kids { .. } => "show all children",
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
        for ((id, side), closing, key) in self.radial.fan.drawn() {
            let Some((_, r)) = rects.iter().find(|(w, _)| *w == id) else {
                continue;
            };
            let waiting = self
                .scene
                .windows
                .iter()
                .any(|w| w.id == id && w.status == TabStatus::Waiting);
            let edge = edge_line(self.scene.selected == Some(id), waiting);
            let buttons = self.fan_buttons(l, id, side, cx);
            let at = fan_anchor(*r, side);
            out.push(
                gpui::div()
                    .id("radial-fan")
                    .debug_selector(move || format!("radial-fan-{side:?}"))
                    .absolute()
                    .left(u(at.x))
                    .top(u(at.y))
                    .size_0()
                    .child(ui::arc_fan(
                        side,
                        buttons,
                        edge,
                        closing,
                        ("radial", key as usize),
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

    /// The two round buttons of the fan on `side` of window `id`.
    fn fan_buttons(
        &self,
        l: &crate::chat::live::Live,
        id: WinId,
        side: Side,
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
        let badges = fan_badges(&l.model, &l.win_of_node, &self.scene, id, side);
        match side {
            Side::Left => {
                vec![
                    RoundButton {
                        id: "radial-history".into(),
                        tip: "btw history".into(),
                        icon: Icon::History,
                        lit: self.btw.panel.as_ref().is_some_and(|p| p.win == id)
                            && matches!(
                                l.model.btw_mode(),
                                Some(crate::state::BtwMode::History { .. })
                            ),
                        badge: badges[0],
                        on_click: act(|t, w, win, cx| t.toggle_btw_history(w, win, cx)),
                    },
                    RoundButton {
                        id: "radial-views".into(),
                        tip: "Views".into(),
                        icon: Icon::ViewsPanel,
                        lit: self.views_owner() == Some(id),
                        badge: badges[1],
                        on_click: act(|t, w, win, cx| t.ring_collection(w, win, cx)),
                    },
                ]
            }
            Side::Right => {
                let hidden = self.radial.kids.contains_key(&id);
                vec![
                    RoundButton {
                        id: "radial-branch".into(),
                        tip: "New branch".into(),
                        icon: Icon::Split,
                        lit: false,
                        badge: None,
                        on_click: act(|t, w, win, cx| t.ring_branch(w, win, cx)),
                    },
                    RoundButton {
                        id: "radial-kids".into(),
                        tip: if hidden {
                            "Show all children"
                        } else {
                            "Hide all children"
                        }
                        .into(),
                        icon: if hidden { Icon::EyeOff } else { Icon::Eye },
                        lit: hidden,
                        badge: badges[1],
                        on_click: act(|t, w, _, cx| t.toggle_kids(w, cx)),
                    },
                ]
            }
        }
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
        items.extend(self.btw_items(rects, window, cx));
        if items.is_empty() {
            return gpui::div().into_any_element();
        }
        let world = gpui::div()
            .absolute()
            .left(gpui::px(self.camera.pan.x))
            .top(gpui::px(self.camera.pan.y))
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
                        scale: self.camera.zoom,
                        child: Some(world.into_any_element()),
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::scene::{Link, LinkKind};

    fn link(from: WinId, to: WinId) -> Link {
        Link {
            kind: LinkKind::Branch,
            from_win: from,
            from_item: 0,
            from_attachment: None,
            to_win: to,
        }
    }

    #[test]
    fn children_are_every_window_reached_through_links() {
        let mut s = crate::fixtures::load("canvas-1").expect("fixture");
        s.links = vec![link(1, 2), link(2, 3), link(3, 1), link(4, 5)];
        let mut d = descendants(&s, 1);
        d.sort();
        assert_eq!(d, [2, 3], "the chat itself is never its own child");
        assert_eq!(descendants(&s, 5), Vec::<WinId>::new());
    }

    fn chat() -> Rect {
        Rect {
            x: 100.,
            y: 0.,
            w: 400.,
            h: 400.,
        }
    }

    #[test]
    fn the_zone_sits_outside_the_edge_on_the_middle_half() {
        let r = chat();
        for s in [Side::Left, Side::Right] {
            let z = zone_rect(r, s);
            assert!(z.x + z.w <= r.x || z.x >= r.x + r.w, "{s:?}: outside");
            assert_eq!((z.y, z.h), (100., 200.), "{s:?}: middle half");
            assert_eq!(z.w, 28.);
        }
        assert_eq!(zone_rect(r, Side::Right).x, 506., "6 px off the right edge");
        assert_eq!(zone_rect(r, Side::Left).x, 66., "6 px off the left edge");
    }

    #[test]
    fn the_fan_hangs_from_the_middle_of_its_edge_and_holds_over_zone_and_fan() {
        let r = chat();
        let a = fan_anchor(r, Side::Right);
        assert_eq!((a.x, a.y), (500., 200.));
        let a = fan_anchor(r, Side::Left);
        assert_eq!((a.x, a.y), (100., 200.));
        // The zone's far corner is outside the fan's half disc but still holds.
        assert!(over_fan(r, Side::Right, (530., 110.)));
        // The fan's own area beyond the zone holds; far canvas and the window itself do not.
        assert!(over_fan(r, Side::Right, (590., 200.)));
        assert!(!over_fan(r, Side::Right, (620., 200.)));
        assert!(!over_fan(r, Side::Right, (400., 200.)), "inside the window");
        assert!(over_fan(r, Side::Left, (20., 200.)));
    }

    #[test]
    fn a_fan_is_hidden_in_full_screen_on_a_folded_window_and_under_its_own_left_popup() {
        use Side::*;
        assert!(fan_allowed(Left, false, false, false));
        assert!(fan_allowed(Right, false, false, false));
        assert!(!fan_allowed(Left, true, false, false), "full screen");
        assert!(!fan_allowed(Right, true, false, false), "full screen");
        assert!(!fan_allowed(Left, false, true, false), "folded");
        assert!(!fan_allowed(Right, false, true, false), "folded");
        assert!(!fan_allowed(Left, false, false, true), "its panel is open");
        assert!(fan_allowed(Right, false, false, true), "the right is free");
    }

    #[test]
    fn the_bump_edge_takes_the_windows_border_colour() {
        assert_eq!(edge_line(false, false), WINDOW_HAIRLINE);
        assert_eq!(edge_line(true, false), SELECTED_BODY_BORDER);
        assert_eq!(edge_line(true, true), WAITING, "waiting wins");
    }

    // ---------------------------------------------------------------- through gpui

    use crate::state::Model;
    use crate::state::tests::node;
    use clerse_protocol::{Aside, Call, NodeContent, NodeStatus, Project, Role};
    use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};
    use serde_json::json;

    /// Connected, project 1 open: user 1 -> assistant 2, the reply selected.
    fn open(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
        cx.update(crate::app::bind_keys);
        let mut m = Model::new("/w");
        m.on_connected();
        let p = Project {
            id: 1,
            path: "/w".into(),
            name: "w".into(),
            created_at: 0,
            ..Default::default()
        };
        m.on_response(&Call::ProjectList {}, Ok(json!([p])));
        let nodes = vec![node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        m.select(Some(2));
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        cx.run_until_parked();
        sent(&wb, cx);
        (wb, cx)
    }

    fn sent(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
        wb.update(cx, |t, _| std::mem::take(&mut t.live_mut().unwrap().outbox))
    }

    /// Draw once the fan's open motion has run: its buttons fly out over real time (gpui
    /// animations read the wall clock), and one still at zero is not drawn.
    fn settle(cx: &mut VisualTestContext) {
        std::thread::sleep(std::time::Duration::from_millis(
            clerse_theme::components::fan_duration_ms(2, false) + 30,
        ));
        redraw(cx);
    }

    fn redraw(cx: &mut VisualTestContext) {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
    }

    fn aside(id: i64) -> Aside {
        Aside {
            id,
            project_id: 1,
            node_id: Some(2),
            question: "why".into(),
            status: NodeStatus::Done,
            content: NodeContent {
                text: "because".into(),
                ..Default::default()
            },
            created_at: 0,
            branch_node_id: None,
        }
    }

    /// Chat 1 (user 1 -> assistant 2) with a branch window 3 off reply 2; nodes to windows.
    fn badge_model() -> (Model, HashMap<NodeId, WinId>) {
        let mut m = Model::new("/w");
        m.nodes = vec![
            node(1, None, Role::User),
            node(2, Some(1), Role::Assistant),
            node(3, Some(2), Role::User),
        ];
        (m, [(1, 1), (2, 1), (3, 3)].into())
    }

    fn a_view(id: i64, node: NodeId) -> clerse_protocol::View {
        clerse_protocol::View {
            id,
            project_id: 1,
            node_id: Some(node),
            linked_id: None,
            state: clerse_protocol::ViewState::Open,
            item: clerse_protocol::ViewItem {
                kind: clerse_protocol::ViewKind::Note,
                title: "n".into(),
                node_id: None,
                tool_use_id: None,
                path: None,
                text: None,
                media_type: None,
                data: None,
            },
            place: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    /// R-C4: the chat's Views badge counts what its Views list shows, not a branch's Views
    /// (artifact `ringDefs`: `!v.branch`); a branch's fan counts none.
    #[test]
    fn the_views_badge_counts_the_chats_own_views_only() {
        let (mut m, wins) = badge_model();
        let s = crate::fixtures::load("canvas-1").expect("fixture");
        let left = |m: &Model, w| fan_badges(m, &wins, &s, w, Side::Left);
        assert_eq!(left(&m, 1), [None, None], "nothing yet");
        m.views = vec![a_view(5, 3)];
        assert_eq!(left(&m, 1)[1], None, "a branch's View is not the chat's");
        m.views.push(a_view(6, 2));
        assert_eq!(left(&m, 1)[1], Some((1, false)));
        assert_eq!(left(&m, 3)[1], None, "a branch's fan counts no Views");
        m.asides = vec![aside(1), aside(2)];
        assert_eq!(left(&m, 1)[0], Some((2, false)), "the window's btws");
    }

    /// The right fan: New branch has no badge; the eye counts every child, hot while a child
    /// waits on a request.
    #[test]
    fn the_eye_counts_the_children_and_is_hot_while_one_waits() {
        let (m, wins) = badge_model();
        let mut s = crate::fixtures::load("canvas-1").expect("fixture");
        let ids: Vec<WinId> = s.windows.iter().map(|w| w.id).take(3).collect();
        let [a, b, c] = ids[..] else {
            panic!("canvas-1 has three windows")
        };
        s.links = vec![link(a, b), link(b, c)];
        let right = |s: &Scene, w| fan_badges(&m, &wins, s, w, Side::Right);
        assert_eq!(right(&s, a), [None, Some((2, false))]);
        assert_eq!(right(&s, c), [None, None], "no children");
        s.windows.iter_mut().find(|w| w.id == c).unwrap().status = TabStatus::Waiting;
        assert_eq!(right(&s, a), [None, Some((2, true))]);
    }

    /// Screen point of world point `p`.
    fn screen(wb: &Entity<Workbench>, cx: &mut VisualTestContext, p: (f32, f32)) -> Point<Pixels> {
        wb.read_with(cx, |t, _| {
            let c = t.camera;
            point(px(c.pan.x + p.0 * c.zoom), px(c.pan.y + p.1 * c.zoom))
        })
    }

    fn chat_rect(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Rect {
        wb.read_with(cx, |t, _| {
            crate::canvas::select::drawn_rects(&t.scene, &t.hidden)
                .into_iter()
                .find(|(id, _)| *id == 1)
                .unwrap()
                .1
        })
    }

    fn rest_in_zone(wb: &Entity<Workbench>, cx: &mut VisualTestContext, side: Side) {
        let z = zone_rect(chat_rect(wb, cx), side);
        let at = screen(wb, cx, (z.x + z.w / 2., z.y + z.h / 2.));
        cx.simulate_mouse_move(at, None, Modifiers::none());
    }

    #[gpui::test]
    fn a_ring_opens_after_90_ms_in_the_zone_and_its_buttons_act(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        rest_in_zone(&wb, cx, Side::Right);
        assert_eq!(
            wb.read_with(cx, |t, _| t.radial.fan.shown()),
            None,
            "not at once"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(FAN_OPEN_DELAY_MS + 10));
        cx.run_until_parked();
        assert_eq!(
            wb.read_with(cx, |t, _| t.radial.fan.shown()),
            Some((1, Side::Right))
        );
        settle(cx);
        let b = cx
            .debug_bounds("radial-branch")
            .expect("New branch drawn")
            .center();
        cx.simulate_click(b, Modifiers::none());
        let calls = sent(&wb, cx);
        assert!(
            matches!(
                &calls[..],
                [Call::BranchCreate {
                    parent_id: Some(2),
                    ..
                }]
            ),
            "{calls:?}"
        );
        // Moving off the zone and the fan onto bare canvas closes it after the linger.
        let r = chat_rect(&wb, cx);
        let far = screen(&wb, cx, (r.x + r.w + 300., r.y + r.h / 2.));
        cx.simulate_mouse_move(far, None, Modifiers::none());
        assert!(wb.read_with(cx, |t, _| t.radial.fan.shown()).is_some());
        linger(cx);
        assert_eq!(wb.read_with(cx, |t, _| t.radial.fan.shown()), None);
    }

    #[gpui::test]
    fn a_ring_still_opens_while_a_request_waits(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        wb.update(cx, |t, _| t.live_mut().unwrap().model.mode = Mode::Modal);
        rest_in_zone(&wb, cx, Side::Right);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(FAN_OPEN_DELAY_MS + 10));
        cx.run_until_parked();
        assert_eq!(
            wb.read_with(cx, |t, _| t.radial.fan.shown()),
            Some((1, Side::Right))
        );
    }

    #[gpui::test]
    fn the_left_fans_history_button_opens_the_btw_history_and_the_fan_goes(
        cx: &mut TestAppContext,
    ) {
        let (wb, cx) = open(cx);
        open_left(&wb, cx);
        let h = cx
            .debug_bounds("radial-history")
            .expect("history drawn")
            .center();
        cx.simulate_click(h, Modifiers::none());
        assert_eq!(
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.btw_mode()),
            Some(crate::state::BtwMode::History { open: None })
        );
        redraw(cx);
        assert_eq!(shown(&wb, cx), None, "the panel took the left");
    }

    /// R-C4: a chat beside the rail keeps its fans on its own edges (artifact `pos`): the left
    /// zone and bump are not pulled into the window body; the rail covers them until a pan.
    #[gpui::test]
    fn a_chat_beside_the_rail_keeps_its_fans_on_its_own_edges(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        // Pan so the chat's left edge sits 10 px right of the rail.
        let r = chat_rect(&wb, cx);
        let rail = crate::canvas::fit::canvas_rect(0., 0.).x;
        wb.update(cx, |t, _| t.camera.pan.x = rail + 10. - r.x * t.camera.zoom);
        redraw(cx);
        let r = chat_rect(&wb, cx);
        let f = wb.read_with(cx, |t, _| t.ring_windows()[0].1);
        assert_eq!(f, r, "the fans hang off the window's own rect");
        assert!(
            zone_rect(f, Side::Left).x + RADIAL_ZONE <= r.x,
            "left zone outside"
        );
    }

    /// R-F2c: the rail covers whatever of the canvas lies under it, as it blocks `pointerenter`
    /// in the artifact. With a fan open (every pointer move is followed then), resting on the
    /// rail over a window's hidden left zone opens no fan there.
    #[gpui::test]
    fn a_zone_under_the_rail_opens_no_fan(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        let r = chat_rect(&wb, cx);
        let rail = crate::canvas::fit::canvas_rect(0., 0.).x;
        wb.update(cx, |t, _| t.camera.pan.x = rail + 10. - r.x * t.camera.zoom);
        redraw(cx);
        rest_in_zone(&wb, cx, Side::Right);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(FAN_OPEN_DELAY_MS + 10));
        cx.run_until_parked();
        assert_eq!(shown(&wb, cx), Some((1, Side::Right)));
        let z = zone_rect(chat_rect(&wb, cx), Side::Left);
        let at = screen(&wb, cx, (z.x + z.w / 2., z.y + z.h / 2.));
        assert!(
            f32::from(at.x) < rail,
            "the left zone's middle is under the rail"
        );
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(FAN_OPEN_DELAY_MS + 10));
        cx.run_until_parked();
        linger(cx);
        assert_eq!(shown(&wb, cx), None, "no fan opened under the rail");
    }

    /// Rest in the left zone until the ring opens and is drawn.
    fn open_left(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
        rest_in_zone(wb, cx, Side::Left);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(FAN_OPEN_DELAY_MS + 10));
        cx.run_until_parked();
        settle(cx);
        assert_eq!(
            wb.read_with(cx, |t, _| t.radial.fan.shown()),
            Some((1, Side::Left))
        );
        assert!(cx.debug_bounds("radial-fan-Left").is_some(), "fan drawn");
    }

    fn move_to(wb: &Entity<Workbench>, cx: &mut VisualTestContext, p: (f32, f32)) {
        let at = screen(wb, cx, p);
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.run_until_parked();
    }

    fn shown(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<(WinId, Side)> {
        wb.read_with(cx, |t, _| t.radial.fan.shown())
    }

    /// Let the linger run out.
    fn linger(cx: &mut VisualTestContext) {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(FAN_LINGER_MS + 10));
        cx.run_until_parked();
    }

    #[gpui::test]
    fn the_left_fan_closes_200_ms_after_the_pointer_left_however_it_left(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        let r = chat_rect(&wb, cx);
        let z = zone_rect(r, Side::Left);
        let (zx, my) = (z.x + z.w / 2., r.y + r.h / 2.);
        let left = Some((1, Side::Left));

        // Fast: one jump far left onto bare canvas. It lingers, then goes.
        open_left(&wb, cx);
        move_to(&wb, cx, (r.x - 200., my));
        assert_eq!(shown(&wb, cx), left, "lingers");
        linger(cx);
        assert_eq!(shown(&wb, cx), None, "fast out");

        // Slow: 3 px steps left; it stays while the pointer walks and goes after the last step.
        open_left(&wb, cx);
        let mut x = zx;
        while x > r.x - 200. {
            move_to(&wb, cx, (x, my));
            x -= 3.;
        }
        assert_eq!(shown(&wb, cx), left);
        linger(cx);
        assert_eq!(shown(&wb, cx), None, "slow out");

        // Back on the fan within the linger keeps it.
        open_left(&wb, cx);
        move_to(&wb, cx, (r.x - 200., my));
        move_to(&wb, cx, (r.x - 30., my));
        linger(cx);
        assert_eq!(shown(&wb, cx), left, "came back in time");

        // Straight from the zone onto a window, in one move.
        move_to(&wb, cx, (r.x + 60., my));
        linger(cx);
        assert_eq!(shown(&wb, cx), None, "zone straight onto the window");

        // Straight from the zone onto occluding chrome (the crumb), in one move: only the
        // window-wide listener hears it.
        open_left(&wb, cx);
        cx.simulate_mouse_move(point(px(800.), px(40.)), None, Modifiers::none());
        cx.run_until_parked();
        linger(cx);
        assert_eq!(shown(&wb, cx), None, "zone straight onto the crumb");
    }

    /// R-C4: a pointer that leaves the zone onto occluding chrome during the open delay
    /// cancels the open (only the window-wide listener hears that move).
    #[gpui::test]
    fn leaving_onto_chrome_before_the_open_delay_ends_opens_nothing(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        rest_in_zone(&wb, cx, Side::Left);
        redraw(cx);
        assert!(wb.read_with(cx, |t, _| t.radial.fan.is_pending()));
        // Onto the crumb, in one move.
        cx.simulate_mouse_move(point(px(800.), px(40.)), None, Modifiers::none());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(FAN_OPEN_DELAY_MS + 10));
        cx.run_until_parked();
        assert_eq!(shown(&wb, cx), None);
    }

    /// R-C4: with chat 1's Views list open, branch 5's Views button is not lit, and it moves the
    /// list to branch 5 instead of closing it; on branch 5 it then closes it.
    #[gpui::test]
    fn the_views_button_is_lit_on_its_owner_only_and_moves_the_list_there(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        // Reply 2 goes on with 3 -> 4; user 5 off reply 2 is branch window 5.
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.nodes.extend([
                node(3, Some(2), Role::User),
                node(4, Some(3), Role::Assistant),
                node(5, Some(2), Role::User),
            ]);
            l.model.toggle_collection();
            l.dirty = true;
        });
        redraw(cx);
        let lit = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: WinId| {
            wb.update(cx, |t, cx| {
                let l = t.live_ref().unwrap();
                t.fan_buttons(l, id, Side::Left, cx)[1].lit
            })
        };
        let owner = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| t.views_owner())
        };
        assert_eq!(owner(&wb, cx), Some(1));
        assert!(lit(&wb, cx, 1));
        assert!(!lit(&wb, cx, 5), "another window's list");
        wb.update_in(cx, |t, w, cx| t.ring_collection(5, w, cx));
        redraw(cx);
        assert_eq!(owner(&wb, cx), Some(5), "the list moved to the branch");
        assert!(lit(&wb, cx, 5) && !lit(&wb, cx, 1));
        wb.update_in(cx, |t, w, cx| t.ring_collection(5, w, cx));
        redraw(cx);
        assert_eq!(owner(&wb, cx), None, "and closes there");
    }

    /// R-C4: no fan on a window the Focus stage dimmed, nor under a modal overlay (help, the Add
    /// drawer, the chat switcher); an open fan closes when one shows.
    #[gpui::test]
    fn no_fan_on_a_dimmed_window_or_under_a_modal_overlay(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.nodes.extend([
                node(3, Some(2), Role::User),
                node(4, Some(3), Role::Assistant),
                node(5, Some(2), Role::User),
            ]);
            l.dirty = true;
        });
        redraw(cx);
        let fans = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
            let mut w: Vec<WinId> = wb.read_with(cx, |t, _| {
                t.allowed_fans().iter().map(|((w, _), _)| *w).collect()
            });
            w.dedup();
            w
        };
        assert_eq!(fans(&wb, cx), [1, 5], "the chat and its branch");
        wb.update(cx, |t, cx| {
            t.toggle(crate::app::workbench::Toggle::Focus, cx)
        });
        redraw(cx);
        assert_eq!(fans(&wb, cx), [1], "the dimmed branch has none");
        wb.update(cx, |t, cx| {
            t.toggle(crate::app::workbench::Toggle::Focus, cx)
        });
        redraw(cx);

        open_left(&wb, cx);
        wb.update(cx, |t, _| t.live_mut().unwrap().model.help = true);
        redraw(cx);
        assert_eq!(shown(&wb, cx), None, "help closed the open fan");
        assert!(fans(&wb, cx).is_empty());
        wb.update(cx, |t, _| t.live_mut().unwrap().model.help = false);
        type Open = fn(&mut Workbench, bool);
        let overlays: [(&str, Open); 4] = [
            ("Add drawer", |t, on| t.add_open = on),
            ("switcher", |t, on| t.switcher = on.then_some(0)),
            ("controls popover", |t, on| {
                t.controls.open = on.then_some((crate::app::ui_state::Menu::Model, 1))
            }),
            ("splash", |t, on| {
                t.splash = on.then(crate::chat::live::Splash::new)
            }),
        ];
        for (what, set) in overlays {
            wb.update(cx, |t, _| set(t, true));
            assert!(fans(&wb, cx).is_empty(), "{what}");
            wb.update(cx, |t, _| set(t, false));
        }
        assert_eq!(fans(&wb, cx), [1, 5]);
    }

    /// R-C4: a fan button's title is its hover tooltip (the buttons have no labels).
    #[gpui::test]
    fn a_fan_buttons_title_shows_as_its_tooltip(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            // Reply 2 goes on in 3 and branches into window 5: the chat's one child.
            l.model.nodes.extend([
                node(3, Some(2), Role::User),
                node(4, Some(3), Role::Assistant),
                node(5, Some(2), Role::User),
            ]);
            l.dirty = true;
        });
        redraw(cx);
        open_left(&wb, cx);
        assert!(hover_shows(cx, "radial-views", "text-tip: Views"));
        assert!(hover_shows(cx, "radial-history", "text-tip: btw history"));
        rest_in_zone(&wb, cx, Side::Right);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(FAN_OPEN_DELAY_MS + 10));
        cx.run_until_parked();
        settle(cx);
        assert!(hover_shows(cx, "radial-branch", "text-tip: New branch"));
        assert!(hover_shows(
            cx,
            "radial-kids",
            "text-tip: Hide all children"
        ));
        wb.update(cx, |t, cx| t.toggle_kids(1, cx));
        redraw(cx);
        assert!(hover_shows(
            cx,
            "radial-kids",
            "text-tip: Show all children"
        ));
    }

    /// Rest the pointer on fan button `id` (after a step off the fan, which hides the last tip,
    /// and straight back, before the fan's linger ends) until its tooltip shows; true when the
    /// tooltip `tip` (`text_tip`'s selector: `text-tip: <text>`) has been drawn. gpui never
    /// forgets a debug selector, so each `tip` is asked for when it is drawn the first time.
    fn hover_shows(cx: &mut VisualTestContext, id: &'static str, tip: &'static str) -> bool {
        let b = cx.debug_bounds(id).expect("button drawn");
        assert!(cx.debug_bounds(tip).is_none(), "{tip}: not drawn yet");
        cx.simulate_mouse_move(point(px(1500.), px(40.)), None, Modifiers::none());
        // A shown tooltip finds itself unhovered in a frame's prepaint and hides in the next.
        redraw(cx);
        redraw(cx);
        cx.simulate_mouse_move(b.center(), None, Modifiers::none());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
        cx.run_until_parked();
        redraw(cx);
        cx.debug_bounds(tip).is_some()
    }

    #[gpui::test]
    fn clicking_views_opens_the_list_and_the_left_fan_goes(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        open_left(&wb, cx);
        let v = cx.debug_bounds("radial-views").expect("Views drawn");
        cx.simulate_click(v.center(), Modifiers::none());
        assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open()));
        redraw(cx);
        assert_eq!(shown(&wb, cx), None, "the fan took itself away");
        assert_eq!(
            wb.read_with(cx, |t, _| t.radial.fan.closing()),
            [(1, Side::Left)],
            "and plays its close"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(FAN_REMOVE_MS + 10));
        cx.run_until_parked();
        redraw(cx);
        assert_eq!(wb.read_with(cx, |t, _| t.radial.fan.closing()), []);
        // With the list open the left zone opens nothing.
        rest_in_zone(&wb, cx, Side::Left);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(FAN_OPEN_DELAY_MS + 10));
        cx.run_until_parked();
        assert_eq!(shown(&wb, cx), None);
    }

    /// R-A6: full screen shuts the open btw panel and hands the keys back to the canvas.
    #[gpui::test]
    fn expanding_shuts_the_btw_panel_and_the_canvas_takes_the_keys(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        cx.simulate_keystrokes("B");
        redraw(cx);
        assert!(cx.debug_bounds("btw-panel").is_some());
        let canvas_keys = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
            cx.update(|w, cx| wb.read(cx).focus.is_focused(w))
        };
        assert!(!canvas_keys(&wb, cx), "the btw box has the keys");
        wb.update_in(cx, |t, w, cx| t.toggle_expand(1, w, cx));
        redraw(cx);
        assert!(wb.read_with(cx, |t, _| t.btw.panel.is_none()));
        assert!(canvas_keys(&wb, cx), "the canvas has the keys back");
    }

    #[gpui::test]
    fn no_fan_opens_while_a_chat_is_expanded(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        wb.update_in(cx, |t, w, cx| t.toggle_expand(1, w, cx));
        redraw(cx);
        for side in [Side::Left, Side::Right] {
            rest_in_zone(&wb, cx, side);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(FAN_OPEN_DELAY_MS + 10));
            cx.run_until_parked();
            assert_eq!(shown(&wb, cx), None, "{side:?}");
        }
    }

    /// C28 (artifact `ok()`: `!box.before`, IX 3218; owner plan C12 for the left popups): in
    /// full screen no fan opens, and neither left popup (btw panel, Views list) opens from its
    /// key; put back, both keys work again.
    #[gpui::test]
    fn no_left_popup_opens_while_a_chat_is_expanded(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        wb.update_in(cx, |t, w, cx| t.toggle_expand(1, w, cx));
        redraw(cx);
        cx.simulate_keystrokes("B");
        redraw(cx);
        assert!(cx.debug_bounds("btw-panel").is_none(), "no btw panel");
        let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
        assert!(!status.starts_with("btw"), "no btw status: {status}");
        cx.simulate_keystrokes("escape a");
        redraw(cx);
        assert!(cx.debug_bounds("views-panel").is_none(), "no Views list");
        assert!(wb.read_with(cx, |t, _| t.views_owner().is_none()));
        wb.update_in(cx, |t, w, cx| t.toggle_expand(1, w, cx));
        redraw(cx);
        cx.simulate_keystrokes("B");
        redraw(cx);
        assert!(
            cx.debug_bounds("btw-panel").is_some(),
            "put back: the btw panel opens"
        );
        cx.simulate_keystrokes("escape a");
        redraw(cx);
        assert!(
            cx.debug_bounds("views-panel").is_some(),
            "and the Views list"
        );
    }

    #[gpui::test]
    fn b_opens_the_btw_panel_whose_box_asks_and_esc_hides_it(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        cx.simulate_keystrokes("B");
        redraw(cx);
        assert!(cx.debug_bounds("btw-panel").is_some(), "panel drawn");
        assert!(
            wb.update_in(cx, |t, w, cx| t.btw_focused(w, cx)),
            "its box has the keys"
        );
        cx.simulate_input("what is two plus two");
        cx.simulate_keystrokes("enter");
        let calls = sent(&wb, cx);
        assert!(
            matches!(&calls[..], [Call::AsideAsk { node_id: 2, prompt }] if prompt == "what is two plus two"),
            "{calls:?}"
        );
        let composer = wb.read_with(cx, |t, _| t.input.clone());
        assert_eq!(
            composer.read_with(cx, |i, _| i.content.to_string()),
            "",
            "nothing in the chat"
        );
        // The answer shows in the panel; Pin to View makes a note View.
        let mut a = aside(7);
        a.question = "what is two plus two".into();
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.asides.insert(0, a);
            l.dirty = true;
        });
        redraw(cx);
        let pin = cx
            .debug_bounds("btw-pin")
            .expect("pin shown when done")
            .center();
        cx.simulate_click(pin, Modifiers::none());
        let calls = sent(&wb, cx);
        assert!(
            matches!(&calls[..], [Call::ViewCreate { node_id: Some(2), item, .. }]
                if item.text.as_deref() == Some("what is two plus two\n\nbecause")),
            "{calls:?}"
        );
        cx.simulate_keystrokes("escape");
        assert!(
            wb.read_with(cx, |t, _| t.btw.panel.is_none()),
            "Esc hides it"
        );
    }

    #[gpui::test]
    fn the_clock_in_the_panel_head_switches_between_the_box_and_the_history(
        cx: &mut TestAppContext,
    ) {
        let (wb, cx) = open(cx);
        wb.update(cx, |t, _| t.live_mut().unwrap().model.asides.push(aside(7)));
        cx.simulate_keystrokes("B");
        redraw(cx);
        let mode = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.btw_mode())
        };
        assert_eq!(mode(&wb, cx), Some(crate::state::BtwMode::Ask));
        let clock = cx
            .debug_bounds("btw-history")
            .expect("clock drawn")
            .center();
        cx.simulate_click(clock, Modifiers::none());
        redraw(cx);
        assert_eq!(
            mode(&wb, cx),
            Some(crate::state::BtwMode::History { open: None })
        );
        assert!(cx.debug_bounds("btw-row-7").is_some(), "the list is drawn");
        let clock = cx
            .debug_bounds("btw-history")
            .expect("clock drawn")
            .center();
        cx.simulate_click(clock, Modifiers::none());
        assert_eq!(mode(&wb, cx), Some(crate::state::BtwMode::Ask));
    }

    #[gpui::test]
    fn a_refused_btw_goes_back_into_its_box_not_into_the_chat_composer(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        cx.simulate_keystrokes("B");
        redraw(cx);
        cx.simulate_input("fourth question");
        cx.simulate_keystrokes("enter");
        let calls = sent(&wb, cx);
        // The daemon refuses it (`busy`: three btws already run).
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.on_response(
                &calls[0],
                Err(clerse_protocol::RpcError::new(
                    clerse_protocol::ErrorCode::Busy,
                    "3 btws run",
                )),
            );
            l.dirty = true;
        });
        redraw(cx);
        let composer = wb.read_with(cx, |t, _| t.input.clone());
        assert_eq!(composer.read_with(cx, |i, _| i.content.to_string()), "");
        let (asked, text) = wb.read_with(cx, |t, cx| {
            let p = t.btw.panel.as_ref().unwrap();
            (p.asked.clone(), p.input.read(cx).content.to_string())
        });
        assert_eq!(asked, None, "the box is back, not \"asking…\"");
        assert_eq!(text, "fourth question");
    }

    #[gpui::test]
    fn the_btw_box_lets_go_of_the_keys_when_the_hub_shows(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        cx.simulate_keystrokes("B");
        redraw(cx);
        assert!(wb.update_in(cx, |t, w, cx| t.btw_focused(w, cx)));
        // The crumb's workspace name (or tab) opens the Hub while the box has the focus.
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.view = crate::state::View::Menu;
            l.dirty = true;
        });
        redraw(cx);
        assert!(!wb.update_in(cx, |t, w, cx| t.btw_focused(w, cx)));
        // Rewritten (H3): Esc never leaves the Hub; with nothing there to take back it does
        // nothing, and it does not reach the unseen panel either. Tab leaves.
        cx.simulate_keystrokes("escape");
        redraw(cx);
        assert_eq!(
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.view),
            crate::state::View::Menu,
            "Esc acts in the Hub, not on the unseen panel"
        );
        assert!(wb.read_with(cx, |t, _| t.btw.panel.is_some()));
        cx.simulate_keystrokes("tab");
        assert_eq!(
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.view),
            crate::state::View::Canvas
        );
        // A closed chat takes its panel with it.
        cx.simulate_keystrokes("B");
        redraw(cx);
        assert!(wb.read_with(cx, |t, _| t.btw.panel.is_some()));
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let root = l
                .model
                .nodes
                .iter_mut()
                .find(|n| n.parent_id.is_none())
                .unwrap();
            root.content.off_canvas = true;
            l.dirty = true;
        });
        redraw(cx);
        assert!(wb.read_with(cx, |t, _| t.btw.panel.is_none()));
    }

    #[gpui::test]
    fn a_history_row_opens_and_delete_is_undone_with_u(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        wb.update(cx, |t, _| t.live_mut().unwrap().model.asides.push(aside(7)));
        cx.simulate_keystrokes("ctrl-b");
        redraw(cx);
        let row = cx.debug_bounds("btw-row-7").expect("row drawn").center();
        cx.simulate_click(row, Modifiers::none());
        redraw(cx);
        let del = cx.debug_bounds("btw-delete").expect("detail open").center();
        cx.simulate_click(del, Modifiers::none());
        assert_eq!(
            sent(&wb, cx),
            vec![Call::AsideDelete { aside_id: 7 }],
            "no confirm"
        );
        cx.simulate_keystrokes("u");
        assert_eq!(sent(&wb, cx), vec![Call::AsideRestore { aside_id: 7 }]);
    }

    /// F verify4 14: Turn into branch closes the history (the camera goes to the branch).
    #[gpui::test]
    fn turn_into_branch_closes_the_btw_history(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        wb.update(cx, |t, _| {
            t.live_mut().unwrap().model.asides.push(aside(7));
            t.camera.pan.x += 400.; // room for the history left of the chat
        });
        cx.simulate_keystrokes("ctrl-b");
        redraw(cx);
        let row = cx.debug_bounds("btw-row-7").expect("row drawn").center();
        cx.simulate_click(row, Modifiers::none());
        redraw(cx);
        let b = (cx.debug_bounds("btw-turn-branch"))
            .expect("detail open")
            .center();
        cx.simulate_click(b, Modifiers::none());
        assert_eq!(sent(&wb, cx), vec![Call::AsideBranch { aside_id: 7 }]);
        assert_eq!(
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.btw_mode()),
            None
        );
    }

    #[gpui::test]
    fn x_hides_every_child_and_shows_them_again(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        wb.update(cx, |t, _| {
            t.scene.links.push(Link {
                kind: LinkKind::Branch,
                from_win: 1,
                from_item: 0,
                from_attachment: None,
                to_win: 42,
            })
        });
        wb.update_in(cx, |t, _, cx| t.toggle_kids(1, cx));
        // 42 is not a scene window, so `sync` drops it again: only the bookkeeping is checked.
        assert!(wb.read_with(cx, |t, _| t.radial.kids.contains_key(&1)));
        wb.update_in(cx, |t, _, cx| t.toggle_kids(1, cx));
        assert!(wb.read_with(cx, |t, _| !t.radial.kids.contains_key(&1)
            && !t.hidden.contains(&42)));
        let _ = MouseButton::Left;
    }

    /// C28 (artifact "hide all children" / "show all children"): each is one undo step, and
    /// `u` / `ctrl-r` put back exactly what it hid or showed. Driven by the real keys (`X`, `u`,
    /// `ctrl-r`), so their routing to the workbench's hidden set is covered too (R-A8).
    #[gpui::test]
    fn hiding_and_showing_children_are_undo_steps(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        // A branch off node 2: window 3 hangs off the chat.
        wb.update(cx, |t, cx| {
            let l = t.live_mut().unwrap();
            let made = Call::BranchCreate {
                project_id: 1,
                parent_id: Some(2),
            };
            l.model
                .on_response(&made, Ok(json!(node(3, Some(2), Role::User))));
            // Back on the chat (a new branch's keys go to its composer).
            l.model.select(Some(2));
            l.dirty = true;
            cx.notify();
        });
        cx.run_until_parked();
        let kids = wb.read_with(cx, |t, _| descendants(&t.scene, 1));
        assert!(!kids.is_empty(), "the fixture has a branch");
        let hidden = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| {
                let mut h: Vec<WinId> = t.hidden.iter().copied().collect();
                h.sort();
                h
            })
        };
        // The canvas takes the keys (the new branch focused its composer).
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        sent(&wb, cx);
        let key = |cx: &mut VisualTestContext, k: &str| {
            cx.simulate_keystrokes(k);
            cx.update(|w, _| w.refresh());
            cx.run_until_parked();
            let calls = sent(&wb, cx);
            assert!(calls.is_empty(), "{k}: no daemon call: {calls:?}");
        };
        key(cx, "X");
        assert_eq!(hidden(cx), kids);
        key(cx, "u");
        assert_eq!(hidden(cx), Vec::<WinId>::new());
        assert!(wb.read_with(cx, |t, _| !t.radial.kids.contains_key(&1)));
        key(cx, "ctrl-r");
        assert_eq!(hidden(cx), kids);
        // Show them again: also one step, undone by hiding them again.
        key(cx, "X");
        assert_eq!(hidden(cx), Vec::<WinId>::new());
        key(cx, "u");
        assert_eq!(hidden(cx), kids);
        assert_eq!(
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone()),
            "undid show all children"
        );
    }
}
