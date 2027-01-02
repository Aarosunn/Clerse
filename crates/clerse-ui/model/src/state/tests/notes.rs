use super::*;
use crate::state::unsent::What;
use crate::viewer;
use clerse_protocol::{CanvasLayout, View, ViewItem, ViewKind, ViewState};

fn card(id: i64, kind: ViewKind, title: &str, text: &str) -> View {
    View {
        id,
        project_id: 1,
        node_id: Some(2),
        linked_id: Some(1),
        state: ViewState::Open,
        item: ViewItem {
            kind,
            title: title.into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: Some(text.into()),
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
        },
        place: None,
        calls: vec![],
        plan: vec![],
        created_at: 0,
        updated_at: 0,
    }
}

fn with_note() -> Model {
    let mut m = model();
    lists(&mut m, vec![card(5, ViewKind::Note, "note", "A")]);
    m
}

const LIST: Call = Call::ViewList { project_id: 1 };

fn lists(m: &mut Model, views: Vec<View>) -> Vec<Call> {
    m.on_response(&LIST, Ok(json!(views)))
}

fn write(m: &mut Model, text: &str) -> Vec<Call> {
    viewer::apply_note_edits(m, vec![(5, text.into())])
}

fn stored(calls: &[Call]) -> Vec<(String, String)> {
    calls
        .iter()
        .filter_map(|c| match c {
            Call::ViewUpdate { item: Some(i), .. } => {
                Some((i.title.clone(), i.text.clone().unwrap_or_default()))
            }
            _ => None,
        })
        .collect()
}

fn done(m: &mut Model, calls: &[Call]) {
    for c in calls {
        let Call::ViewUpdate {
            view_id,
            item: Some(item),
            ..
        } = c
        else {
            panic!("{c:?}")
        };
        let v = View {
            item: item.clone(),
            ..m.views.iter().find(|v| v.id == *view_id).unwrap().clone()
        };
        m.on_response(c, Ok(json!(v)));
    }
}

fn shown(m: &Model) -> &str {
    m.views[0].item.text.as_deref().unwrap()
}

fn pair(title: &str, text: &str) -> Vec<(String, String)> {
    vec![(title.into(), text.into())]
}

#[test]
fn undo_and_redo_of_a_rename_keep_what_was_written_since() {
    let mut m = with_note();
    let calls = viewer::place::rename(&mut m, 5, "Ideas");
    assert_eq!(stored(&calls), pair("Ideas", "A"));
    done(&mut m, &calls);
    let calls = write(&mut m, "A\nB");
    done(&mut m, &calls);

    let calls = m.undo();
    assert_eq!(stored(&calls), pair("note", "A\nB"));
    done(&mut m, &calls);
    let calls = write(&mut m, "A\nB\nC");
    done(&mut m, &calls);
    let calls = m.redo();
    assert_eq!(stored(&calls), pair("Ideas", "A\nB\nC"));
}

#[test]
fn undo_and_redo_of_a_rename_keep_the_older_texts_of_a_figure() {
    let mut m = model();
    let mut figure = card(5, ViewKind::Figure, "f", "new");
    figure.item.versions = vec!["old".into()];
    lists(&mut m, vec![figure]);
    let versions = |calls: &[Call]| match calls {
        [Call::ViewUpdate { item: Some(i), .. }] => (i.title.clone(), i.versions.clone()),
        _ => panic!("{calls:?}"),
    };
    let calls = viewer::place::rename(&mut m, 5, "Ideas");
    done(&mut m, &calls);
    let calls = m.undo();
    assert_eq!(versions(&calls), ("f".into(), vec!["old".into()]));
    done(&mut m, &calls);
    assert_eq!(versions(&m.redo()), ("Ideas".into(), vec!["old".into()]));
}

#[test]
fn a_note_written_while_the_daemon_is_away_is_shown_and_sent_when_it_is_back() {
    let mut m = with_note();
    m.on_closed("it ended");
    let calls = write(&mut m, "A and more");
    m.on_unwritten(&calls[0], None);
    m.on_connected();
    let calls = lists(&mut m, vec![card(5, ViewKind::Note, "note", "A")]);
    assert_eq!(shown(&m), "A and more");
    assert_eq!(stored(&calls), pair("A and more", "A and more"));
    done(&mut m, &calls);
    assert!(lists(&mut m, vec![card(5, ViewKind::Note, "t", "later")]).is_empty());
    assert_eq!(shown(&m), "later", "it is the daemon's again");
}

#[test]
fn a_step_added_while_the_daemon_is_away_is_sent_when_it_is_back() {
    let mut m = model();
    let before = card(5, ViewKind::List, "steps", "- [ ] one\n");
    lists(&mut m, vec![before.clone()]);
    m.on_closed("it ended");
    let calls = viewer::add_item(&mut m, 5, "two");
    m.on_unwritten(&calls[0], None);
    m.on_connected();
    let calls = lists(&mut m, vec![before]);
    assert_eq!(shown(&m), "- [ ] one\n- [ ] two\n");
    assert_eq!(stored(&calls), pair("steps", "- [ ] one\n- [ ] two\n"));
}

