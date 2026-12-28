use super::held::answer;
use super::*;
use crate::canvas::scene::Rect;
use crate::viewer::view_win;
use clerse_protocol::{CanvasLayout, Node, View};

const CARD: i64 = 1;

fn opened<'a>(
    nodes: &[Node],
    views: &[View],
    canvas: &CanvasLayout,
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
    for (call, value) in [
        (Call::NodeList { project_id: 1 }, json!(nodes)),
        (Call::ViewList { project_id: 1 }, json!(views)),
        (Call::CanvasGet { project_id: 1 }, json!(canvas)),
    ] {
        answer(&wb, cx, &call, Ok(value));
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
