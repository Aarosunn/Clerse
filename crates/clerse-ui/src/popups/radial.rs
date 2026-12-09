//! Hover radials (V010-SPEC 7), impls on the workbench. After 200 ms of hover in a
//! 28 px zone just outside a chat's (or a branch's) left or right edge, a half-ring grows out of
//! that edge. Left: btw history (toggles its window) + the collection panel (`a`). Right: New
//! branch (`b`) + hide / show all children (`X`). Only the selected chat and its branches have
//! rings; none on a folded window, or on the left while the btw panel covers that edge.
//! Keys for the rest: `ctrl-b` btw history, `B` the btw panel (`H` would be `h`, the pan).
//!
//! "Children" are the windows reached through the window's links (branches and Views); hiding
//! puts them in the workbench's `hidden` set, so each keeps its own open / folded state and
//! comes back as it was.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use clerse_protocol::NodeId;
use clerse_theme::Icon;
use clerse_theme::components::{self as ui, RingButton};
use clerse_theme::shapes::Side;
use clerse_theme::tokens::*;
use gpui::{AnyElement, App, Context, IntoElement, ParentElement, Pixels, Point, Styled, Window};

use crate::app::workbench::Workbench;
use crate::btw::{pick_node, root_of};
use crate::canvas::scene::{Rect, Scene, TabStatus, WinId, WinKind};
use crate::state::Mode;

