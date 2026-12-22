//! Questions a reply leaves with its end (PROTOCOL.md, "Questions"): no CLI waits for them, so the
//! chat's next message is the answer. The card asks them one by one and sends that message.

use super::*;

/// What became of the questions a reply left.
#[derive(Debug, Clone, PartialEq)]
pub enum Left {
    /// It left none a card could ask.
    Nothing,
    /// This one is next on the card.
    Open(Question),
    /// The options that were picked.
    Chose(String),
    /// The next message says something else.
    Words,
}

/// `t` asks, and nobody waits for the answer. A CLI that waits asks through the permission bridge,
/// which leaves its mark on the call; on rows older than that mark the call has the answer.
pub fn leaves_question(t: &ToolCall) -> bool {
    t.kind == ToolKind::Question
        && t.permission.is_none()
        && t.result.as_deref().unwrap_or_default().is_empty()
        && t.input.get("answers").is_none()
}

/// The questions reply `n` left, when each has options to pick from.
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

/// The question on one line, as the message that answers several names it.
fn named(q: &Question) -> String {
    q.question.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The message that answers `qs` with `picks`: the option alone, or a "question: option" line each.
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

/// The options message `text` picks, when it is one [`answer_text`] makes.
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
    /// What became of the questions reply `n` left, `next` being the message after it.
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
            // On its way.
            None => Left::Chose(chosen_in(&qs, &answer_text(&qs, picks)).unwrap_or_default()),
        }
    }

    fn picked(&self, node: NodeId) -> &[usize] {
        match &self.picks {
            Some((n, picks)) if *n == node => picks,
            _ => &[],
        }
    }

    /// The question reply `node` waits with, unless the chat went on after it.
    pub fn open_question(&self, node: NodeId) -> Option<Question> {
        let n = &self.nodes[self.index_of(node)?];
        let heads = self.window_heads();
        let next = self.nodes.iter().find(|c| {
            c.parent_id == Some(node) && c.status != NodeStatus::Draft && !heads.contains(&c.id)
        });
        match self.left(n, next) {
            Left::Open(q) => Some(q),
            _ => None,
        }
    }

    /// Option `i` of the question reply `node` waits with. The last one sends the message.
    pub fn answer_question(&mut self, node: NodeId, i: usize) -> Vec<Call> {
        let Some(label) = self
            .open_question(node)
            .and_then(|q| q.options.into_iter().nth(i))
        else {
            return vec![];
        };
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        let qs = left_questions(&self.nodes[self.index_of(node).expect("it is open")]);
        let mut picks = self.picked(node).to_vec();
        picks.push(i);
        let text = (picks.len() == qs.len()).then(|| answer_text(&qs, &picks));
        self.picks = Some((node, picks));
        self.status = format!("You chose: {}", label.0);
        text.map_or_else(Vec::new, |t| self.submit_to(node, &t))
    }

    /// `prompt` was not taken by the daemon: if it was the card's answer, the card asks again
    /// (`true`), and nothing goes into the text box.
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
