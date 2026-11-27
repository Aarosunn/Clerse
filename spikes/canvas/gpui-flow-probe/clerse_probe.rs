//! Clerse canvas spike: is a gpui-flow node usable as a full interactive window?
use std::{cell::RefCell, rc::Rc};

use gpui::{
    Bounds, Context, Entity, FocusHandle, IntoElement, Modifiers, MouseButton, Pixels, Render,
    ScrollDelta, ScrollHandle, ScrollWheelEvent, TestAppContext, TouchPhase, VisualTestContext,
    Window, canvas, div, point, prelude::*, px,
};
use gpui_flow::*;

type Probe = Rc<RefCell<Option<Bounds<Pixels>>>>;

/// A node body: own entity, own focus handle, own vertically scrolling body.
struct NodeView {
    focus: FocusHandle,
    scroll: ScrollHandle,
    body: Probe,
}

impl Render for NodeView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let body = self.body.clone();
        div()
            .w(px(300.))
            .h(px(240.))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("body")
                    .relative()
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        canvas(move |b, _, _| *body.borrow_mut() = Some(b), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .children((0..40).map(|i| div().h(px(20.)).child(format!("line {i}")))),
            )
            .child(div().id("input").h(px(30.)).track_focus(&self.focus).child("reply"))
    }
}

struct Root(Entity<FlowGraph>);
impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

#[gpui::test]
fn node_as_window(cx: &mut TestAppContext) {
    let probe: Probe = Rc::default();
    let (state, node, cx) = {
        let probe = probe.clone();
        let mut out = None;
        let (_, vcx) = cx.add_window_view(|_, cx| {
            let node = cx.new(|cx| NodeView { focus: cx.focus_handle(), scroll: ScrollHandle::new(), body: probe });
            let state = cx.new(|_| {
                let mut n = FlowNode::new("a", 100., 100.);
                n.node_type = Some("win".into());
                FlowState::new(vec![n], vec![])
            });
            let view = node.clone();
            let graph = cx.new(|cx| {
                FlowGraph::new(state.clone(), cx)
                    .no_node_chrome()
                    .node_renderer("win", move |_, _, _| view.clone().into_any_element())
            });
            out = Some((state, node));
            Root(graph)
        });
        let (s, n) = out.unwrap();
        (s, n, vcx)
    };
    cx.run_until_parked();
    let body = probe.borrow().expect("node body painted");
    let vp = |cx: &mut VisualTestContext| state.read_with(cx, |s, _| (s.viewport.x, s.viewport.y, s.viewport.zoom));
    let pos = |cx: &mut VisualTestContext| state.read_with(cx, |s, _| (s.nodes[0].position.x, s.nodes[0].position.y));

    // 1. Wheel over the node body.
    let v0 = vp(cx);
    cx.simulate_event(ScrollWheelEvent {
        position: body.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
    });
    let scrolled = node.read_with(cx, |n, _| n.scroll.offset().y);
    let v1 = vp(cx);
    eprintln!("WHEEL over node: body offset {scrolled:?}, viewport {v0:?} -> {v1:?}");

    // 2. Press inside the node's input and move: text-selection gesture.
    let p0 = pos(cx);
    let body = probe.borrow().unwrap(); // re-read: the wheel panned the viewport
    // The probe is inside the scrolled body, so undo the scroll to find the visible bottom.
    let at = point(body.left() + px(40.), body.bottom() - scrolled + px(15.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at + point(px(50.), px(0.)), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at + point(px(50.), px(0.)), MouseButton::Left, Modifiers::default());
    let focused = cx.update(|w, cx| node.read(cx).focus.is_focused(w));
    eprintln!("DRAG in input at {at:?} (body {body:?}): focused={focused}, node position {p0:?} -> {:?}", pos(cx));
    let at2 = body.center();
    cx.simulate_mouse_down(at2, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at2 + point(px(10.), px(0.)), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at2 + point(px(50.), px(0.)), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at2 + point(px(50.), px(0.)), MouseButton::Left, Modifiers::default());
    eprintln!("DRAG in body: node position -> {:?}, viewport {:?}", pos(cx), vp(cx));

    // 3. Zoom to 0.5: does node content scale?
    let w0 = probe.borrow().unwrap().size.width;
    state.update(cx, |s, _| s.viewport.zoom = 0.5);
    cx.run_until_parked();
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    eprintln!("ZOOM 1.0 -> 0.5: node body width {w0:?} -> {:?}", probe.borrow().unwrap().size.width);
}
