//! What the app knows of the background shells: each chat's list (`shell.list`, `shell_updated`),
//! and the output of those whose tab is open (`shell.output`: no event carries it).

use crate::terminal_text::shown;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use clerse_protocol::{Call, NodeId, Shell, ShellId, ShellOutput, ShellStatus};

pub const KEPT_LINES: usize = 600;
const LINE_CHARS: usize = 2_000;
const OPEN_BYTES: usize = 4 * LINE_CHARS;
const LEFT_OUT: &str = "\u{2026}";

#[derive(Default)]
pub struct Book {
    chats: HashMap<NodeId, Vec<Shell>>,
    asked: BTreeSet<NodeId>,
    seen: BTreeSet<ShellId>,
    told_here: BTreeSet<ShellId>,
    output: HashMap<ShellId, Output>,
}

impl Book {
    pub fn request(&mut self, root: NodeId, connected: bool) -> Option<Call> {
        (connected && self.asked.insert(root)).then_some(Call::ShellList { node_id: root })
    }

    pub fn of(&self, root: NodeId) -> &[Shell] {
        self.chats.get(&root).map_or(&[], Vec::as_slice)
    }

    pub fn all(&self) -> impl Iterator<Item = &Shell> {
        self.chats.values().flatten()
    }

    pub fn find(&self, id: ShellId) -> Option<&Shell> {
        self.all().find(|s| s.id == id)
    }

    pub fn forget_asked(&mut self) {
        self.asked.clear();
        self.output.values_mut().for_each(|o| o.asked = None);
    }

    /// What was looked at or told stays: ids are never used again.
    pub fn clear(&mut self) {
        self.chats.clear();
        self.asked.clear();
        self.output.clear();
    }

    /// One that an event already ended stays ended. A shell is in one list: a `/clear` moves those
    /// of a branch it cuts loose to that one's chat.
    pub fn replace(&mut self, root: NodeId, list: Vec<Shell>) {
        let mut was = self.chats.remove(&root).unwrap_or_default();
        for other in self.chats.values_mut() {
            was.extend(other.extract_if(.., |s| list.iter().any(|n| n.id == s.id)));
        }
        let over = |s: &Shell| s.status != ShellStatus::Running;
        let newer = |s: Shell| {
            let known = was.iter().find(|k| k.id == s.id);
            match known.filter(|k| over(k) && !over(&s)) {
                Some(k) => Shell {
                    chat_id: s.chat_id,
                    ..k.clone()
                },
                None => s,
            }
        };
        self.chats
            .insert(root, list.into_iter().map(newer).collect());
    }

    pub fn update(&mut self, shell: Shell) {
        for (&root, list) in &mut self.chats {
            if root != shell.chat_id {
                list.retain(|s| s.id != shell.id);
            }
        }
        let chat = self.chats.entry(shell.chat_id).or_default();
        match chat.iter_mut().find(|s| s.id == shell.id) {
            Some(s) => *s = shell,
            None => {
                let at = chat.partition_point(|s| s.id < shell.id);
                chat.insert(at, shell);
            }
        }
    }

    pub fn look(&mut self, id: ShellId) {
        if (self.find(id)).is_some_and(|s| s.status != ShellStatus::Running) {
            self.seen.insert(id);
        }
    }

    pub fn seen(&self, id: ShellId) -> bool {
        self.seen.contains(&id)
    }

    pub fn tell(&mut self, id: ShellId) {
        self.told_here.insert(id);
    }

    pub fn told_here(&self, id: ShellId) -> bool {
        self.told_here.contains(&id)
    }

    pub fn keep_output(&mut self, open: &[ShellId]) {
        self.output.retain(|id, _| open.contains(id));
    }

    pub fn follows(&self, id: ShellId) -> bool {
        self.output.contains_key(&id)
            && (self.find(id)).is_some_and(|s| s.status == ShellStatus::Running)
    }

    /// `None` while one is on its way, and once it is over and all was read.
    pub fn output_request(&mut self, id: ShellId, connected: bool) -> Option<Call> {
        let over = self.find(id)?.status != ShellStatus::Running;
        let out = self.output.entry(id).or_default();
        if !connected || out.asked.is_some() || out.whole {
            return None;
        }
        out.asked = Some(over);
        Some(Call::ShellOutput {
            shell_id: id,
            from: out.next,
        })
    }

    /// `Err`: why it cannot be read. True: there may be more at once.
    pub fn output_answer(&mut self, id: ShellId, piece: Result<ShellOutput, String>) -> bool {
        self.output.get_mut(&id).is_some_and(|o| o.answer(piece))
    }