#[test]
fn a_refused_text_stays_and_is_not_sent_over_and_over() {
    let mut m = with_note();
    let calls = write(&mut m, "too much");
    let no = RpcError::new(ErrorCode::Internal, "the disk is full");
    assert!(m.on_response(&calls[0], Err(no)).is_empty());
    assert_eq!(shown(&m), "too much");
    let calls = lists(&mut m, vec![card(5, ViewKind::Note, "note", "A")]);
    assert_eq!(stored(&calls), pair("too much", "too much"));
}

#[test]
fn a_text_that_is_lost_while_another_workspace_is_open_waits_for_its_own() {
    let mut m = with_note();
    let calls = write(&mut m, "A and more");
    m.open_project(2);
    m.on_unwritten(&calls[0], None);
    m.open_project(1);
    let calls = lists(&mut m, vec![card(5, ViewKind::Note, "note", "A")]);
    assert_eq!(stored(&calls), pair("A and more", "A and more"));
}

#[test]
fn a_text_without_a_chat_does_not_go_to_a_chat_of_another_workspace() {
    let mut m = with_note();
    write(&mut m, "ours");
    m.projects.push(project(2, "b"));
    m.open_project(2);
    let mut chat = node(20, None, Role::User);
    chat.project_id = 2;
    m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!([chat])));
    m.on_response(&Call::ViewList { project_id: 2 }, Ok(json!([])));
    m.selected = None;
    let theirs = View {
        node_id: None,
        linked_id: None,
        ..card(5, ViewKind::Note, "theirs", "theirs")
    };
    m.apply(Event::ViewUpdated { view: theirs });
    m.apply(Event::NodeCreated { node: chat });
    assert_eq!(made_in(&std::mem::take(&mut m.view_calls)), []);

    m.open_project(1);
    let nodes = [node(4, None, Role::User)];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    let calls = lists(&mut m, vec![card(5, ViewKind::Note, "ours", "ours")]);
    assert_eq!(made_in(&calls), [(Some(4), None)]);
}

#[test]
fn a_text_without_a_chat_goes_to_the_first_chat_that_is_read() {
    let mut m = with_note();
    write(&mut m, "ours");
    m.projects.push(project(2, "b"));
    m.open_project(2);
    m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!([])));
    m.on_response(&Call::ViewList { project_id: 2 }, Ok(json!([])));
    let theirs = View {
        node_id: None,
        linked_id: None,
        ..card(5, ViewKind::Note, "theirs", "theirs")
    };
    m.apply(Event::ViewUpdated { view: theirs });
    m.open_project(1);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
    let calls = lists(&mut m, vec![card(5, ViewKind::Note, "ours", "ours")]);
    assert_eq!(made_in(&calls), []);

    let chat = clerse_protocol::CanvasChat {
        chat_id: 4,
        folder_id: 1,
        pinned: false,
        used_at: 0,
        number: None,
        place: None,
    };
    let canvas = clerse_protocol::CanvasChats {
        project_id: 1,
        chats: vec![chat],
    };
    m.apply(Event::CanvasChatsUpdated { canvas });
    let nodes = json!({"chat_id": 4, "nodes": [node(4, None, Role::User)]});
    let calls = m.on_response(&Call::ChatNodes { node_id: 4 }, Ok(nodes));
    assert_eq!(made_in(&calls), [(Some(4), None)]);
}

#[test]
fn our_own_older_text_is_not_taken_for_another_windows() {
    let mut m = with_note();
    write(&mut m, "AB");
    m.wrote(5, "ABC");
    m.apply(Event::ViewUpdated {
        view: card(5, ViewKind::Note, "AB", "AB"),
    });
    assert_eq!(shown(&m), "ABC");
    assert!(m.view_calls.is_empty());
}

#[test]
fn two_windows_that_write_one_note_keep_both_texts() {
    let mut m = with_note();
    let ours = write(&mut m, "ours");
    let theirs = Event::ViewUpdated {
        view: card(5, ViewKind::Note, "theirs", "theirs"),
    };
    m.apply(theirs.clone());
    m.apply(theirs);
    assert_eq!(shown(&m), "ours");
    let calls = std::mem::take(&mut m.view_calls);
    let [call @ Call::ViewCreate { item, .. }] = &calls[..] else {
        panic!("one note for the other text: {calls:?}")
    };
    assert_eq!(item.text.as_deref(), Some("theirs"));
    done(&mut m, &ours);

    m.on_unwritten(call, None);
    let ours = card(5, ViewKind::Note, "ours", "ours");
    assert_eq!(lists(&mut m, vec![ours.clone()]), calls);
    m.on_lost(9, call);
    let made = card(6, ViewKind::Note, "theirs", "theirs");
    assert!(lists(&mut m, vec![ours, made]).is_empty());
}

fn written_over(m: &mut Model, card: View) -> Vec<Call> {
    let mut before = card.clone();
    before.item.text = Some("A".into());
    lists(m, vec![before]);
    write(m, "ours");
    m.apply(Event::ViewUpdated { view: card });
    std::mem::take(&mut m.view_calls)
}