#[derive(Default)]
pub(crate) struct Radial {
    /// The zone the pointer rests in; it opens `RADIAL_DELAY_MS` later if still there.
    hover: Option<(WinId, Side)>,
    /// The open ring.
    pub shown: Option<(WinId, Side)>,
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

/// The ring box beside `r` on `side` (world units).
pub(crate) fn ring_rect(r: Rect, side: Side) -> Rect {
    let (rw, rh) = ui::ring_size();
    Rect {
        x: match side {
            Side::Left => r.x - rw,
            Side::Right => r.x + r.w,
        },
        y: r.y + r.h / 2. - rh / 2.,
        w: rw,
        h: rh,
    }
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

/// The rect the rings of `r` hang off, given the canvas's left edge `left` (world units): `r`
/// itself, or, when its left zone and ring would sit under the rail (a window at the canvas's
/// left edge), `r` with its left edge moved right until they fit inside the canvas (they then
/// overlap the window's left strip). Its right edge never moves.
pub(crate) fn fit_left(r: Rect, left: f32) -> Rect {
    let room = ui::ring_size().0.max(RADIAL_ZONE_GAP + RADIAL_ZONE);
    let x = (left + room).clamp(r.x, r.x + r.w);
    Rect {
        x,
        w: r.w - (x - r.x),
        ..r
    }
}

fn inside(r: Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 <= r.x + r.w && p.1 >= r.y && p.1 <= r.y + r.h
}

// ---------------------------------------------------------------- hover

impl Workbench {
    /// Windows that may show rings: live, on the canvas in Normal mode or while a request waits
    /// (request mode: the rings are mouse only, and y / a / n still answer only the drawn card,
    /// `Model::key_modal`), thread windows of the selected chat that are not folded.
    fn ring_windows(&self) -> Vec<(WinId, Rect)> {
        let Some(l) = self.live_ref() else {
            return vec![];
        };
        if !self.on_canvas() || !matches!(l.model.mode, Mode::Normal | Mode::Modal) {
            return vec![];
        }
        let Some(chat) = l.model.selected.map(|s| root_of(&l.model.nodes, s)) else {
            return vec![];
        };
        let rects = crate::canvas::select::drawn_rects(&self.scene, &self.hidden);
        // The canvas's left edge (the rail's right edge) in world units.
        let left =
            (crate::canvas::fit::canvas_rect(0., 0.).x - self.camera.pan.x) / self.camera.zoom;
        rects
            .into_iter()
            .map(|(id, r)| (id, fit_left(r, left)))
            .filter(|(id, _)| {
                self.scene
                    .windows
                    .iter()
                    .any(|w| w.id == *id && w.kind == WinKind::Thread && !w.folded)
                    && root_of(&l.model.nodes, *id as NodeId) == chat
            })
            .collect()
    }

    fn world_point(&self, p: Point<Pixels>) -> (f32, f32) {
        let z = self.camera.zoom;
        (
            (f32::from(p.x) - self.camera.pan.x) / z,
            (f32::from(p.y) - self.camera.pan.y) / z,
        )
    }

    /// The pointer moved over bare canvas (`pressed` = a button is held: no rings then).
    pub(crate) fn radial_move(&mut self, at: Point<Pixels>, pressed: bool, cx: &mut Context<Self>) {
        let wins = if pressed { vec![] } else { self.ring_windows() };
        let p = self.world_point(at);
        let panel = self.btw.panel.as_ref().map(|b| b.win);
        let hit = wins.iter().find_map(|&(id, r)| {
            [Side::Left, Side::Right]
                .into_iter()
                .filter(|s| !(*s == Side::Left && panel == Some(id)))
                .find(|s| inside(zone_rect(r, *s), p))
                .map(|s| (id, s))
        });
        // The open ring stays while the pointer is on its zone or on the ring itself.
        if let Some((id, s)) = self.radial.shown {
            let keep = wins
                .iter()
                .find(|(w, _)| *w == id)
                .is_some_and(|(_, r)| inside(ring_rect(*r, s), p) || inside(zone_rect(*r, s), p));
            if keep {
                self.radial.hover = None;
                return;
            }
            self.radial.shown = None;
            cx.notify();
        }
        if hit == self.radial.hover {
            return;
        }
        self.radial.hover = hit;
        let Some(z) = hit else { return };
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(RADIAL_DELAY_MS))
                .await;
            this.update(cx, |t, cx| {
                if t.radial.hover == Some(z) {
                    t.radial.hover = None;
                    t.radial.shown = Some(z);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Any pointer move while a ring is open, wherever it lands (occluding chrome hides canvas
    /// moves, and the ring's own hover never fires if it opened under a still pointer): close
    /// the ring once the pointer is off both it and its zone.
    fn ring_move(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((id, s)) = self.radial.shown else {
            return;
        };
        let p = self.world_point(at);
        let keep = self
            .ring_windows()
            .iter()
            .any(|(w, r)| *w == id && (inside(ring_rect(*r, s), p) || inside(zone_rect(*r, s), p)));
        if !keep {
            self.radial.shown = None;
            cx.notify();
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

    /// Left ring / `a`: the collection panel (`views_list` draws it from `Model::left_popup`).
    fn ring_collection(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        self.ring_select(win);
        self.with_live(window, cx, |l| l.model.toggle_collection());
    }

    /// Right ring / `X`: hide every child of `win`, or show the ones it hid.
    pub(crate) fn toggle_kids(&mut self, win: WinId, cx: &mut Context<Self>) {
        match self.radial.kids.remove(&win) {
            Some(back) => {
                for id in back {
                    self.hidden.remove(&id);
                }
            }
            None => {
                let hide: Vec<WinId> = descendants(&self.scene, win)
                    .into_iter()
                    .filter(|id| !self.hidden.contains(id))
                    .collect();
                if hide.is_empty() {
                    return;
                }
                self.hidden.extend(hide.iter().copied());
                self.radial.kids.insert(win, hide);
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

    /// The open ring, in world units (the caller zooms and pans it).
    pub(crate) fn radial_items(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some((id, side)) = self.radial.shown else {
            return vec![];
        };
        let Some((_, r)) = self.ring_windows().into_iter().find(|(w, _)| *w == id) else {
            return vec![];
        };
        let Some(l) = self.live_ref() else {
            return vec![];
        };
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
        let root = root_of(&l.model.nodes, id as NodeId);
        let buttons = match side {
            Side::Left => {
                let btws =
                    crate::btw::window_asides(&l.model.nodes, &l.win_of_node, &l.model.asides, id)
                        .len();
                let views = (l.model.views.iter())
                    .filter(|v| {
                        v.node_id
                            .is_some_and(|n| root_of(&l.model.nodes, n) == root)
                    })
                    .count();
                vec![
                    RingButton {
                        id: "radial-history".into(),
                        icon: Icon::History,
                        label: "btw history".into(),
                        lit: self.btw.panel.as_ref().is_some_and(|p| p.win == id)
                            && matches!(
                                l.model.btw_mode(),
                                Some(crate::state::BtwMode::History { .. })
                            ),
                        badge: (btws > 0).then_some((btws, false)),
                        on_click: act(|t, w, win, cx| t.toggle_btw_history(w, win, cx)),
                    },
                    RingButton {
                        id: "radial-views".into(),
                        icon: Icon::ViewsPanel,
                        label: "Views".into(),
                        lit: l.model.views_open(),
                        badge: (views > 0).then_some((views, false)),
                        on_click: act(|t, w, win, cx| t.ring_collection(w, win, cx)),
                    },
                ]
            }
            Side::Right => {
                let hidden = self.radial.kids.contains_key(&id);
                let kids = descendants(&self.scene, id);
                let waiting = kids.iter().any(|k| {
                    (self.scene.windows.iter())
                        .any(|w| w.id == *k && w.status == TabStatus::Waiting)
                });
                vec![
                    RingButton {
                        id: "radial-branch".into(),
                        icon: Icon::GitBranchPlus,
                        label: "New branch".into(),
                        lit: false,
                        badge: None,
                        on_click: act(|t, w, win, cx| t.ring_branch(w, win, cx)),
                    },
                    RingButton {
                        id: "radial-kids".into(),
                        icon: if hidden { Icon::EyeOff } else { Icon::Eye },
                        label: if hidden {
                            "Show all children"
                        } else {
                            "Hide all children"
                        }
                        .into(),
                        lit: hidden,
                        badge: (!kids.is_empty()).then_some((kids.len(), waiting)),
                        on_click: act(|t, w, _, cx| t.toggle_kids(w, cx)),
                    },
                ]
            }
        };
        // Closing follows every pointer move in the window (`ring_move`), not the ring's hover.
        let ring = ui::half_ring(side, buttons, ("radial", id), Rc::new(|_, _, _| {}));
        let follow = gpui::canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let this = this.clone();
                window.on_mouse_event(move |e: &gpui::MouseMoveEvent, _, _, cx| {
                    this.update(cx, |t, cx| t.ring_move(e.position, cx)).ok();
                });
            },
        )
        .absolute()
        .size_full();
        let rr = ring_rect(r, side);
        let x = match side {
            Side::Left => rr.x + rr.w - ui::ring_box_w(),
            Side::Right => rr.x,
        };
        vec![
            gpui::div()
                .absolute()
                .left(u(x))
                .top(u(rr.y))
                .w(u(ui::ring_box_w()))
                .h(u(rr.h))
                .child(follow)
                .child(ring)
                .into_any_element(),
        ]
    }
}

// ---------------------------------------------------------------- the layer

impl Workbench {
    /// The btw panel, the btw history and the open ring as one canvas layer: world units under
    /// the canvas zoom and pan (like the windows), clipped to the canvas, under the clay frame.
    pub(crate) fn side_layer(
        &self,
        c: Rect,
        rects: &[(WinId, Rect)],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut items = self.btw_items(rects, window, cx);
        items.extend(self.radial_items(cx));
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

    #[test]
    fn the_zone_sits_outside_the_edge_and_inside_the_ring() {
        let r = Rect {
            x: 100.,
            y: 0.,
            w: 400.,
            h: 400.,
        };
        for s in [Side::Left, Side::Right] {
            let (z, ring) = (zone_rect(r, s), ring_rect(r, s));
            assert!(z.x >= ring.x && z.x + z.w <= ring.x + ring.w, "{s:?}");
            assert!(
                z.x + z.w <= r.x || z.x >= r.x + r.w,
                "{s:?}: outside the window"
            );
            assert_eq!(ring.y + ring.h / 2., 200., "centred on the edge");
        }
    }

    #[test]
    fn a_window_at_the_canvas_left_edge_keeps_its_left_ring_inside() {
        let r = Rect {
            x: 100.,
            y: 0.,
            w: 400.,
            h: 400.,
        };
        assert_eq!(fit_left(r, 0.), r, "room to its left: unchanged");
        let f = fit_left(r, 90.);
        for rr in [zone_rect(f, Side::Left), ring_rect(f, Side::Left)] {
            assert!(rr.x >= 90., "{rr:?}");
        }
        assert!(f.x - ui::ring_size().0 >= 90., "the ring itself");
        assert_eq!(f.x + f.w, r.x + r.w, "the right edge stays");
        assert_eq!((f.y, f.h), (r.y, r.h));
    }

    // ---------------------------------------------------------------- through gpui

    use crate::state::Model;
    use crate::state::tests::node;
    use clerse_protocol::{Aside, Call, NodeContent, NodeStatus, Project, Role, ViewTab};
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
    fn a_ring_opens_after_200_ms_in_the_zone_and_its_buttons_act(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        rest_in_zone(&wb, cx, Side::Right);
        assert_eq!(wb.read_with(cx, |t, _| t.radial.shown), None, "not at once");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(RADIAL_DELAY_MS + 10));
        cx.run_until_parked();
        assert_eq!(
            wb.read_with(cx, |t, _| t.radial.shown),
            Some((1, Side::Right))
        );
        redraw(cx);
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
        // Moving off the zone and the ring onto bare canvas closes it.
        let r = chat_rect(&wb, cx);
        let far = screen(&wb, cx, (r.x + r.w + 300., r.y + r.h / 2.));
        cx.simulate_mouse_move(far, None, Modifiers::none());
        assert_eq!(wb.read_with(cx, |t, _| t.radial.shown), None);
    }

    #[gpui::test]
    fn a_ring_still_opens_while_a_request_waits(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        wb.update(cx, |t, _| t.live_mut().unwrap().model.mode = Mode::Modal);
        rest_in_zone(&wb, cx, Side::Right);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(RADIAL_DELAY_MS + 10));
        cx.run_until_parked();
        assert_eq!(
            wb.read_with(cx, |t, _| t.radial.shown),
            Some((1, Side::Right))
        );
    }

    #[gpui::test]
    fn the_left_ring_toggles_the_collection_panel_and_the_btw_history(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        rest_in_zone(&wb, cx, Side::Left);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(RADIAL_DELAY_MS + 10));
        cx.run_until_parked();
        redraw(cx);
        let v = cx
            .debug_bounds("radial-views")
            .expect("Views drawn")
            .center();
        cx.simulate_click(v, Modifiers::none());
        assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open()));
        redraw(cx);
        let h = cx
            .debug_bounds("radial-history")
            .expect("history drawn")
            .center();
        cx.simulate_click(h, Modifiers::none());
        assert_eq!(
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.btw_mode()),
            Some(crate::state::BtwMode::History { open: None })
        );
        // They share the spot left of the chat: the history closed the panel.
        assert!(!wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open()));
    }

    /// W verify4 27ring: a chat at the canvas's left edge still has a reachable left ring: its
    /// zone and buttons sit right of the rail, and a click on a button acts.
    #[gpui::test]
    fn a_chat_at_the_canvas_left_edge_has_a_reachable_left_ring(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        // Pan so the chat's left edge sits 10 px right of the rail.
        let r = chat_rect(&wb, cx);
        let rail = crate::canvas::fit::canvas_rect(0., 0.).x;
        wb.update(cx, |t, _| t.camera.pan.x = rail + 10. - r.x * t.camera.zoom);
        redraw(cx);
        let f = wb.read_with(cx, |t, _| t.ring_windows()[0].1);
        let z = zone_rect(f, Side::Left);
        let at = screen(&wb, cx, (z.x + z.w / 2., z.y + z.h / 2.));
        assert!(f32::from(at.x) > rail, "zone right of the rail: {at:?}");
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(RADIAL_DELAY_MS + 10));
        cx.run_until_parked();
        assert_eq!(shown(&wb, cx), Some((1, Side::Left)));
        redraw(cx);
        let v = cx.debug_bounds("radial-views").expect("Views drawn");
        assert!(f32::from(v.origin.x) >= rail, "{v:?}");
        cx.simulate_click(v.center(), Modifiers::none());
        assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.views_open()));
    }

