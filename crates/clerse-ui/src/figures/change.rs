use clerse_protocol::{Aside, AsideId, Call, NodeId, NodeStatus, View, ViewId, ViewItem, ViewKind};
use clerse_theme::components::figures_in;

use super::card::title;
use crate::derive::Lack;
use crate::markdown::parse;
use crate::state::Model;
use crate::undo::{Entry, Surface};
use crate::viewer::item_call;

const CHANGE: &str = "change a figure";
const TRIES: u8 = 3;

#[derive(Debug, PartialEq)]
pub(crate) enum Change {
    To(String),
    Same,
    CannotBeDrawn,
    NotSaved,
}

#[derive(Debug, Default)]
pub(crate) struct Ask {
    tries: u8,
    step: u64,
    to: Option<String>,
    update: Update,
}

#[derive(Debug, Default)]
enum Update {
    #[default]
    Due,
    Sent(Box<Call>),
    NotStoredSoReadFirst,
}

fn change_in(answer: &str, now: &str) -> Option<Change> {
    let blocks = parse(&crate::terminal_text::shown(answer), false);
    let figures = figures_in(&blocks);
    let mut last = figures.first().map(|_| Change::CannotBeDrawn);
    for (_, text) in figures {
        if clerse_genui::figure::draws(text) {
            if text.trim() != now.trim() {
                return Some(Change::To(text.to_string()));
            }
            last = Some(Change::Same);
        }
    }
    last
}

fn with_text(item: &ViewItem, text: String, versions: Vec<String>) -> ViewItem {
    let was = item.text.as_deref().unwrap_or_default();
    ViewItem {
        title: match item.title == title(was) {
            true => title(&text),
            false => item.title.clone(),
        },
        text: Some(text),
        versions,
        ..item.clone()
    }
}

pub(crate) fn has_been(item: &ViewItem, text: &str) -> bool {
    let now = item.text.as_deref().filter(|_| !item.versions.is_empty());
    (item.versions.iter().map(String::as_str).chain(now)).any(|v| v.trim() == text.trim())
}

impl Model {
    pub(crate) fn figure(&self, view: ViewId) -> Option<&View> {
        let mut views = self.views.iter();
        views.find(|v| v.id == view && v.item.kind == ViewKind::Figure)
    }

    pub(crate) fn figure_asks_from(&self, v: &View) -> Option<NodeId> {
        let from = [v.item.node_id, v.node_id, v.linked_id];
        (from.into_iter().flatten()).find(|n| self.index_of(*n).is_some())
    }

    pub(crate) fn figure_takes_btw(&self, v: &View) -> bool {
        let node = self.figure_asks_from(v);
        node.is_some_and(|n| self.lacks(n, Lack::Asides).is_none())
    }

    pub(crate) fn figure_is_asked(&self, view: ViewId) -> bool {
        let runs = |a: &Aside| a.view_id == Some(view) && a.status == NodeStatus::Streaming;
        self.asks_out.iter().any(|o| o.view == Some(view)) || self.asides.iter().any(runs)
    }

    pub(crate) fn figure_changes(&self, view: ViewId) -> bool {
        let due = |a: &Aside| a.view_id == Some(view) && self.figure_asks.contains_key(&a.id);
        self.asides.iter().any(due)
    }

    fn ask_of(&self, update: &Call) -> Option<AsideId> {
        let sent = |ask: &Ask| matches!(&ask.update, Update::Sent(c) if **c == *update);
        let mut asks = self.figure_asks.iter();
        asks.find(|(_, ask)| sent(ask)).map(|(id, _)| *id)
    }

    pub(crate) fn figure_not_stored(&mut self, update: &Call) -> bool {
        let id = self.ask_of(update);
        if let Some(ask) = id.and_then(|id| self.figure_asks.get_mut(&id)) {
            ask.update = Update::NotStoredSoReadFirst;
        }
        id.is_some()
    }

    fn figure_done(&mut self, id: AsideId, change: Change) {
        self.figure_asks.remove(&id);
        self.figure_answers.insert(id, change);
    }