fn made_in(calls: &[Call]) -> Vec<(Option<NodeId>, Option<NodeId>)> {
    (calls.iter())
        .filter_map(|c| match c {
            Call::ViewCreate {
                node_id, linked_id, ..
            } => Some((*node_id, *linked_id)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_promised_note_goes_to_the_linked_chat_when_its_own_went_away_meanwhile() {
    let mut m = with_note();
    let theirs = View {
        linked_id: Some(4),
        ..card(5, ViewKind::Note, "theirs", "theirs")
    };
    let calls = written_over(&mut m, theirs);
    assert_eq!(made_in(&calls), [(Some(2), Some(4))]);
    m.on_unwritten(&calls[0], None);

    let list = Call::NodeList { project_id: 1 };
    let ours = || vec![card(5, ViewKind::Note, "ours", "ours")];
    m.on_response(&list, Ok(json!([node(8, None, Role::User)])));
    assert_eq!(lists(&mut m, ours()), [], "no chat to stand in");
    m.on_response(&list, Ok(json!([node(4, None, Role::User)])));
    assert_eq!(made_in(&lists(&mut m, ours())), [(Some(4), Some(4))]);
}

#[test]
fn a_promised_note_that_goes_out_again_is_not_told_as_a_lost_click() {
    type Fails = fn(&mut Model, &Call);
    let fails: [Fails; 2] = [
        |m, call| m.on_never_written(9, call),
        |m, call| {
            m.on_unwritten(call, None);
            m.lost_click(call, false);
        },
    ];
    for fail in fails {
        let mut m = with_note();
        let theirs = card(5, ViewKind::Note, "theirs", "theirs");
        let calls = written_over(&mut m, theirs);
        let [promised] = &calls[..] else {
            panic!("one note for the other text: {calls:?}")
        };
        let said = m.status.clone();
        fail(&mut m, promised);
        m.on_closed("it ended");
        m.on_connected();
        let ours = card(5, ViewKind::Note, "ours", "ours");
        assert_eq!(lists(&mut m, vec![ours]), calls);
        assert_eq!(m.status, said);
    }
}

#[test]
fn a_note_of_a_deleted_branch_gets_the_other_text_beside_it() {
    let mut m = with_note();
    let theirs = || View {
        node_id: Some(77),
        linked_id: None,
        ..card(5, ViewKind::Note, "theirs", "theirs")
    };
    m.select(Some(3));
    let calls = written_over(&mut m, theirs());
    assert_eq!(made_in(&calls), [(Some(3), None)], "beside the open chat");

    let mut m = with_note();
    m.select(Some(3));
    m.layout = Some(CanvasLayout {
        sections: vec![
            serde_json::from_value(json!({
                "root": 1, "x": 0., "y": 0., "w": 0., "h": 0., "chat_w": 0.,
                "windows": [{ "id": 1, "number": 1, "cards": [5] }],
            }))
            .unwrap(),
        ],
        ..CanvasLayout::default()
    });
    let calls = written_over(&mut m, theirs());
    assert_eq!(made_in(&calls), [(Some(1), None)], "in the note's section");
}

#[test]
fn a_text_that_comes_before_its_workspace_is_read_again_gets_its_note_in_the_chat() {
    let mut m = with_note();
    write(&mut m, "ours");
    let nodes = m.nodes.clone();
    for project in [2, 1, 2, 1] {
        m.open_project(project);
    }
    m.apply(Event::ViewUpdated {
        view: card(5, ViewKind::Note, "theirs", "theirs"),
    });
    assert_eq!(std::mem::take(&mut m.view_calls), []);
    let list = Call::NodeList { project_id: 1 };
    m.on_response(&list, Ok(json!(nodes)));
    let calls = lists(&mut m, vec![card(5, ViewKind::Note, "ours", "ours")]);
    assert_eq!(made_in(&calls), [(Some(2), Some(1))]);
}

#[test]
fn a_card_made_while_the_app_was_away_is_not_the_promised_note() {
    let mut m = with_note();
    write(&mut m, "ours");
    let there = || {
        vec![
            card(5, ViewKind::Note, "theirs", "theirs"),
            card(6, ViewKind::Note, "theirs", "theirs"),
        ]
    };
    let calls = lists(&mut m, there());
    assert_eq!(made_in(&calls), [(Some(2), Some(1))]);
    m.on_unwritten(&calls[0], None);
    assert_eq!(made_in(&lists(&mut m, there())), [(Some(2), Some(1))]);
}

fn with_older_note(newer: &[i64]) -> Vec<View> {
    let theirs = |id| card(id, ViewKind::Note, "theirs", "theirs");
    let older = [card(5, ViewKind::Note, "ours", "ours"), theirs(6)];
    (older.into_iter())
        .chain(newer.iter().map(|&id| theirs(id)))
        .collect()
}

#[test]
fn an_older_note_in_a_list_that_comes_late_is_not_the_promised_note() {
    type Unread = fn(&mut Model);
    let nodes = |m: &mut Model| {
        let nodes = model().nodes;
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    };
    let left: Unread = |m| {
        m.open_project(2);
        m.open_project(1);
    };
    let cut_off: Unread = |m| {
        m.on_closed("it ended");
        m.on_connected();
    };
    for (unread, chats_first) in [(left, false), (left, true), (cut_off, true)] {
        let mut m = with_note();
        write(&mut m, "ours");
        unread(&mut m);
        if chats_first {
            nodes(&mut m);
        }
        m.apply(Event::ViewUpdated {
            view: card(5, ViewKind::Note, "theirs", "theirs"),
        });
        for call in std::mem::take(&mut m.view_calls) {
            m.on_lost(9, &call);
        }
        nodes(&mut m);
        let calls = lists(&mut m, with_older_note(&[]));
        assert_eq!(made_in(&calls), [(Some(2), Some(1))]);
        m.on_lost(9, &calls[0]);
        assert_eq!(lists(&mut m, with_older_note(&[7])), [], "7 is that note");
    }
}

#[test]
fn a_list_that_comes_while_the_promised_note_is_on_its_way_tells_which_are_older() {
    let after_the_list = |views: Vec<View>| {
        let mut m = with_note();
        write(&mut m, "ours");
        m.on_closed("it ended");
        m.on_connected();
        m.apply(Event::ViewUpdated {
            view: card(5, ViewKind::Note, "theirs", "theirs"),
        });
        let calls = std::mem::take(&mut m.view_calls);
        assert_eq!(made_in(&calls), [(Some(2), Some(1))]);
        assert_eq!(lists(&mut m, with_older_note(&[])), [], "it is on its way");
        m.on_lost(9, &calls[0]);
        lists(&mut m, views)
    };
    assert_eq!(after_the_list(with_older_note(&[7])), [], "7 is that note");
    let again = after_the_list(with_older_note(&[]));
    assert_eq!(made_in(&again), [(Some(2), Some(1))], "6 is older");
}

fn next_model(m: &Model, views: Vec<View>) -> Vec<Call> {
    let mut next = model();
    let mut calls = lists(&mut next, views);
    for (_, what) in m.notes_unsaved().chain(m.other_texts_unsaved()) {
        calls.extend(match what {
            What::Note { view, text, known } => next.note_again(view, text, known),
            What::OtherText(text) => next.other_text_again(text),
            _ => panic!("{what:?}"),
        });
    }
    calls
}

fn in_both(mut m: Model, views: Vec<View>) -> [Vec<(Option<NodeId>, Option<NodeId>)>; 2] {
    let next = next_model(&m, views.clone());
    m.on_closed("it ended");
    m.on_connected();
    [made_in(&lists(&mut m, views)), made_in(&next)]
}

#[test]
fn words_that_are_only_typed_on_another_note_are_not_the_promised_note() {
    let ours = || card(5, ViewKind::Note, "ours", "ours");
    let another = |text| card(7, ViewKind::Note, text, text);
    let mut m = with_note();
    let calls = written_over(&mut m, card(5, ViewKind::Note, "theirs", "theirs"));
    m.on_lost(9, &calls[0]);
    m.apply(Event::ViewUpdated {
        view: another("else"),
    });
    viewer::apply_note_edits(&mut m, vec![(7, "theirs".into())]);
    let promised = [(Some(2), Some(1))];
    assert_eq!(in_both(m, vec![ours(), another("else")]), [promised; 2]);

    let mut m = with_note();
    let calls = written_over(&mut m, card(5, ViewKind::Note, "theirs", "theirs"));
    m.apply(Event::ViewUpdated {
        view: another("theirs"),
    });
    viewer::apply_note_edits(&mut m, vec![(7, "theirs and more".into())]);
    m.on_lost(9, &calls[0]);
    let none: [Vec<_>; 2] = Default::default();
    assert_eq!(in_both(m, vec![ours(), another("theirs")]), none);
}

#[test]
fn a_note_in_another_chat_or_linked_to_another_is_not_the_promised_note() {
    type Fails = fn(&mut Model, &Call);
    let fails: [Fails; 2] = [
        |m, call| m.on_never_written(8, call),
        |m, call| m.on_lost(8, call),
    ];
    for (node_id, linked_id) in [(Some(3), Some(1)), (Some(2), Some(4)), (Some(2), None)] {
        for fail in fails {
            let elsewhere = |id, text: &str| View {
                node_id,
                linked_id,
                ..card(id, ViewKind::Note, text, text)
            };
            let mut m = with_note();
            let note = card(5, ViewKind::Note, "note", "A");
            lists(&mut m, vec![note, elsewhere(6, "A")]);
            viewer::apply_note_edits(&mut m, vec![(5, "ours".into()), (6, "ours".into())]);
            for view in [
                card(5, ViewKind::Note, "theirs", "theirs"),
                elsewhere(6, "theirs"),
            ] {
                m.apply(Event::ViewUpdated { view });
            }
            let calls = std::mem::take(&mut m.view_calls);
            assert_eq!(made_in(&calls), [(Some(2), Some(1)), (node_id, linked_id)]);
            fail(&mut m, &calls[0]);
            m.on_lost(9, &calls[1]);
            let ours = card(5, ViewKind::Note, "ours", "ours");
            let there = vec![ours, elsewhere(6, "ours"), elsewhere(7, "theirs")];
            assert_eq!(in_both(m, there), [[(Some(2), Some(1))]; 2]);
        }
    }
}

fn cards(ours: &[i64], theirs: &[i64]) -> Vec<View> {
    let of = |ids: &[i64], text| -> Vec<View> {
        (ids.iter().map(|&id| card(id, ViewKind::Note, text, text))).collect()
    };
    [of(ours, "ours"), of(theirs, "theirs")].concat()
}

#[test]
fn two_equal_calls_that_lose_their_answers_each_find_their_own_note() {
    let twice = [(Some(2), Some(1)); 2];
    for (made, again) in [(&[7, 8][..], 0), (&[7], 1), (&[], 2)] {
        let mut m = with_note();
        lists(&mut m, cards(&[5, 6], &[]));
        viewer::apply_note_edits(&mut m, vec![(5, "mine".into()), (6, "mine".into())]);
        for view in cards(&[], &[5, 6]) {
            m.apply(Event::ViewUpdated { view });
        }
        let calls = std::mem::take(&mut m.view_calls);
        assert_eq!(made_in(&calls), twice);
        m.on_lost(8, &calls[0]);
        m.on_lost(9, &calls[1]);
        assert_eq!(in_both(m, cards(&[5, 6], made)), [&twice[..again]; 2]);
    }
}

#[test]
fn of_two_equal_calls_the_later_one_is_the_one_that_was_never_sent() {
    type Fails = fn(&mut Model, &Call);
    let fails: [Fails; 2] = [
        |m, call| {
            m.on_unwritten(call, None);
            m.on_lost(8, call);
        },
        |m, call| {
            m.on_lost(8, call);
            m.on_never_written(9, call);
        },
    ];
    for fail in fails {
        let mut m = with_note();
        lists(&mut m, cards(&[5, 6], &[]));
        viewer::apply_note_edits(&mut m, vec![(5, "mine".into()), (6, "mine".into())]);
        for view in cards(&[], &[5, 7, 6]) {
            m.apply(Event::ViewUpdated { view });
        }
        let calls = std::mem::take(&mut m.view_calls);
        assert_eq!(calls[0], calls[1]);
        fail(&mut m, &calls[0]);
        let once = [(Some(2), Some(1))];
        assert_eq!(in_both(m, cards(&[5, 6], &[7])), [once; 2]);
    }
}

fn refuse(m: &mut Model, call: &Call) {
    let no = RpcError::new(ErrorCode::Internal, "the disk is full");
    m.on_response(call, Err(no));
}

fn goes_out_again_after_an_equal_one() -> (Model, Call) {
    let mut m = with_note();
    lists(&mut m, cards(&[5, 6], &[]));
    viewer::apply_note_edits(&mut m, vec![(5, "mine".into()), (6, "mine".into())]);
    let theirs = |m: &mut Model, id| {
        let view = card(id, ViewKind::Note, "theirs", "theirs");
        m.apply(Event::ViewUpdated { view });
        std::mem::take(&mut m.view_calls)
    };
    let first = theirs(&mut m, 5);
    refuse(&mut m, &first[0]);
    assert_eq!(theirs(&mut m, 6), first);
    assert_eq!(lists(&mut m, cards(&[5, 6], &[7])), first, "again");
    (m, first[0].clone())
}

#[test]
fn a_refusal_belongs_to_the_equal_call_that_went_out_first() {
    let (mut m, call) = goes_out_again_after_an_equal_one();
    refuse(&mut m, &call);
    m.on_lost(3, &call);
    let twice = [(Some(2), Some(1)); 2];
    assert_eq!(in_both(m, cards(&[5, 6], &[7])), [twice; 2], "7 is older");
}

#[test]
fn a_note_that_goes_out_again_and_is_not_written_leaves_the_equal_one_on_its_way() {
    let (mut m, call) = goes_out_again_after_an_equal_one();
    m.on_unwritten(&call, None);
    m.on_lost(2, &call);
    let once = [(Some(2), Some(1))];
    assert_eq!(in_both(m, cards(&[5, 6], &[7])), [once; 2], "7 is its note");
}

#[test]
fn a_note_made_in_another_workspace_does_not_hide_the_promised_note() {
    let mut m = with_note();
    let nodes = m.nodes.clone();
    let calls = written_over(&mut m, card(5, ViewKind::Note, "theirs", "theirs"));
    m.on_lost(9, &calls[0]);

    m.projects.push(project(2, "b"));
    m.open_project(2);
    let mut chat = node(20, None, Role::User);
    chat.project_id = 2;
    m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!([chat])));
    let there = |id, text: &str| View {
        project_id: 2,
        node_id: Some(20),
        linked_id: None,
        ..card(id, ViewKind::Note, text, text)
    };
    let list = Call::ViewList { project_id: 2 };
    m.on_response(&list, Ok(json!([there(8, "A")])));
    viewer::apply_note_edits(&mut m, vec![(8, "ours".into())]);
    m.apply(Event::ViewUpdated {
        view: there(8, "theirs"),
    });
    let calls = std::mem::take(&mut m.view_calls);
    assert_eq!(made_in(&calls), [(Some(20), None)]);
    m.on_response(&calls[0], Ok(json!(there(9, "theirs"))));

    let views = || {
        let ours = card(5, ViewKind::Note, "ours", "ours");
        vec![ours, card(6, ViewKind::Note, "theirs", "theirs")]
    };
    assert_eq!(made_in(&next_model(&m, views())), [], "after a restart");
    m.open_project(1);
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    assert_eq!(made_in(&lists(&mut m, views())), []);
}

#[test]
fn a_note_is_not_the_promised_one_when_that_was_never_sent_or_was_refused() {
    type Fails = fn(&mut Model, &Call);
    let fails: [Fails; 3] = [
        |m, call| m.on_never_written(9, call),
        |m, call| {
            m.on_unwritten(call, None);
        },
        refuse,
    ];
    for fail in fails {
        let mut m = with_note();
        let calls = written_over(&mut m, card(5, ViewKind::Note, "theirs", "theirs"));
        fail(&mut m, &calls[0]);
        let ours = card(5, ViewKind::Note, "ours", "ours");
        let there = vec![ours, card(6, ViewKind::Note, "theirs", "theirs")];
        assert_eq!(in_both(m, there), [[(Some(2), Some(1))]; 2]);
    }
}

#[test]
fn a_note_made_before_the_promised_one_was_asked_for_is_not_that_one() {
    let mut m = with_note();
    let nodes = m.nodes.clone();
    write(&mut m, "ours");
    m.open_project(2);
    m.open_project(1);
    let theirs = card(5, ViewKind::Note, "theirs", "theirs");
    assert_eq!(made_in(&lists(&mut m, vec![theirs])), [], "no chat is read");
    let list = Call::NodeList { project_id: 1 };
    m.on_response(&list, Ok(json!(nodes)));
    let calls = lists(&mut m, with_older_note(&[]));
    assert_eq!(made_in(&calls), [(Some(2), Some(1))]);
}

#[test]
fn a_text_written_over_one_that_was_not_shown_keeps_that_one_in_a_note_of_its_own() {
    let mut m = with_note();
    let calls = write(&mut m, "ours");
    done(&mut m, &calls);
    m.apply(Event::ViewUpdated {
        view: card(5, ViewKind::Note, "theirs", "theirs"),
    });
    let calls = m.wrote_over(5, "ours", "ours more");
    let [Call::ViewCreate { item, .. }] = &calls[..] else {
        panic!("one note for the other text: {calls:?}")
    };
    assert_eq!(item.text.as_deref(), Some("theirs"));
    assert_eq!(m.note_text(5), Some("ours more"));
    assert!(m.wrote_over(5, "ours more", "ours more!").is_empty());
    let calls = write(&mut m, "ours more!");
    assert_eq!(stored(&calls)[0].1, "ours more!");
}

#[test]
fn a_text_refused_after_another_windows_goes_on_top_of_it_and_keeps_that_one_too() {
    let mut m = with_note();
    let ours = write(&mut m, "ours");
    let [call] = &ours[..] else {
        panic!("{ours:?}")
    };
    let conflict = Err(RpcError::new(ErrorCode::Conflict, ""));
    assert_eq!(m.on_response(call, conflict), [LIST]);
    assert_eq!(m.status, "", "no refusal is told: nothing is lost");
    let calls = lists(&mut m, vec![card(5, ViewKind::Note, "theirs", "theirs")]);
    assert_eq!(shown(&m), "ours");
    let made: Vec<_> = (calls.iter())
        .filter_map(|c| match c {
            Call::ViewCreate { item, .. } => item.text.clone(),
            _ => None,
        })
        .collect();
    assert_eq!(made, ["theirs"], "{calls:?}");
    assert_eq!(stored(&calls), pair("ours", "ours"), "ours goes again");
}

#[test]
fn a_name_or_file_refused_after_another_windows_change_is_told_and_works_when_done_again() {
    let image = |title: &str| View {
        item: ViewItem {
            text: None,
            ..card(5, ViewKind::Image, title, "").item
        },
        ..card(5, ViewKind::Image, title, "")
    };
    type Change = fn(&mut Model) -> Vec<Call>;
    let changes: [Change; 2] = [
        |m| viewer::place::rename(m, 5, "Ideas"),
        |m| {
            let new = card(5, ViewKind::Image, "b.png", "").item;
            viewer::fill_card_with(m, 5, new).unwrap()
        },
    ];
    for change in changes {
        let mut m = model();
        lists(&mut m, vec![image("mine")]);
        let calls = change(&mut m);
        assert_eq!(conflict(&mut m, &calls[0]), [LIST]);
        let once_more = lists(&mut m, vec![image("theirs")]);
        assert_eq!(conflict(&mut m, &once_more[0]), [LIST]);
        assert!(lists(&mut m, vec![image("theirs")]).is_empty());
        assert!(
            m.status.contains("changed in another window"),
            "{}",
            m.status
        );
        assert!(m.undo().is_empty(), "nothing was done, nothing to undo");

        let again = change(&mut m);
        done(&mut m, &again);
        let back = m.undo();
        assert_eq!(stored(&back)[0].0, "theirs");
    }
}

fn image(title: &str, data: &str) -> View {
    let mut v = card(5, ViewKind::Image, title, "");
    (v.item.text, v.item.data) = (None, Some(data.into()));
    v
}

fn with_image() -> Model {
    let mut m = model();
    let other = View {
        id: 6,
        ..image("other", "other")
    };
    lists(&mut m, vec![image("oldest", "old"), other]);
    let calls = viewer::place::rename(&mut m, 5, "old");
    done(&mut m, &calls);
    m
}

fn fill(m: &mut Model, name: &str) -> Vec<Call> {
    viewer::fill_card_with(m, 5, image(name, name).item).unwrap()
}

fn conflict(m: &mut Model, call: &Call) -> Vec<Call> {
    m.on_response(call, Err(RpcError::new(ErrorCode::Conflict, "")))
}

fn names_and_data(calls: &[Call]) -> Vec<(&str, &str)> {
    let mut of = vec![];
    for c in calls {
        let Call::ViewUpdate { item: Some(i), .. } = c else {
            panic!("{c:?}")
        };
        of.push((i.title.as_str(), i.data.as_deref().unwrap_or_default()));
    }
    of
}

#[test]
fn a_file_for_a_card_that_another_window_filled_goes_in_and_undo_brings_theirs_back() {
    let mut m = with_image();
    let calls = fill(&mut m, "ours");
    assert_eq!(conflict(&mut m, &calls[0]), [LIST]);
    let calls = lists(&mut m, vec![image("theirs", "theirs")]);
    assert_eq!(names_and_data(&calls), [("ours", "ours")]);
    done(&mut m, &calls);
    assert_eq!(m.status, "");
    let calls = m.undo();
    assert_eq!(names_and_data(&calls), [("theirs", "theirs")]);
    done(&mut m, &calls);
    assert_eq!(names_and_data(&m.redo()), [("ours", "ours")]);
}

#[test]
fn a_file_and_a_name_refused_together_both_go_again_in_their_order() {
    let mut m = with_image();
    let file = fill(&mut m, "file");
    let name = viewer::place::rename(&mut m, 5, "name");
    assert_eq!(conflict(&mut m, &file[0]), [LIST]);
    assert_eq!(conflict(&mut m, &name[0]), [LIST]);
    let theirs = || vec![image("theirs", "theirs")];
    let calls = lists(&mut m, theirs());
    assert_eq!(names_and_data(&calls), [("file", "file"), ("name", "file")]);
    assert!(lists(&mut m, theirs()).is_empty(), "once");
    done(&mut m, &calls);
    for before in [("file", "file"), ("theirs", "theirs")] {
        let calls = m.undo();
        assert_eq!(names_and_data(&calls), [before]);
        done(&mut m, &calls);
    }
}

#[test]
fn a_name_given_while_a_refused_one_is_read_again_stays_the_last() {
    let mut m = with_image();
    let first = viewer::place::rename(&mut m, 5, "first");
    assert_eq!(conflict(&mut m, &first[0]), [LIST]);
    let second = viewer::place::rename(&mut m, 5, "second");
    let of_another_card = viewer::place::rename(&mut m, 6, "third");
    assert_eq!(names_and_data(&of_another_card), [("third", "other")]);
    let calls = lists(&mut m, vec![image("theirs", "theirs")]);
    assert_eq!(
        names_and_data(&calls),
        [("first", "theirs"), ("second", "theirs")]
    );
    done(&mut m, &second);
    done(&mut m, &calls);
    assert_eq!(m.views[0].item.title, "second");
    m.undo();
    assert_eq!(names_and_data(&m.undo()), [("first", "theirs")]);
}

#[test]
fn a_refused_name_goes_again_beside_a_text_that_is_not_saved_yet() {
    let mut m = with_note();
    m.wrote(5, "A and");
    let theirs = card(5, ViewKind::Note, "their name", "A");
    m.apply(Event::ViewUpdated {
        view: theirs.clone(),
    });
    let calls = viewer::place::rename(&mut m, 5, "Ideas");
    assert_eq!(conflict(&mut m, &calls[0]), [LIST]);
    let calls = lists(&mut m, vec![theirs]);
    assert_eq!(stored(&calls), pair("Ideas", "A and"));
    m.wrote(5, "A and more");
    done(&mut m, &calls);
    assert_eq!(shown(&m), "A and more");
    assert_eq!(m.other_texts_unsaved().count(), 0, "no other window wrote");
    assert_eq!(m.status, "");
}

#[test]
fn a_refused_name_that_goes_again_is_undone_only_after_that() {
    let mut m = with_image();
    let calls = viewer::place::rename(&mut m, 5, "ours");
    assert_eq!(conflict(&mut m, &calls[0]), [LIST]);
    assert!(m.undo().is_empty());
    assert_eq!(m.status, "still loading");
    m.view = crate::state::View::Menu;
    m.undo();
    assert_eq!(m.status, "Nothing to undo", "the Hub has steps of its own");
    m.view = crate::state::View::Canvas;
    let calls = lists(&mut m, vec![image("theirs", "theirs")]);
    done(&mut m, &calls);
    assert_eq!(names_and_data(&m.undo()), [("theirs", "theirs")]);
}

#[test]
fn a_name_undone_before_it_was_refused_does_not_go_again() {
    let mut m = with_image();
    let name = viewer::place::rename(&mut m, 5, "ours");
    let undo = m.undo();
    m.status.clear();
    assert_eq!(conflict(&mut m, &name[0]), [LIST]);
    assert_eq!(m.status, "");
    assert_eq!(conflict(&mut m, &undo[0]), [LIST]);
    assert!(lists(&mut m, vec![image("theirs", "theirs")]).is_empty());
    assert_eq!(m.views[0].item.title, "theirs");
}

#[test]
fn a_refused_name_is_told_when_its_card_is_not_in_the_next_list() {
    let mut m = with_image();
    let calls = viewer::place::rename(&mut m, 5, "ours");
    assert_eq!(conflict(&mut m, &calls[0]), [LIST]);
    assert_eq!(m.status, "");
    assert!(lists(&mut m, vec![]).is_empty());
    assert!(m.status.starts_with("not saved: "), "{}", m.status);
    assert_eq!(names_and_data(&m.undo()), [("oldest", "old")]);
}

#[test]
fn a_refused_name_goes_again_when_the_connection_broke_before_the_list_came() {
    let mut m = with_image();
    let calls = viewer::place::rename(&mut m, 5, "ours");
    assert_eq!(conflict(&mut m, &calls[0]), [LIST]);
    m.on_lost(2, &LIST);
    m.on_disconnected("it ended");
    connect_again(&mut m);
    let calls = lists(&mut m, vec![image("theirs", "theirs")]);
    assert_eq!(names_and_data(&calls), [("ours", "theirs")]);
}

#[test]
fn an_undo_refused_after_another_windows_change_does_not_ask_to_do_it_again() {
    let mut m = model();
    lists(&mut m, vec![card(5, ViewKind::Image, "mine", "")]);
    let calls = viewer::place::rename(&mut m, 5, "Ideas");
    done(&mut m, &calls);
    let undo = m.undo();
    let conflict = Err(RpcError::new(ErrorCode::Conflict, ""));
    assert_eq!(m.on_response(&undo[0], conflict), [LIST]);
    assert!(m.status.starts_with("cannot undo \""), "{}", m.status);
    assert!(
        m.status.ends_with("changed in another window"),
        "{}",
        m.status
    );
    assert!(m.redo().is_empty(), "the refused step is gone");
}

#[test]
fn two_windows_that_change_one_list_make_one_list() {
    let mut m = model();
    lists(&mut m, vec![card(5, ViewKind::List, "l", "- [ ] one\n")]);
    viewer::add_item(&mut m, 5, "ours");
    m.apply(Event::ViewUpdated {
        view: card(5, ViewKind::List, "l", "- [x] one\n- [ ] theirs\n"),
    });
    let both = "- [x] one\n- [ ] ours\n- [ ] theirs\n";
    assert_eq!(shown(&m), both);
    assert_eq!(
        stored(&std::mem::take(&mut m.view_calls)),
        pair("l", both),
        "and the daemon gets it"
    );
    let theirs = "- [x] one\n- [ ] theirs\n- [ ] ours\n";
    m.apply(Event::ViewUpdated {
        view: card(5, ViewKind::List, "l", theirs),
    });
    assert_eq!(shown(&m), theirs);
    assert!(m.view_calls.is_empty());
}

#[test]
fn two_ticks_before_the_first_answer_both_count() {
    let mut m = model();
    let list = card(5, ViewKind::List, "l", "- [ ] one\n- [ ] two\n");
    lists(&mut m, vec![list]);
    viewer::toggle_item(&mut m, 5, 0);
    let calls = viewer::toggle_item(&mut m, 5, 1);
    assert_eq!(stored(&calls), pair("l", "- [x] one\n- [x] two\n"));
}

#[test]
fn a_description_that_got_lost_goes_again() {
    let mut m = model();
    let calls = m.save_description(1, "about this");
    m.on_unwritten(&calls[0], None);
    let list = Call::NodeList { project_id: 1 };
    let nodes = m.nodes.clone();
    assert!(m.on_response(&list, Ok(json!(nodes))).contains(&calls[0]));
    assert_eq!(m.abouts_unsaved().count(), 1);
    let mut named = m.nodes[0].clone();
    named.content.description = Some("about this".into());
    m.on_response(&calls[0], Ok(json!(named)));
    assert_eq!(m.abouts_unsaved().count(), 0);
}

#[test]
fn a_note_without_a_chat_says_its_other_text_waits_for_a_chat() {
    let note = |text: &str| View {
        node_id: None,
        linked_id: None,
        ..card(5, ViewKind::Note, text, text)
    };
    let mut m = model();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
    lists(&mut m, vec![note("A")]);

    write(&mut m, "ours");
    m.apply(Event::ViewUpdated {
        view: note("theirs"),
    });
    assert_eq!(std::mem::take(&mut m.view_calls), []);
    assert_eq!(
        m.status,
        "this note was changed in another window too: that text is kept until there is a chat for its note"
    );

    m.apply(Event::NodeCreated {
        node: node(8, None, Role::User),
    });
    let calls = std::mem::take(&mut m.view_calls);
    let [
        Call::ViewCreate {
            project_id,
            node_id,
            linked_id,
            item,
            ..
        },
    ] = &calls[..]
    else {
        panic!("one note for the other text: {calls:?}");
    };
    assert_eq!((*project_id, *node_id, *linked_id), (1, Some(8), None));
    assert_eq!(item.text.as_deref(), Some("theirs"));

    write(&mut m, "ours again");
    m.apply(Event::ViewUpdated {
        view: note("theirs again"),
    });
    let calls = std::mem::take(&mut m.view_calls);
    let [Call::ViewCreate { node_id, item, .. }] = &calls[..] else {
        panic!("one note for the other text: {calls:?}");
    };
    assert_eq!(*node_id, Some(8));
    assert_eq!(item.text.as_deref(), Some("theirs again"));
    assert_eq!(
        m.status,
        "this note was changed in another window too: that text is in a note of its own"
    );
}
