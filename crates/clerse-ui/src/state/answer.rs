//! Questions a reply leaves with its end (PROTOCOL.md, "Questions"): no CLI waits for them, so the
//! chat's next message is the answer.

use super::*;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Left {
    Nothing,
    Open(Question),
    Chose(String),
    Words,
}

/// `t` asks, and nobody waits for the answer. A CLI that waits asks through the permission bridge,
/// which leaves its mark on the call.
pub fn leaves_question(t: &ToolCall) -> bool {
    t.kind == ToolKind::Question
        && t.permission.is_none()
        && t.result.as_deref().unwrap_or_default().is_empty()
        && t.input.get("answers").is_none()
}

/// Whether the daemon has `ours` as the answer to call `t`. `None`: it does not say yet. The answers
/// stand in the input, or in the result as `"<question>"="<answer>"` (recorded: `ask.ndjson`).
pub(super) fn answered_so(t: &ToolCall, ours: &Map<String, Value>) -> Option<bool> {
    let words = |said: &Value| -> Vec<String> {
        let all = said.as_array().map_or(std::slice::from_ref(said), |a| a);
        (all.iter().filter_map(Value::as_str).map(str::to_owned)).collect()
    };
    if let Some(theirs) = t.input.get("answers").and_then(Value::as_object) {
        let given = |of: &Map<String, Value>| -> BTreeMap<String, Vec<String>> {
            let all = of.iter().map(|(q, said)| (q.clone(), words(said)));
            all.filter(|(_, said)| !said.is_empty()).collect()
        };
        return Some(given(theirs) == given(ours));
    }
    let result = t.result.as_deref()?;
    Some(ours.iter().all(|(question, said)| {
        let said = words(said);
        let start = format!("\"{question}\"=\"");
        if said.is_empty() {
            return !result.contains(&start);
        }
        [", ", ","].iter().any(|comma| {
            let whole = format!("{start}{}\"", said.join(comma));
            let after = result.split_once(&whole).map(|(_, after)| after);
            after.is_some_and(|a| a.is_empty() || a.starts_with(", \"") || a.starts_with(". "))
        })
    }))
}

fn left_questions(n: &Node) -> Vec<Question> {
    if n.role != Role::Assistant || n.status != NodeStatus::Done {
        return vec![];
    }
    let calls = n.content.tools.iter().filter(|t| leaves_question(t));
    let all: Vec<_> = calls.flat_map(|t| questions_in(&t.input)).collect();
    if all.iter().any(|q| q.options.is_empty()) {
        return vec![];
    }
    all
}

fn named(q: &Question) -> String {
    q.question.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The option alone, or a "question: option" line each.
fn answer_text(qs: &[Question], picks: &[usize]) -> String {
    let label = |(q, &i): (&Question, &usize)| q.options[i].0.clone();
    match qs {
        [q] => label((q, &picks[0])),
        _ => (qs.iter().zip(picks))
            .map(|(q, i)| format!("{}: {}", named(q), label((q, i))))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn chosen_in(qs: &[Question], text: &str) -> Option<String> {
    let mut lines = text.trim().lines();
    let mut out = vec![];
    for q in qs {
        let line = lines.next()?;
        let said = match qs {
            [_] => line,
            _ => line.strip_prefix(&named(q))?.strip_prefix(": ")?,
        };
        out.push(q.options.iter().find(|(l, _)| l.trim() == said.trim())?);
    }
    let labels: Vec<_> = out.into_iter().map(|(l, _)| l.as_str()).collect();
    lines.next().is_none().then(|| labels.join(", "))
}

impl Model {
    pub fn left(&self, n: &Node, next: Option<&Node>) -> Left {
        let qs = left_questions(n);
        if qs.is_empty() {
            return Left::Nothing;
        }
        if let Some(m) = next {
            return chosen_in(&qs, &m.content.text).map_or(Left::Words, Left::Chose);
        }
        let picks = self.picked(n.id);
        match qs.get(picks.len()) {
            Some(q) => Left::Open(q.clone()),
            None => Left::Chose(chosen_in(&qs, &answer_text(&qs, picks)).unwrap_or_default()),
        }
    }

    fn picked(&self, node: NodeId) -> &[usize] {
        match &self.picks {
            Some((n, picks)) if *n == node => picks,
            _ => &[],
        }
    }

    pub fn open_question(&self, node: NodeId) -> Option<Question> {
        let n = &self.nodes[self.index_of(node)?];
        let next = self.nodes.iter().find(|c| {
            c.parent_id == Some(node) && c.status != NodeStatus::Draft && !self.heads_branch(c)
        });
        match self.left(n, next) {
            Left::Open(q) => Some(q),
            _ => None,
        }
    }

    /// Option `i`; the last question's answer sends the message.
    pub fn answer_question(&mut self, node: NodeId, i: usize) -> Vec<Call> {
        if (self.open_question(node)).is_none_or(|q| i >= q.options.len()) {
            return vec![];
        }
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        let qs = left_questions(&self.nodes[self.index_of(node).expect("it is open")]);
        let mut picks = self.picked(node).to_vec();
        picks.push(i);
        let text = (picks.len() == qs.len()).then(|| answer_text(&qs, &picks));
        self.picks = Some((node, picks));
        self.status.clear();
        text.map_or_else(Vec::new, |t| self.submit_to(node, t.as_str()))
    }

    /// `true`: `prompt` was the card's answer, so the card asks again and nothing goes into the
    /// text box.
    pub(super) fn unanswer(&mut self, node: NodeId, prompt: &str) -> bool {
        let Some(at) = self.index_of(node) else {
            return false;
        };
        let qs = left_questions(&self.nodes[at]);
        let picks = self.picked(node);
        let its = !qs.is_empty() && picks.len() == qs.len() && answer_text(&qs, picks) == prompt;
        if its {
            self.picks = None;
        }
        its
    }
}