    pub(crate) fn figure_stored(&mut self, update: &Call) {
        if let Some(id) = self.ask_of(update)
            && let Call::ViewUpdate {
                item: Some(item), ..
            } = update
        {
            let text = item.text.clone().unwrap_or_default();
            self.figure_done(id, Change::To(text));
        }
    }

    pub(crate) fn figure_refused(&mut self, update: &Call) {
        if let Some(id) = self.ask_of(update) {
            self.figure_done(id, Change::NotSaved);
        }
    }

    pub(crate) fn figure_undone(&mut self, step: &Entry) {
        step.redo.iter().for_each(|c| self.figure_stored(c));
    }

    pub(crate) fn figures_read(&mut self) {
        for ask in self.figure_asks.values_mut() {
            if matches!(ask.update, Update::NotStoredSoReadFirst) {
                ask.update = Update::Due;
            }
        }
    }

    pub(super) fn change_figure(&mut self, view: ViewId, to: ViewItem) -> Vec<Call> {
        let Some((project, was)) = (self.figure(view)).map(|v| (v.project_id, v.item.clone()))
        else {
            return vec![];
        };
        let redo = vec![item_call(view, to)];
        let entry = Entry::new(CHANGE, vec![item_call(view, was)], redo.clone());
        self.undo.push(Surface::Canvas(project), entry);
        redo
    }

    fn asks_from_before_the_start(&mut self) {
        let Some(project_id) = self.project else {
            return;
        };
        let mut lists = [
            Call::AsideList { project_id },
            Call::ViewList { project_id },
        ]
        .into_iter();
        let done = self.figures_caught_up.contains(&project_id);
        if done || !lists.all(|list| self.listed.contains(&list)) {
            return;
        }
        let still_counts = |a: &&Aside| {
            let Some(card) = a.view_id.and_then(|v| self.figure(v)) else {
                return false;
            };
            let now = card.item.text.as_deref().unwrap_or_default();
            match a.status {
                NodeStatus::Streaming => true,
                NodeStatus::Done => {
                    a.content.finished_at > Some(card.updated_at)
                        && matches!(change_in(&a.content.text, now), Some(Change::To(_)))
                }
                _ => false,
            }
        };
        let asks: Vec<AsideId> = (self.asides.iter())
            .filter(still_counts)
            .map(|a| a.id)
            .collect();
        for id in asks {
            self.figure_asks.entry(id).or_default();
        }
        self.figures_caught_up.insert(project_id);
    }

    pub(crate) fn figures_answered(&mut self) -> Vec<Call> {
        if !self.connected {
            return vec![];
        }
        self.asks_from_before_the_start();
        let is_due = |id| {
            let ask: Option<&Ask> = self.figure_asks.get(id);
            ask.is_some_and(|ask| matches!(ask.update, Update::Due))
        };
        let done: Vec<Aside> = (self.asides.iter())
            .filter(|a| a.status != NodeStatus::Streaming && is_due(&a.id))
            .cloned()
            .collect();
        done.into_iter()
            .flat_map(|a| self.figure_answered(&a))
            .collect()
    }

