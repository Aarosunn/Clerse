use std::path::Path;

use clerse_daemon::start;
use clerse_protocol::{Call, Event, View, ViewId};
use serde_json::json;

use crate::section_restart_tests::{Client, config};
use crate::state::Model;
use crate::viewer::place::rename;

const CARD: ViewId = 1;

struct Window {
    client: Client,
    model: Model,
}

impl Window {
    fn open(dir: &Path, project_id: i64) -> Window {
        let mut client = Client::connect(dir);
        let model = client.model(project_id);
        let mut window = Window { client, model };
        window.send(vec![Call::ViewList { project_id }]);
        window
    }

    fn send(&mut self, calls: Vec<Call>) -> Vec<Call> {
        let mut next = vec![];
        for call in calls {
            let answer = self.client.ask(call.clone());
            next.extend(self.model.on_response(&call, answer));
        }
        next
    }

    fn send_all(&mut self, mut calls: Vec<Call>) {
        for _ in 0..5 {
            calls = self.send(calls);
        }
        assert!(calls.is_empty(), "it comes to an end: {calls:?}");
    }

    fn hears_of(&mut self, other: &Window) {
        let view = other.card().clone();
        self.model.apply(Event::ViewUpdated { view });
    }

    fn card(&self) -> &View {
        let mut views = self.model.views.iter();
        views.find(|v| v.id == CARD).expect("the card")
    }

    fn name_and_text(&self) -> (&str, &str) {
        let item = &self.card().item;
        (&item.title, item.text.as_deref().unwrap_or_default())
    }
}

fn with_two_windows(test: impl FnOnce(Window, Window)) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("proj")).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let daemon = rt.block_on(start(config(dir.path()))).expect("it starts");
    let mut c = Client::connect(dir.path());
    let project = c.call(Call::ProjectAdd {
        path: dir.path().join("proj").display().to_string(),
        collection_id: None,
    });
    let pid = project["id"].as_i64().unwrap();
    let note = json!({"method": "view.create", "params": {"project_id": pid,
        "item": {"kind": "note", "title": "old name", "text": "old text"}}});
    let made = c.call(serde_json::from_value(note).unwrap());
    assert_eq!(made["id"], CARD);
    drop(c);
    test(Window::open(dir.path(), pid), Window::open(dir.path(), pid));
    rt.block_on(daemon.shutdown());
}

fn write(window: &mut Window, text: &str) {
    let calls = crate::viewer::apply_note_edits(&mut window.model, vec![(CARD, text.into())]);
    window.send_all(calls);
}

#[test]
fn a_card_that_another_window_changed_is_renamed_at_the_first_try() {
    with_two_windows(|mut other, mut here| {
        write(&mut other, "their text");
        here.hears_of(&other);
        let calls = rename(&mut here.model, CARD, "our name");
        here.send_all(calls);
        assert_eq!(here.name_and_text(), ("our name", "their text"));
        assert_eq!(here.model.status, "");
        let list = Call::ViewList {
            project_id: here.card().project_id,
        };
        other.send_all(vec![list]);
        assert_eq!(other.name_and_text(), ("our name", "their text"));

        let calls = here.model.undo();
        here.send_all(calls);
        assert_eq!(here.name_and_text(), ("old name", "their text"));
    });
}

#[test]
fn a_rename_that_is_refused_twice_is_told_and_not_sent_a_third_time() {
    with_two_windows(|mut other, mut here| {
        write(&mut other, "their text");
        let calls = rename(&mut here.model, CARD, "our name");
        let read = here.send(calls);
        assert_eq!(here.model.status, "", "not told yet: it goes once more");
        let once_more = here.send(read);
        assert_eq!(once_more.len(), 1, "{once_more:?}");
        write(&mut other, "their next text");

        here.send_all(once_more);
        assert_eq!(
            here.model.status,
            "not saved: this card was changed in another window in the meantime, please do it again"
        );
        assert_eq!(here.name_and_text(), ("old name", "their next text"));
        assert!(here.model.undo().is_empty(), "nothing was done");

        let calls = rename(&mut here.model, CARD, "our name");
        here.send_all(calls);
        assert_eq!(here.name_and_text(), ("our name", "their next text"));
    });
}
