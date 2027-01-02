use super::super::agent_talk::keys::a_question;
use super::*;

fn plan(id: &str, node_id: NodeId) -> PermissionRequest {
    PermissionRequest {
        tool_name: "ExitPlanMode".into(),
        kind: crate::fixtures::kind_of("ExitPlanMode"),
        input: json!({"plan": "First this, then that."}),
        node_id,
        ..permission(id, 1)
    }
}

fn plain(id: &str, node_id: NodeId) -> PermissionRequest {
    PermissionRequest {
        node_id,
        ..permission(id, 1)
    }
}

type Asks = fn(&str, NodeId) -> PermissionRequest;
const KINDS: [Asks; 3] = [plain, a_question, plan];

fn says(wb: &Entity<Workbench>, cx: Cx, id: NodeId, text: &str) {
    let mut node = said(id, Some(id - 1), Role::Assistant, text);
    node.status = NodeStatus::Streaming;
    tell(wb, cx, Event::NodeCreated { node: node.clone() });
    tell(wb, cx, Event::NodeUpdated { node });
}

fn select(wb: &Entity<Workbench>, cx: Cx, id: NodeId) {
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.select(Some(id));
        l.dirty = true;
        t.clicked = true;
    });
    advance_chats(cx, 1.);
}

fn comes(wb: &Entity<Workbench>, cx: Cx, asked: PermissionRequest) {
    let asked = ServerMsg::event(Event::ControlRequest(asked));
    incoming(wb, cx, Incoming::msg(asked));
    advance_chats(cx, 1.);
}

#[track_caller]
fn card_in_sight(wb: &Entity<Workbench>, cx: Cx, id: &str) {
    draw(cx);
    let (at, of) = wb.read_with(cx, |t, cx| {
        let l = t.live_ref().unwrap();
        let (at, _) = (l.request_of_item.iter().find(|(_, r)| *r == id)).expect("a card");
        let list = t.windows[&at.0].read(cx);
        (
            list.card_in_list(at.1),
            f32::from(list.scroll.bounds().size.height),
        )
    });
    let (top, bottom) = at.expect("the card is drawn");
    assert!(
        top >= 0. && top < of && bottom > 0.,
        "{top} to {bottom} of {of}"
    );
}

fn written(wb: &Entity<Workbench>, cx: Cx, by_agents: bool) {
    match by_agents {
        true => asks(wb, cx, 11, NOTES, "Delete it"),
        false => own(wb, cx, 11, "Delete it"),
    }
}

fn a_card_that_arrives_leaves_the_view(cx: &mut TestAppContext, by_agents: bool, view: &str) {
    let (wb, cx) = with_views(cx);
    let (shown, named) = (view[..1].to_uppercase() + &view[1..], view);
    for (i, kind) in KINDS.iter().enumerate() {
        if i == 0 {
            written(&wb, cx, by_agents);
            look_at(cx, named);
            says(&wb, cx, 12, "I look at it.");
        }
        select(&wb, cx, 2);
        shows(cx, &shown);
        let id = format!("r{i}");
        comes(&wb, cx, kind(&id, 12));
        shows(cx, &shown);
        card_in_sight(&wb, cx, &id);
        resolved(&wb, cx, &id, true);
        advance_chats(cx, 1.);
        shows(cx, &shown);
    }
}

#[gpui::test]
fn a_card_of_agents_that_arrives_leaves_yours_as_it_is(cx: &mut TestAppContext) {
    a_card_that_arrives_leaves_the_view(cx, true, "yours");
}

#[gpui::test]
fn an_own_card_that_arrives_leaves_agents_as_it_is(cx: &mut TestAppContext) {
    a_card_that_arrives_leaves_the_view(cx, false, "agents");
}

fn a_card_that_comes_to_the_front(cx: &mut TestAppContext, by_agents: bool, view: &str) {
    let (wb, cx) = with_views(cx);
    let shown = view[..1].to_uppercase() + &view[1..];
    written(&wb, cx, by_agents);
    look_at(cx, view);
    says(&wb, cx, 12, "I look at it.");
    comes(&wb, cx, plain("r1", 12));
    select(&wb, cx, 2);
    shows(cx, &shown);
    wb.update(cx, |t, _| t.live_mut().unwrap().model.view = View::Menu);
    draw(cx);
    cx.simulate_keystrokes("tab");
    advance_chats(cx, 1.);
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected),
        Some(12)
    );
    shows(cx, &shown);
    card_in_sight(&wb, cx, "r1");
}

#[gpui::test]
fn a_card_of_agents_that_comes_to_the_front_leaves_yours_as_it_is(cx: &mut TestAppContext) {
    a_card_that_comes_to_the_front(cx, true, "yours");
}

#[gpui::test]
fn an_own_card_that_comes_to_the_front_leaves_agents_as_it_is(cx: &mut TestAppContext) {
    a_card_that_comes_to_the_front(cx, false, "agents");
}

#[gpui::test]
fn a_row_more_above_a_hidden_selected_reply_leaves_the_view(cx: &mut TestAppContext) {
    let (wb, cx) = with_views(cx);
    look_at(cx, "yours");
    select(&wb, cx, 8);
    let items = |wb: &Entity<Workbench>, cx: Cx| wb.read_with(cx, |t, _| t.rows_of(1).len());
    let were = items(&wb, cx);
    let mut node = said(2, Some(1), Role::Assistant, "Ready.");
    node.status = NodeStatus::Error;
    node.content.error = Some("it broke".into());
    tell(&wb, cx, Event::NodeUpdated { node });
    advance_chats(cx, 1.);
    assert!(items(&wb, cx) > were);
    shows(cx, "Yours");
}

#[gpui::test]
fn a_reply_that_fails_shows_in_the_view_one_is_in(cx: &mut TestAppContext) {
    for (by_agents, view, shown) in [(true, "yours", "Yours"), (false, "agents", "Agents")] {
        let (wb, cx) = with_views(cx);
        written(&wb, cx, by_agents);
        look_at(cx, view);
        works(&wb, cx, 12, NodeStatus::Streaming);
        select(&wb, cx, 2);
        works(&wb, cx, 12, NodeStatus::Error);
        advance_chats(cx, 1.);
        shows(cx, shown);
        assert!(cx.debug_bounds("retry").is_some(), "{view}");
    }
}

fn a_card_under_a_long_reply(cx: &mut TestAppContext, how: &str) {
    let (wb, cx) = talked(cx);
    talk_is(&wb, cx, how);
    asks(&wb, cx, 11, NOTES, "Delete it");
    says(&wb, cx, 12, &"A line of a long reply.\n\n".repeat(80));
    select(&wb, cx, 2);
    comes(&wb, cx, plain("r1", 12));
    card_in_sight(&wb, cx, "r1");
    if how == "boxes" {
        is_answered(&wb, cx);
        advance_chats(cx, 2.);
        assert!(!is_there(cx, "msg-1-10"), "nobody opened this box by hand");
    }
}

#[gpui::test]
fn a_card_under_a_long_reply_is_in_sight_in_boxes(cx: &mut TestAppContext) {
    a_card_under_a_long_reply(cx, "boxes");
}

#[gpui::test]
fn a_card_under_a_long_reply_is_in_sight_when_switched_off(cx: &mut TestAppContext) {
    a_card_under_a_long_reply(cx, "off");
}

#[gpui::test]
fn a_card_under_a_long_reply_is_in_sight_in_views(cx: &mut TestAppContext) {
    a_card_under_a_long_reply(cx, "views");
}