    fn figure_answered(&mut self, a: &Aside) -> Vec<Call> {
        let Some((view, item)) = (a.view_id).and_then(|v| Some((v, self.figure(v)?.item.clone())))
        else {
            if self.views_read() {
                self.figure_asks.remove(&a.id);
            }
            return vec![];
        };
        let was = item.text.clone().unwrap_or_default();
        let ask = self.figure_asks.get(&a.id);
        let tries = ask.map_or(0, |ask| ask.tries);
        let change = match (a.status, ask.and_then(|ask| ask.to.as_deref())) {
            (NodeStatus::Done, Some(to)) => Some(match to.trim() == was.trim() {
                true => Change::Same,
                false => Change::To(to.to_string()),
            }),
            (NodeStatus::Done, None) => change_in(&a.content.text, &was),
            _ => None,
        };
        let (said, change) = match change {
            None => {
                self.figure_asks.remove(&a.id);
                return vec![];
            }
            Some(Change::To(text)) if tries < TRIES => {
                let versions = item.versions.iter().cloned().chain([was]).collect();
                self.status = "the figure changed: u undoes it".into();
                return self.answer_goes_out(a.id, view, with_text(&item, text, versions));
            }
            Some(Change::Same) if tries > 0 => ("the figure changed", Change::To(was)),
            Some(Change::Same) => ("the answer is the same figure", Change::Same),
            Some(Change::CannotBeDrawn) => (
                "the change cannot be drawn: the figure stays as it was",
                Change::CannotBeDrawn,
            ),
            Some(Change::To(_) | Change::NotSaved) => (
                "the change could not be saved: the figure stays as it was",
                Change::NotSaved,
            ),
        };
        self.status = said.into();
        self.figure_done(a.id, change);
        vec![]
    }

    fn answer_goes_out(&mut self, id: AsideId, view: ViewId, to: ViewItem) -> Vec<Call> {
        if let Some(ask) = self.figure_asks.get(&id) {
            self.undo.drop_entry(ask.step);
        }
        let text = to.text.clone();
        let calls = self.change_figure(view, to);
        let canvas = self.figure(view).map(|v| Surface::Canvas(v.project_id));
        let made = canvas.and_then(|s| self.undo.next(s, true));
        let step = made.map_or(0, Entry::id);
        if let (Some(ask), Some(update)) = (self.figure_asks.get_mut(&id), calls.first()) {
            ask.tries += 1;
            ask.step = step;
            ask.to = text;
            ask.update = Update::Sent(Box::new(update.clone()));
        }
        calls
    }

    pub(crate) fn figure_before(&mut self, view: ViewId) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        let Some(item) = self.figure(view).map(|v| v.item.clone()) else {
            return vec![];
        };
        let mut versions = item.versions.clone();
        let Some(before) = versions.pop() else {
            return vec![];
        };
        self.status.clear();
        self.change_figure(view, with_text(&item, before, versions))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::{Event, NodeContent, ViewState};
    use serde_json::json;

    const OLD: &str = "root = Stat(\"Old\", 1)";
    const FIRST: &str = "root = Stat(\"First\", 1)";
    const SECOND: &str = "root = Stat(\"Second\", 1)";
    const OTHER: &str = "root = Stat(\"Other\", 1)";

    fn card(item: ViewItem) -> View {
        View {
            id: 9,
            project_id: 1,
            node_id: Some(2),
            linked_id: Some(1),
            state: ViewState::Open,
            item,
            place: None,
            calls: vec![],
            plan: vec![],
            created_at: 0,
            updated_at: 10,
        }
    }

    fn base_item(text: &str) -> ViewItem {
        ViewItem {
            kind: ViewKind::Figure,
            title: title(text),
            node_id: Some(2),
            tool_use_id: None,
            path: None,
            text: Some(text.into()),
            media_type: None,
            data: None,
            versions: vec![],
            data_bytes: None,
        }
    }

    fn setup() -> (Model, ViewItem) {
        let mut m = crate::state::tests::model();
        let old = base_item(OLD);
        m.on_response(&Call::AsideList { project_id: 1 }, Ok(json!([])));
        m.on_response(
            &Call::ViewList { project_id: 1 },
            Ok(json!([card(old.clone())])),
        );
        (m, old)
    }

    fn ask_aside(m: &mut Model, id: i64) {
        let call = Call::AsideAsk {
            node_id: 2,
            prompt: "change".into(),
            view_id: Some(9),
            formula: None,
        };
        let aside = Aside {
            id,
            project_id: 1,
            node_id: Some(2),
            question: "change".into(),
            status: NodeStatus::Streaming,
            content: NodeContent::default(),
            created_at: 0,
            account_id: 1,
            branch_node_id: None,
            view_id: Some(9),
        };
        m.on_response(&call, Ok(json!(aside)));
    }

