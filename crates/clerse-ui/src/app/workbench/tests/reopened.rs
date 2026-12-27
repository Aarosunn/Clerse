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
