use clerse_protocol::{AsideId, Call, NodeId, NodeStatus, View, ViewId, ViewItem, ViewKind};
use clerse_theme::components::is_figure;

use super::title;
use crate::derive::Lack;
use crate::markdown::{Block, parse};
use crate::state::Model;
use crate::undo::{Entry, Surface};
use crate::viewer::item_call;

const CHANGE: &str = "change a figure";

#[derive(Debug, PartialEq)]
pub(crate) enum Change {
    To(String),
    CannotBeDrawn,
}

pub(crate) fn change_in(answer: &str) -> Option<Change> {
    let block = parse(answer, false).into_iter().find_map(|b| match b {
        Block::CodeBlock { lang, text } if is_figure(lang.as_deref()) => Some(text),
        _ => None,
    })?;
    Some(match clerse_genui::figure::draws(&block) {
        true => Change::To(block),
        false => Change::CannotBeDrawn,
    })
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
        let mut asides = self.asides.iter();
        asides.any(|a| a.view_id == Some(view) && a.status == NodeStatus::Streaming)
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

    pub(crate) fn figures_answered(&mut self) -> Vec<Call> {
        if self.figure_asks.is_empty() || !self.connected {
            return vec![];
        }
        let done: Vec<(AsideId, ViewId, Option<Change>)> = (self.asides.iter())
            .filter(|a| a.status != NodeStatus::Streaming && self.figure_asks.contains(&a.id))
            .filter_map(|a| {
                let change = match a.status {
                    NodeStatus::Done => change_in(&a.content.text),
                    _ => None,
                };
                Some((a.id, a.view_id?, change))
            })
            .collect();
        let mut calls = vec![];
        for (aside, view, change) in done {
            let Some(item) = self.figure(view).map(|v| v.item.clone()) else {
                let known = self.project.map(|project_id| Call::ViewList { project_id });
                if known.is_some_and(|list| self.listed.contains(&list)) {
                    self.figure_asks.remove(&aside);
                }
                continue;
            };
            self.figure_asks.remove(&aside);
            let was = item.text.clone().unwrap_or_default();
            match change {
                None => {}
                Some(Change::CannotBeDrawn) => {
                    self.status = "the change cannot be drawn: the figure stays as it was".into();
                }
                Some(Change::To(text)) if text.trim() == was.trim() => {
                    self.status = "the answer is the same figure".into();
                }
                Some(Change::To(text)) => {
                    let versions = item.versions.iter().cloned().chain([was]).collect();
                    calls.extend(self.change_figure(view, with_text(&item, text, versions)));
                    self.status = "the figure changed: u undoes it".into();
                }
            }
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
        self.change_figure(view, with_text(&item, before, versions))
    }
}