    fn finish_aside(m: &mut Model, id: i64, text: &str) -> Vec<Call> {
        let aside = Aside {
            id,
            project_id: 1,
            node_id: Some(2),
            question: "change".into(),
            status: NodeStatus::Done,
            content: NodeContent {
                text: text.into(),
                ..Default::default()
            },
            created_at: 0,
            account_id: 1,
            branch_node_id: None,
            view_id: Some(9),
        };
        m.apply(Event::AsideUpdated { aside });
        m.figures_answered()
    }

    fn block(source: &str) -> String {
        format!("```ui\n{source}\n```")
    }

    #[test]
    fn an_answer_with_two_figures_keeps_the_first_when_applied_again() {
        let two = format!("One:\n\n{}\n\nTwo:\n\n{}", block(FIRST), block(SECOND));

        let (mut m, old) = setup();
        ask_aside(&mut m, 5);
        let calls = finish_aside(&mut m, 5, &two);
        let [
            Call::ViewUpdate {
                view_id: 9,
                item: Some(first),
                ..
            },
        ] = &calls[..]
        else {
            panic!("{calls:?}");
        };
        assert_eq!(first.text.as_deref().map(str::trim), Some(FIRST));
        assert_eq!(first.versions, [OLD]);

        m.on_lost(77, &calls[0]);
        m.on_response(
            &Call::ViewList { project_id: 1 },
            Ok(json!([card(first.clone())])),
        );
        assert_eq!(m.figures_answered(), []);
        assert_eq!(m.figure(9).unwrap().item, *first);
        assert_eq!(m.status, "the figure changed");
        assert!(m.figure_asks.is_empty());
        assert_eq!(
            m.figure_answers.get(&5),
            Some(&Change::To(first.text.clone().unwrap()))
        );
        let undo = m.undo();
        assert_eq!(
            undo,
            [Call::ViewUpdate {
                view_id: 9,
                state: None,
                item: Some(old),
                linked_id: None,
                unlink: false,
                place: None,
                tile: false,
                seen: None
            }]
        );

        let (mut m, old) = setup();
        ask_aside(&mut m, 6);
        let calls = finish_aside(&mut m, 6, &two);
        assert_eq!(calls.len(), 1);
        m.on_lost(78, &calls[0]);
        let other = base_item(OTHER);
        m.on_response(&Call::ViewList { project_id: 1 }, Ok(json!([card(other)])));
        let retry = m.figures_answered();
        let [
            Call::ViewUpdate {
                view_id: 9,
                item: Some(retried),
                ..
            },
        ] = &retry[..]
        else {
            panic!("{retry:?}");
        };
        assert_eq!(retried.text.as_deref().map(str::trim), Some(FIRST));
        assert_eq!(retried.versions, [OTHER]);

        m.on_lost(79, &retry[0]);
        m.on_response(
            &Call::ViewList { project_id: 1 },
            Ok(json!([card(retried.clone())])),
        );
        assert_eq!(m.figures_answered(), []);
        assert_eq!(m.figure(9).unwrap().item, *retried);

        let repeats_old = format!("Was:\n\n{}\n\nNow:\n\n{}", block(OLD), block(FIRST));
        for arrived in [false, true] {
            let (mut m, _) = setup();
            ask_aside(&mut m, 7);
            let calls = finish_aside(&mut m, 7, &repeats_old);
            let [
                Call::ViewUpdate {
                    view_id: 9,
                    item: Some(new),
                    ..
                },
            ] = &calls[..]
            else {
                panic!("{calls:?}");
            };
            assert_eq!(new.text.as_deref().map(str::trim), Some(FIRST));
            m.on_lost(80, &calls[0]);
            let listed = if arrived { new.clone() } else { old.clone() };
            m.on_response(&Call::ViewList { project_id: 1 }, Ok(json!([card(listed)])));
            let again = m.figures_answered();
            if arrived {
                assert_eq!(again, []);
            } else {
                assert_eq!(again, calls);
            }
        }
    }
}
