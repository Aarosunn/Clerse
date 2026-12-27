use clerse_protocol::{Aside, AsideId, Call, NodeId, NodeStatus, View, ViewId, ViewItem, ViewKind};
use clerse_theme::components::figures_in;

use super::title;
use crate::derive::Lack;
use crate::markdown::parse;
use crate::state::Model;
use crate::undo::{Entry, Surface};
use crate::viewer::item_call;

const CHANGE: &str = "change a figure";

#[derive(Debug, PartialEq)]
pub(crate) enum Change {
    To(String),
    Same,
    CannotBeDrawn,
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
        self.figure_asks.extend(asks);
        self.figures_caught_up.insert(project_id);
    }

    pub(crate) fn figures_answered(&mut self) -> Vec<Call> {
        if !self.connected {
            return vec![];
        }
        self.asks_from_before_the_start();
        let done: Vec<Aside> = (self.asides.iter())
            .filter(|a| a.status != NodeStatus::Streaming && self.figure_asks.contains(&a.id))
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
        self.figure_asks.remove(&a.id);
        let was = item.text.clone().unwrap_or_default();
        let change = match a.status {
            NodeStatus::Done => change_in(&a.content.text, &was),
            _ => None,
        };
        let Some(change) = change else {
            return vec![];
        };
        let calls = match &change {
            Change::CannotBeDrawn => {
                self.status = "the change cannot be drawn: the figure stays as it was".into();
                vec![]
            }
            Change::Same => {
                self.status = "the answer is the same figure".into();
                vec![]
            }
            Change::To(text) => {
                self.status = "the figure changed: u undoes it".into();
                let versions = item.versions.iter().cloned().chain([was]).collect();
                self.change_figure(view, with_text(&item, text.clone(), versions))
            }
        };
        self.figure_answers.insert(a.id, change);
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
        self.change_figure(view, with_text(&item, before, versions))
    }
}
