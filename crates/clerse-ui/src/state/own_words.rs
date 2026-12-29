use clerse_protocol::{AgentId, Call, NodeId, PermissionRequest, ProjectId};
use serde::{Deserialize, Serialize};

use super::unsent::What;
use super::{HalfGiven, Model, Ticks};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Asked {
    pub(super) project_id: ProjectId,
    pub(super) node_id: NodeId,
    pub(super) agent_id: Option<AgentId>,
    pub(super) tool_use_id: Option<String>,
    #[serde(default)]
    pub(super) requested_at: Option<i64>,
}

impl From<&PermissionRequest> for Asked {
    fn from(r: &PermissionRequest) -> Self {
        Asked {
            project_id: r.project_id,
            node_id: r.node_id,
            agent_id: r.agent_id,
            tool_use_id: r.tool_use_id.clone(),
            requested_at: r.requested_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OwnWords {
    request: String,
    asked: Asked,
    field: Option<String>,
    so_far: HalfGiven,
    for_box: String,
}

impl OwnWords {
    pub(crate) fn on(&self, request: &str) -> bool {
        self.request == request
    }
}

impl Model {
    pub(crate) fn requests_read(&self) -> bool {
        (self.listed.iter()).any(|c| matches!(c, Call::EventsSubscribe { .. }))
    }

    pub(crate) fn own_words_unsent<'a>(
        &'a self,
        open: Option<(&'a str, &'a str)>,
    ) -> impl Iterator<Item = (NodeId, What)> + 'a {
        let on_card = |r: &&PermissionRequest| !self.lost_answers.contains_key(&r.request_id);
        (self.permissions.iter().filter(on_card)).filter_map(move |req| {
            let id = &req.request_id;
            let in_field = open.filter(|(on, _)| on == id).map(|(_, words)| words);
            let put_away = self.lost_reasons.get(id).map(|(_, words)| words.as_str());
            let typed = in_field.or(put_away).into_iter();
            let typed = typed.chain(self.menu.reason_typed(id));
            let typed: Vec<&str> = typed.filter(|words| !words.trim().is_empty()).collect();
            let field = (!typed.is_empty()).then(|| typed.join(" "));
            let mut all = Vec::from_iter(field.clone());
            all.extend(self.own_words_given(req));
            let (cursor, answers, ticked) = self.half_given(id);
            (!all.is_empty()).then(|| {
                let words = OwnWords {
                    request: id.clone(),
                    asked: req.into(),
                    field,
                    so_far: (cursor, answers.clone(), ticked.clone()),
                    for_box: all.join("\n\n"),
                };
                (req.node_id, What::OwnWords(words))
            })
        })
    }

    pub(crate) fn own_words_before(&mut self, words: OwnWords, field_open: bool) {
        let id = words.request;
        let (_, answers, ticked) = self.half_given(&id);
        let begun = field_open
            || self.menu.answers(&id)
            || self.lost_reasons.contains_key(&id)
            || self.sent_words.contains_key(&id)
            || !answers.is_empty()
            || *ticked != Ticks::default();
        let same = |p: &PermissionRequest| p.request_id == id && words.asked == p.into();
        let node = words.asked.node_id;
        if begun || !self.permissions.iter().any(same) {
            self.returned.push((node, words.for_box.into()));
            return;
        }
        if let Some(field) = words.field {
            self.lost_reasons.insert(id.clone(), (node, field));
        }
        self.go_on_from(id, words.so_far);
    }

    pub(super) fn go_on_from(&mut self, id: String, so_far: HalfGiven) {
        if self.answers_of.as_ref() != Some(&id) {
            self.answers_kept.insert(id, so_far);
        } else if self.answers.is_empty() && self.ticked == Ticks::default() {
            (self.option_cursor, self.answers, self.ticked) = so_far;
        }
    }
}