    pub fn output(&self, id: ShellId) -> Option<&Output> {
        self.output.get(&id)
    }
}

#[derive(Default)]
pub struct Output {
    lines: VecDeque<Arc<str>>,
    /// The number of `lines[0]`. A line keeps its number, and none is given twice.
    first: u64,
    /// What came after the last line end, as it was written.
    open: String,
    next: u64,
    /// A read is on its way; whether the shell was over when it was asked.
    asked: Option<bool>,
    /// The shell is over and nothing is left to read.
    whole: bool,
    /// Why the last read failed.
    unread: Option<String>,
}

impl Output {
    /// With their numbers, oldest first; the last may not have ended yet.
    pub fn lines(&self) -> impl Iterator<Item = (u64, Arc<str>)> + '_ {
        let open = (!self.open.is_empty()).then(|| clean(&self.open).into());
        let skip = usize::from(open.is_some() && self.lines.len() == KEPT_LINES);
        (self.lines.iter().skip(skip).cloned().chain(open))
            .zip(self.first + skip as u64..)
            .map(|(line, n)| (n, line))
    }

    pub fn unread(&self) -> Option<&str> {
        self.unread.as_deref()
    }

    fn answer(&mut self, piece: Result<ShellOutput, String>) -> bool {
        let over = self.asked.take().unwrap_or(false);
        let piece = match piece {
            Ok(piece) => piece,
            Err(why) => {
                self.unread = Some(why);
                self.whole = over;
                return false;
            }
        };
        self.unread = None;
        if piece.from < self.next {
            self.first += self.lines.len() as u64 + 1;
            self.lines.clear();
            self.open.clear();
        } else if piece.from > self.next {
            self.end_line();
            self.push(LEFT_OUT.into());
        }
        self.next = piece.end;
        let some = !piece.text.is_empty();
        let mut parts = piece.text.split('\n');
        self.add_open(parts.next().unwrap_or_default());
        for part in parts {
            let line = clean(&std::mem::take(&mut self.open));
            self.push(line);
            self.add_open(part);
        }
        self.whole = over && !some;
        over && some
    }

    fn end_line(&mut self) {
        if !self.open.is_empty() {
            let line = clean(&std::mem::take(&mut self.open));
            self.push(line);
        }
    }

    fn push(&mut self, line: String) {
        if self.lines.len() == KEPT_LINES {
            self.lines.pop_front();
            self.first += 1;
        }
        self.lines.push_back(line.into());
    }

    /// A progress bar writes its line again and again: only the last writing is kept.
    fn add_open(&mut self, text: &str) {
        let again = text.trim_end_matches('\r').rfind('\r');
        if let Some(at) = again {
            self.open.clear();
            self.open.push_str(&text[at + 1..]);
        } else if self.open.ends_with('\r') && !text.is_empty() && text != "\r" {
            self.open.clear();
            self.open.push_str(text);
        } else {
            self.open.push_str(text);
        }
        let most = self.open.floor_char_boundary(OPEN_BYTES);
        self.open.truncate(most);
    }
}

