use super::held::answer;
use super::*;
use crate::canvas::scene::Rect;
use crate::viewer::view_win;
use clerse_protocol::{Camera, CanvasLayout, Node, View};

const CARD: i64 = 1;

type Answer = (Call, serde_json::Value);

fn opened<'a>(
    nodes: &[Node],
    views: &[View],
    canvas: &CanvasLayout,
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let answers = [
        (Call::NodeList { project_id: 1 }, json!(nodes)),
        (Call::ViewList { project_id: 1 }, json!(views)),
        (Call::CanvasGet { project_id: 1 }, json!(canvas)),
    ];
    answered(&answers, cx)
}

fn answered<'a>(
    answers: &[Answer],
    cx: &'a mut TestAppContext,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let project = Project {
        id: 1,
        path: "/w".into(),
        name: "w".into(),
        ..Default::default()
    };
    let mut m = Model::new("/w");
    m.on_connected();
    m.on_response(&Call::ProjectList {}, Ok(json!([project])));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    for (call, value) in answers {
        answer(&wb, cx, call, Ok(value.clone()));
    }
    (wb, cx)
}

fn happens(wb: &Entity<Workbench>, cx: &mut VisualTestContext, ev: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(ev)));
    draw(cx);
}

fn branch_comes(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: i64, reply: i64) {
    let head = heads_branch(node(id, Some(reply), Role::User));
    happens(wb, cx, Event::NodeCreated { node: head });
}

fn card() -> View {
    let note = json!({"kind": "note", "title": "Note", "text": "a line"});
    a_view(CARD, serde_json::from_value(note).unwrap())
}