    /// Rest in the left zone until the ring opens and is drawn.
    fn open_left(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
        rest_in_zone(wb, cx, Side::Left);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(RADIAL_DELAY_MS + 10));
        cx.run_until_parked();
        redraw(cx);
        assert_eq!(
            wb.read_with(cx, |t, _| t.radial.shown),
            Some((1, Side::Left))
        );
        assert!(cx.debug_bounds("radial-Left").is_some(), "ring drawn");
    }

    fn move_to(wb: &Entity<Workbench>, cx: &mut VisualTestContext, p: (f32, f32)) {
        let at = screen(wb, cx, p);
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.run_until_parked();
    }

    fn shown(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<(WinId, Side)> {
        wb.read_with(cx, |t, _| t.radial.shown)
    }

    #[gpui::test]
    fn the_left_ring_closes_however_the_pointer_leaves(cx: &mut TestAppContext) {
        let (wb, cx) = open(cx);
        let r = chat_rect(&wb, cx);
        let z = zone_rect(r, Side::Left);
        let (zx, my) = (z.x + z.w / 2., r.y + r.h / 2.);

        // Fast: one jump far left onto bare canvas.
        open_left(&wb, cx);
        move_to(&wb, cx, (r.x - 200., my));
        assert_eq!(shown(&wb, cx), None, "fast out");

        // Slow: 3 px steps left; open while on the zone or the ring, closed once past both.
        open_left(&wb, cx);
        let ring = ring_rect(r, Side::Left);
        let mut x = zx;
        while x > r.x - 200. {
            move_to(&wb, cx, (x, my));
            let on = x >= ring.x.min(z.x);
            assert_eq!(shown(&wb, cx).is_some(), on, "slow out at x={x}");
            x -= 3.;
        }

        // Across the ring itself (zone -> ring -> into the chat window).
        open_left(&wb, cx);
        move_to(&wb, cx, (r.x - 2., my));
        assert_eq!(shown(&wb, cx), Some((1, Side::Left)), "on the ring");
        move_to(&wb, cx, (r.x + 60., my));
        assert_eq!(shown(&wb, cx), None, "across the ring into the window");

        // Straight from the zone onto a window, in one move.
        open_left(&wb, cx);
        move_to(&wb, cx, (r.x + 60., my));
        assert_eq!(shown(&wb, cx), None, "zone straight onto the window");

        // Straight from the zone onto occluding chrome (the crumb), in one move: neither the
        // canvas nor the ring (which never saw the pointer enter) hears a hover change there.
        open_left(&wb, cx);
        cx.simulate_mouse_move(point(px(800.), px(40.)), None, Modifiers::none());
        cx.run_until_parked();
        assert_eq!(shown(&wb, cx), None, "zone straight onto the crumb");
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
            matches!(&calls[..], [Call::ViewCreate { node_id: Some(2), tabs, .. }]
                if matches!(&tabs[..], [ViewTab { text: Some(t), .. }] if t == "what is two plus two\n\nbecause")),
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
}