fn clean(line: &str) -> String {
    let mut line = shown(line).replace('\t', "    ");
    if let Some((at, _)) = line.char_indices().nth(LINE_CHARS) {
        line.truncate(at);
        line.push_str(LEFT_OUT);
    }
    line
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn shell(id: ShellId, status: ShellStatus) -> Shell {
        Shell {
            id,
            project_id: 1,
            chat_id: 1,
            parent_node_id: 2,
            tool_call_id: format!("t{id}"),
            command: format!("npm run s{id}"),
            title: String::new(),
            status,
            exit_code: match status {
                ShellStatus::Done => Some(0),
                ShellStatus::Failed => Some(1),
                _ => None,
            },
            started_at: 1_000,
            ended_at: (status != ShellStatus::Running).then_some(6_000),
            waited: false,
            told: false,
        }
    }

    fn piece(from: u64, text: &str) -> Result<ShellOutput, String> {
        Ok(ShellOutput {
            from,
            end: from + text.len() as u64,
            text: text.into(),
        })
    }

    fn said(o: &Output) -> Vec<(u64, String)> {
        o.lines().map(|(n, l)| (n, l.to_string())).collect()
    }

    fn at(n: u64, line: &str) -> (u64, String) {
        (n, line.into())
    }

    #[test]
    fn a_late_list_never_takes_an_end_back() {
        let mut b = Book::default();
        assert_eq!(b.request(1, false), None, "not while disconnected");
        assert_eq!(b.request(1, true), Some(Call::ShellList { node_id: 1 }));
        assert_eq!(b.request(1, true), None, "once");
        b.update(shell(4, ShellStatus::Done));
        b.replace(
            1,
            vec![shell(3, ShellStatus::Done), shell(4, ShellStatus::Running)],
        );
        let ends: Vec<_> = b.of(1).iter().map(|s| (s.id, s.status)).collect();
        assert_eq!(ends, [(3, ShellStatus::Done), (4, ShellStatus::Done)]);
        b.forget_asked();
        assert!(b.request(1, true).is_some(), "again on a new connection");
    }

    #[test]
    fn output_keeps_600_lines() {
        let mut o = Output::default();
        let text: String = (0..700).map(|i| format!("line {i}\n")).collect();
        o.answer(piece(0, &text));
        let lines = said(&o);
        assert_eq!(lines.len(), KEPT_LINES);
        assert_eq!(lines[0], at(100, "line 100"));
        assert_eq!(lines[599], at(699, "line 699"));
        o.answer(piece(text.len() as u64, "half"));
        let lines = said(&o);
        assert_eq!((lines.len(), &lines[0].0), (KEPT_LINES, &101));
        assert_eq!(lines[599], at(700, "half"));
        o.answer(piece(text.len() as u64 + 4, " a line\nnext"));
        assert_eq!(said(&o)[598..], [at(700, "half a line"), at(701, "next")]);
    }

    #[test]
    fn a_gap_is_shown_and_a_shorter_file_begins_again() {
        let mut o = Output::default();
        o.answer(piece(0, "a\nb"));
        o.answer(piece(90, "z\n"));
        assert_eq!(
            said(&o),
            [at(0, "a"), at(1, "b"), at(2, LEFT_OUT), at(3, "z")]
        );
        o.answer(piece(0, "new\n"));
        assert_eq!(said(&o), [at(5, "new")], "no number is used twice");
        assert_eq!(o.next, 4);
    }

    #[test]
    fn codes_for_a_terminal_are_not_drawn() {
        assert_eq!(clean("\u{1b}[32m\u{2713}\u{1b}[0m ok\r"), "\u{2713} ok");
        assert_eq!(clean("\u{1b}]8;;http://x\u{1b}\\link\u{7}\tz"), "link    z");
        assert_eq!(
            clean(&"x".repeat(LINE_CHARS + 5)).chars().count(),
            LINE_CHARS + 1
        );
        let mut o = Output::default();
        o.answer(piece(0, "10%\r20%\r"));
        assert_eq!(said(&o), [at(0, "20%")]);
        o.answer(piece(8, "30%\r"));
        o.answer(piece(12, "\nend\r\n"));
        assert_eq!(said(&o), [at(0, "30%"), at(1, "end")]);
    }

    #[test]
    fn an_ended_shell_is_read_to_its_end_and_no_more() {
        let mut b = Book::default();
        b.update(shell(3, ShellStatus::Running));
        let ask = |from| Some(Call::ShellOutput { shell_id: 3, from });
        assert_eq!(b.output_request(3, true), ask(0));
        assert_eq!(b.output_request(3, true), None, "one at a time");
        assert!(!b.output_answer(3, piece(0, "ab")), "it runs: later");
        assert_eq!(b.output_request(3, true), ask(2));
        b.update(shell(3, ShellStatus::Done));
        assert!(!b.output_answer(3, piece(2, "")));
        assert_eq!(b.output_request(3, true), ask(2));
        assert!(b.output_answer(3, piece(2, "c")), "maybe there is more");
        assert_eq!(b.output_request(3, true), ask(3));
        assert!(!b.output_answer(3, piece(3, "")));
        assert_eq!(b.output_request(3, true), None, "all of it");
        b.keep_output(&[]);
        assert_eq!(b.output_request(3, true), ask(0), "closed and opened");
        assert!(!b.output_answer(3, Err("gone".into())));
        assert_eq!(b.output_request(3, true), None, "refused: not again");
        assert_eq!(b.output(3).unwrap().unread(), Some("gone"));
    }

    #[test]
    fn output_that_cannot_be_read_while_the_shell_runs_is_asked_for_again() {
        let mut b = Book::default();
        b.update(shell(3, ShellStatus::Running));
        b.output_request(3, true).unwrap();
        b.output_answer(3, piece(0, "one\n"));
        b.output_request(3, true).unwrap();
        assert!(!b.output_answer(3, Err("no".into())));
        assert_eq!(b.output(3).unwrap().unread(), Some("no"));
        assert_eq!(said(b.output(3).unwrap()), [at(0, "one")], "it stays");
        assert!(b.output_request(3, true).is_some());
        b.output_answer(3, piece(4, "two\n"));
        assert_eq!(b.output(3).unwrap().unread(), None);
    }
}