fn places(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(WinId, Rect)> {
    wb.read_with(cx, |t, _| {
        let mut all: Vec<_> = (t.scene.windows.iter()).map(|w| (w.id, w.rect)).collect();
        all.sort_by_key(|(id, _)| *id);
        all
    })
}

fn stored(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> CanvasLayout {
    let set = sent(wb, cx).into_iter().rev().find_map(|c| match c {
        Call::CanvasSet { layout, .. } => Some(layout),
        _ => None,
    });
    set.unwrap_or_default()
}

fn known(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (Vec<Node>, Vec<View>) {
    wb.read_with(cx, |t, _| {
        let m = &t.live_ref().unwrap().model;
        (m.nodes.clone(), m.views.clone())
    })
}

#[gpui::test]
fn windows_nobody_dragged_stand_where_they_were_when_the_app_opens_again(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let chat = [node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    for card_first in [false, true] {
        let (left, (nodes, views), canvas) = {
            let (wb, cx) = opened(&chat, &[], &CanvasLayout::default(), cx);
            for card_now in [card_first, !card_first] {
                match card_now {
                    true => happens(&wb, cx, Event::ViewUpdated { view: card() }),
                    false => branch_comes(&wb, cx, 3, 2),
                }
            }
            (places(&wb, cx), known(&wb, cx), stored(&wb, cx))
        };
        let ids: Vec<WinId> = left.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, [1, 3, view_win(CARD)]);
        let (wb, cx) = opened(&nodes, &views, &canvas, cx);
        assert_eq!(places(&wb, cx), left, "the card came first: {card_first}");
    }
}

fn frames(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<(i64, Rect)> {
    wb.read_with(cx, |t, _| {
        let all = &t.live_ref().unwrap().sections;
        all.iter().map(|s| (s.layout.root, s.frame())).collect()
    })
}

#[gpui::test]
fn the_first_card_after_a_start_does_not_widen_the_section(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let nodes = [
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        heads_branch(node(3, Some(2), Role::User)),
    ];
    let (wb, cx) = opened(&nodes, &[], &CanvasLayout::default(), cx);
    let before = frames(&wb, cx);
    assert_eq!(
        sections_saved(&sent(&wb, cx)).len(),
        0,
        "a start saves nothing"
    );
    happens(&wb, cx, Event::ViewUpdated { view: card() });
    assert_eq!(places(&wb, cx).len(), 3);
    assert_eq!(frames(&wb, cx), before);
    assert_eq!(sections_saved(&sent(&wb, cx)).len(), 1);
    draw(cx);
    assert_eq!(sections_saved(&sent(&wb, cx)).len(), 0, "saved once");
}

#[gpui::test]
fn chats_nobody_dragged_keep_clear_of_one_that_was_closed_and_opened(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let nodes: Vec<Node> = [1, 11, 21]
        .into_iter()
        .flat_map(|root| {
            [
                node(root, None, Role::User),
                node(root + 1, Some(root), Role::Assistant),
            ]
        })
        .collect();
    let closed = |root: i64, closed| {
        let mut node = nodes.iter().find(|n| n.id == root).unwrap().clone();
        node.content.off_canvas = closed;
        Event::NodeUpdated { node }
    };
    #[derive(Debug, Clone, Copy)]
    enum Step {
        Branch(i64),
        Close(i64),
        Open(i64),
    }
    use Step::*;
    let orders: [&[Step]; 3] = [
        &[Branch(11), Close(1), Open(1)],
        &[Close(1), Branch(11), Open(1)],
        &[Close(1), Close(11), Branch(21), Open(1), Open(11)],
    ];
    for steps in orders {
        let (wb, cx) = opened(&nodes, &[], &CanvasLayout::default(), cx);
        for step in steps {
            match *step {
                Branch(root) => branch_comes(&wb, cx, root + 2, root + 1),
                Close(root) => happens(&wb, cx, closed(root, true)),
                Open(root) => happens(&wb, cx, closed(root, false)),
            }
        }
        let all = frames(&wb, cx);
        assert_eq!(all.iter().map(|(r, _)| *r).collect::<Vec<_>>(), [1, 11, 21]);
        for (i, (a, ra)) in all.iter().enumerate() {
            for (b, rb) in &all[..i] {
                let clear = !crate::canvas::paint::intersects(*ra, *rb);
                assert!(clear, "{a} at {ra:?}, {b} at {rb:?}: {steps:?}");
            }
        }
    }
}

fn two_chats() -> [Node; 4] {
    [
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(11, None, Role::User),
        node(12, Some(11), Role::Assistant),
    ]
}

fn chat(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: WinId) -> Rect {
    let all = places(wb, cx);
    all.iter().find(|(win, _)| *win == id).unwrap().1
}

fn on_the_left(r: Rect, by: f32, zoom: f32) -> Camera {
    let at = |v: f32| f64::from(v / zoom);
    Camera {
        x: f64::from(r.x) - at(by),
        y: f64::from(r.y) - at(100.),
        zoom: f64::from(zoom),
    }
}

fn whole(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: WinId) -> bool {
    let r = chat(wb, cx, id);
    wb.read_with(cx, |t, _| {
        let (cam, c) = (t.target_camera(), t.last_canvas.unwrap());
        let (x, y) = (cam.pan.x + r.x * cam.zoom, cam.pan.y + r.y * cam.zoom);
        x >= c.x && y >= c.y && x + r.w * cam.zoom <= c.x + c.w && y + r.h * cam.zoom <= c.y + c.h
    })
}

fn waits() -> Answer {
    let waiting = json!([permission("r1", 1)]);
    (Call::EventsSubscribe { project_id: 1 }, waiting)
}

fn listed() -> Answer {
    (Call::NodeList { project_id: 1 }, json!(two_chats()))
}

fn left_at(selected: Option<i64>, camera: Camera) -> Answer {
    let canvas = CanvasLayout {
        selected,
        camera: Some(camera),
        ..Default::default()
    };
    (Call::CanvasGet { project_id: 1 }, json!(canvas))
}

fn selected(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<WinId> {
    wb.read_with(cx, |t, _| t.scene.selected)
}

#[gpui::test]
fn the_app_opens_at_the_chat_whose_card_waits_and_not_where_it_was_left(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let second = {
        let (wb, cx) = opened(&two_chats(), &[], &CanvasLayout::default(), cx);
        chat(&wb, cx, 11)
    };
    for zoom in [0.5, 0.7] {
        let layout = left_at(Some(11), on_the_left(second, 100., zoom));
        for (request, answers, at, other) in [
            ("none", vec![listed(), layout.clone()], 11, 1),
            ("first", vec![waits(), listed(), layout.clone()], 1, 11),
            ("between", vec![listed(), waits(), layout.clone()], 1, 11),
            ("last", vec![listed(), layout, waits()], 1, 11),
        ] {
            let (wb, cx) = answered(&answers, cx);
            let case = format!("zoom {zoom}, request: {request}");
            assert_eq!(selected(&wb, cx), Some(at), "{case}");
            assert!(whole(&wb, cx, at), "{case}");
            assert!(!whole(&wb, cx, other), "{case}");
        }
    }
}

#[gpui::test]
fn the_app_opens_where_it_was_left_when_most_of_the_chat_whose_card_waits_is_in_sight(
    cx: &mut TestAppContext,
) {
    cx.update(crate::app::bind_keys);
    let [first, second] = {
        let (wb, cx) = opened(&two_chats(), &[], &CanvasLayout::default(), cx);
        [1, 11].map(|id| chat(&wb, cx, id))
    };
    for (waiting, at, left) in [(first, 1, 11), (second, 11, 1)] {
        let camera = on_the_left(waiting, -100., 0.5);
        let layout = left_at(Some(left), camera);
        let ask = PermissionRequest {
            node_id: at + 1,
            ..permission("r1", 1)
        };
        let waits = (Call::EventsSubscribe { project_id: 1 }, json!([ask]));
        for answers in [
            [waits.clone(), listed(), layout.clone()],
            [waits, layout, listed()],
        ] {
            let (wb, cx) = answered(&answers, cx);
            assert_eq!(selected(&wb, cx), Some(at as WinId));
            let cam = wb.read_with(cx, |t, _| t.target_camera());
            let pan = (cam.pan.x, cam.pan.y);
            let moved = crate::canvas::placement::camera_moved(Some(&camera), pan, cam.zoom);
            assert!(!moved, "{at}: {cam:?}");
        }
    }
}

#[gpui::test]
fn the_app_opens_at_a_chat_when_it_was_left_where_none_stands_now(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let nowhere = Camera {
        x: 9000.,
        y: 9000.,
        zoom: 0.5,
    };
    let (wb, cx) = answered(&[listed(), left_at(None, nowhere)], cx);
    let at = selected(&wb, cx).unwrap();
    assert!(whole(&wb, cx, at), "chat {at}");
}

fn one_above_the_other() -> Answer {
    let places = super::plus::list(&[(1, 0), (11, 1)]);
    (Call::CanvasChats { project_id: 1 }, json!(places))
}

fn camera(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> ((f32, f32), f32) {
    wb.read_with(cx, |t, _| {
        let cam = t.target_camera();
        ((cam.pan.x, cam.pan.y), cam.zoom)
    })
}

#[gpui::test]
fn a_chat_with_a_branch_opens_where_its_number_brings_it(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let mut nodes = two_chats().to_vec();
    nodes.push(heads_branch(node(13, Some(12), Role::User)));
    let nowhere = Camera {
        x: 9000.,
        y: 9000.,
        zoom: 0.7,
    };
    let answers = [
        one_above_the_other(),
        (Call::NodeList { project_id: 1 }, json!(nodes)),
        left_at(Some(11), nowhere),
    ];
    let (wb, cx) = answered(&answers, cx);
    assert_eq!(selected(&wb, cx), Some(11));
    let opened = camera(&wb, cx);
    let number = cx.debug_bounds("rail-chat-2").expect("its number");
    click(cx, number.center());
    draw(cx);
    assert_eq!(opened, camera(&wb, cx));
}

#[gpui::test]
fn a_chat_opened_from_the_hub_and_partly_in_sight_comes_just_into_sight(cx: &mut TestAppContext) {
    cx.update(crate::app::bind_keys);
    let (wb, cx) = opened(&[], &[], &CanvasLayout::default(), cx);
    wb.update(cx, |t, _| {
        let other = clerse_model::test_support::project(2, "b");
        t.live_mut().unwrap().model.projects.push(other);
    });
    let opens = |cx: &mut VisualTestContext, project, node, answers: Vec<Answer>| {
        let there = crate::hub::live::Action::Open { project, node };
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| drop(l.model.perform(there)));
        });
        draw(cx);
        for (call, value) in answers {
            answer(&wb, cx, &call, Ok(value));
        }
    };
    let opens_second = |cx: &mut VisualTestContext, canvas: Answer| {
        let empty = (Call::NodeList { project_id: 2 }, json!([]));
        let plain = (Call::CanvasGet { project_id: 2 }, json!(null));
        opens(cx, 2, None, vec![empty, plain]);
        opens(
            cx,
            1,
            Some(12),
            vec![one_above_the_other(), listed(), canvas],
        );
        chat(&wb, cx, 11)
    };
    let nothing = json!(CanvasLayout::default());
    let second = opens_second(cx, (Call::CanvasGet { project_id: 1 }, nothing));
    let (by, zoom) = (-100., 0.5);
    let cut = left_at(Some(11), on_the_left(second, by, zoom));
    assert_eq!(opens_second(cx, cut), second);
    let ((x, y), now) = camera(&wb, cx);
    assert_eq!(now, zoom);
    let c = wb.read_with(cx, |t, _| t.last_canvas.unwrap());
    let at = (x + second.x * zoom, y + second.y * zoom);
    let margin = 16.;
    assert!((at.0 - c.x - margin).abs() < 1., "{at:?} in {c:?}");
    assert!((at.1 - 100.).abs() < 1., "{at:?}: not up or down");
}
