use super::*;

const ASKS_AGAIN_MS: u64 = 3_000;

#[derive(Debug, Default)]
pub(crate) struct Elsewhere {
    line: Option<NodeId>,
    open: bool,
    sent_anyway: HashSet<NodeId>,
    out: HashSet<NodeId>,
    asked_ms: u64,
    has_text: bool,
}

impl Elsewhere {
    pub(crate) fn writes_to(&mut self, line: Option<NodeId>, now: u64) -> Option<Call> {
        if line == self.line {
            return None;
        }
        self.line = line;
        self.open = false;
        self.ask(now)
    }

    pub(crate) fn typed(&mut self, some: bool, now: u64) -> Option<Call> {
        let starts = some && !self.has_text;
        self.has_text = some;
        starts.then(|| self.ask(now)).flatten()
    }

    pub(crate) fn box_holds(&mut self, some: bool) {
        self.has_text = some;
    }

    pub(crate) fn ask(&mut self, now: u64) -> Option<Call> {
        let node_id = self.line.filter(|&line| self.out.insert(line))?;
        self.asked_ms = now;
        Some(Call::SessionElsewhere { node_id })
    }

    pub(crate) fn ask_again(&mut self, now: u64) -> Option<Call> {
        let due = self.shown() && now.saturating_sub(self.asked_ms) >= ASKS_AGAIN_MS;
        due.then(|| self.ask(now)).flatten()
    }

    pub(super) fn answered(&mut self, of: NodeId, open: bool) {
        self.out.remove(&of);
        if !open {
            self.sent_anyway.remove(&of);
        }
        if self.line == Some(of) {
            self.open = open;
        }
    }

    pub(crate) fn shown(&self) -> bool {
        self.open && !self.line.is_some_and(|l| self.sent_anyway.contains(&l))
    }

    pub(crate) fn send_anyway(&mut self) {
        self.sent_anyway.extend(self.line.filter(|_| self.open));
    }

    pub(super) fn forget_asked(&mut self) {
        self.line = None;
        self.open = false;
        self.out.clear();
    }
}

impl Model {
    pub(crate) fn says_also_open(&self) -> bool {
        let sends = self.resend.is_none() && self.desc_armed.is_none();
        sends && self.elsewhere.shown() && !self.says_no_room()
    }
}
