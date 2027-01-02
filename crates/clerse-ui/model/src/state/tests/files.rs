use super::*;
use crate::state::unsent::{TypedInFile, What};
use crate::state::{FarFile, FileAt};
use clerse_protocol::{View, ViewItem, ViewKind, ViewState};
use std::path::Path;

const LIST: Call = Call::ViewList { project_id: 1 };

fn file_card() -> View {
    View {
        id: 5,
        project_id: 1,
        node_id: Some(2),
        linked_id: Some(1),
        state: ViewState::Open,
        item: ViewItem {
            kind: ViewKind::File,
            title: "a.md".into(),
            node_id: None,
            tool_use_id: None,
            path: Some("/w/a.md".into()),
            text: None,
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

fn with_card() -> Model {
    let mut m = model();
    m.on_response(&LIST, Ok(json!([file_card()])));
    m
}

fn type_in(m: &mut Model, path: &str, text: &str) -> Vec<Call> {
    m.type_in_file(5, Path::new(path), "was", text)
}

fn unsaved(m: &Model) -> Vec<(String, String, String)> {
    let file = |what| match what {
        What::File(TypedInFile {
            path, base, text, ..
        }) => (path.display().to_string(), base, text),
        other => panic!("{other:?}"),
    };
    m.files_unsaved().map(|(_, what)| file(what)).collect()
}

fn one(path: &str, base: &str, text: &str) -> Vec<(String, String, String)> {
    vec![(path.into(), base.into(), text.into())]
}

fn notes(calls: &[Call]) -> Vec<(Option<NodeId>, String)> {
    let note = |c: &Call| match c {
        Call::ViewCreate { node_id, item, .. } if item.kind == ViewKind::Note => {
            (*node_id, item.text.clone().unwrap())
        }
        other => panic!("{other:?}"),
    };
    calls.iter().map(note).collect()
}

#[test]
fn what_is_typed_while_a_file_is_saved_is_typed_on_what_was_sent() {
    let mut m = with_card();
    type_in(&mut m, "/w/a.md", "sent");
    assert_eq!(m.begin_save_unless_one_runs(5).unwrap().text, "sent");
    assert_eq!(m.begin_save_unless_one_runs(5), None);
    type_in(&mut m, "/w/a.md", "sent and more");
    m.file_has(5, Path::new("/w/a.md"), "sent".into());
    assert_eq!(unsaved(&m), one("/w/a.md", "sent", "sent and more"));
    assert!(m.begin_save_unless_one_runs(5).is_some());
    m.file_has(5, Path::new("/w/a.md"), "sent and more".into());
    assert_eq!(unsaved(&m), []);
}

#[test]
fn what_is_typed_while_the_same_lines_change_is_in_the_note_too() {
    let mut m = with_card();
    type_in(&mut m, "/w/a.md", "sent");
    m.begin_save_unless_one_runs(5);
    type_in(&mut m, "/w/a.md", "sent and more");
    assert_eq!(m.same_lines_in_file(5, Path::new("/w/a.md"), "sent"), []);
    assert_eq!(unsaved(&m), one("/w/a.md", "was", "sent and more"));
    assert!(m.begin_save_unless_one_runs(5).is_some());
    let calls = m.same_lines_in_file(5, Path::new("/w/a.md"), "sent and more");
    assert_eq!(notes(&calls), [(Some(2), "sent and more".into())]);
    assert_eq!(unsaved(&m), []);
}

#[test]
fn a_note_of_typed_text_waits_until_the_cards_are_read() {
    let mut m = with_card();
    type_in(&mut m, "/w/a.md", "typed");
    m.begin_save_unless_one_runs(5);
    m.on_disconnected("gone");
    assert_eq!(m.same_lines_in_file(5, Path::new("/w/a.md"), "typed"), []);
    assert_eq!(unsaved(&m), one("/w/a.md", "was", "typed"));
}

#[test]
fn a_card_without_a_chat_gets_its_note_in_the_newest_chat_on_the_canvas() {
    let mut m = with_card();
    let mut closed = node(9, None, Role::User);
    closed.content.off_canvas = true;
    let reply = node(10, Some(4), Role::Assistant);
    let chats = [node(8, None, Role::User), node(4, None, Role::User)];
    let nodes = [&chats[..], &[closed, reply]].concat();
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    m.selected = None;
    for text in ["typed", "typed later"] {
        type_in(&mut m, "/w/a.md", text);
        m.begin_save_unless_one_runs(5);
        let calls = m.same_lines_in_file(5, Path::new("/w/a.md"), text);
        assert_eq!(notes(&calls), [(Some(8), text.into())]);
    }
}

#[test]
fn all_texts_that_had_no_chat_get_their_notes_with_the_first_chat() {
    let mut m = with_card();
    m.apply(Event::NodeDeleted { node_id: 1 });
    for text in ["typed", "typed later"] {
        type_in(&mut m, "/w/a.md", text);
        m.begin_save_unless_one_runs(5);
        assert_eq!(m.same_lines_in_file(5, Path::new("/w/a.md"), text), []);
    }
    let chat = || Event::NodeCreated {
        node: node(8, None, Role::User),
    };
    m.apply(chat());
    let calls = std::mem::take(&mut m.view_calls);
    let both = ["typed", "typed later"].map(|text| (Some(8), text.to_string()));
    assert_eq!(notes(&calls), both);
    m.apply(chat());
    assert_eq!(m.view_calls, [], "each once");
}

#[test]
fn text_typed_in_another_file_of_the_card_goes_into_a_note() {
    let mut m = with_card();
    type_in(&mut m, "/w/a.md", "of a");
    let calls = type_in(&mut m, "/w/b.md", "of b");
    assert_eq!(notes(&calls), [(Some(2), "of a".into())]);
    assert_eq!(unsaved(&m), one("/w/b.md", "was", "of b"));
}

#[test]
fn of_two_texts_kept_for_one_card_the_second_goes_into_a_note() {
    let mut m = with_card();
    let kept = |text: &str| TypedInFile {
        card: (&file_card()).into(),
        path: "/w/a.md".into(),
        base: "was".into(),
        text: text.into(),
    };
    assert_eq!(m.type_in_file_again(kept("first")), []);
    let calls = m.type_in_file_again(kept("second"));
    assert_eq!(notes(&calls), [(Some(2), "second".into())]);
    assert_eq!(unsaved(&m), one("/w/a.md", "was", "first"));
}

fn leaves_what_is_typed_in_another_file(answer: impl Fn(&mut Model, &Path) -> Vec<Call>) {
    let b = "/w/b.md";
    for text in ["sent", "of b"] {
        for (is_being_saved, not_saved) in [(false, None), (true, None), (false, Some("full"))] {
            let case = format!("{text}, {is_being_saved}, {not_saved:?}");
            let mut m = with_card();
            type_in(&mut m, "/w/a.md", "sent");
            m.begin_save_unless_one_runs(5);
            let calls = type_in(&mut m, b, text);
            assert_eq!(notes(&calls), [(Some(2), "sent".into())], "{case}");
            if is_being_saved {
                assert!(m.begin_save_unless_one_runs(5).is_some(), "{case}");
            }
            if let Some(why) = not_saved {
                m.file_not_saved(5, Path::new(b), why.into());
            }
            assert_eq!(answer(&mut m, Path::new("/w/a.md")), [], "{case}");
            assert_eq!(unsaved(&m), one(b, "was", text), "{case}");
            let typed = m.typed_in_file(5).unwrap();
            assert_eq!(typed.not_saved.as_deref(), not_saved, "{case}");
            let next = m.begin_save_unless_one_runs(5);
            assert_eq!(next.is_none(), is_being_saved, "{case}");
        }
    }
}

#[test]
fn a_file_that_has_its_text_leaves_what_is_typed_in_another_file() {
    leaves_what_is_typed_in_another_file(|m, a| {
        m.file_has(5, a, "sent".into());
        vec![]
    });
}

#[test]
fn a_file_that_is_not_saved_leaves_what_is_typed_in_another_file() {
    leaves_what_is_typed_in_another_file(|m, a| {
        m.file_not_saved(5, a, "read only".into());
        vec![]
    });
}

#[test]
fn a_file_changed_in_the_same_lines_leaves_what_is_typed_in_another_file() {
    leaves_what_is_typed_in_another_file(|m, a| m.same_lines_in_file(5, a, "sent"));
}

#[test]
fn a_text_kept_for_a_file_of_another_machine_goes_into_a_note() {
    let id = |digit: &str| {
        let hex = clerse_protocol::Hex32::try_from(digit.repeat(32));
        clerse_protocol::MachineId(hex.unwrap())
    };
    let of = |machine: &str| {
        FileAt::Far(FarFile {
            machine: id(machine),
            project: 1,
            path: "/w/a.md".into(),
        })
    };
    let kept = |path: FileAt| TypedInFile {
        card: (&file_card()).into(),
        path,
        base: "was".into(),
        text: "typed".into(),
    };
    let far = || {
        let mut m = with_card();
        m.is_of_far_machine("Server");
        m.meet(&crate::app::client::remote::Met {
            machine: id("a"),
            can: vec![clerse_protocol::Can::Files],
            at: None,
            clock_ahead: 0,
        });
        m
    };
    for (mut m, file, goes_on) in [
        (far(), of("a"), true),
        (far(), of("b"), false),
        (far(), "/w/a.md".into(), false),
        (with_card(), of("a"), false),
        (with_card(), "/w/a.md".into(), true),
    ] {
        let calls = m.type_in_file_again(kept(file.clone()));
        assert_eq!(m.typed_in_file(5).is_some(), goes_on, "{file:?}");
        assert_eq!(notes(&calls).len(), usize::from(!goes_on), "{file:?}");
        let written = serde_json::to_string(&file).unwrap();
        let read: FileAt = serde_json::from_str(&written).unwrap();
        assert_eq!(read, file, "as it is kept over a restart");
    }
}
