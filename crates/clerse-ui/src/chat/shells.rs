//! What the app knows of the background shells: each chat's list (`shell.list`, kept fresh by
//! `shell_updated`), the output of those whose tab is open (`shell.output`, asked for again while
//! it shows: no event carries it), and what only this app knows, such as whether a failure was
//! looked at. How a window shows them: `derive::shells`, `derive::sides`.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use clerse_protocol::{Call, NodeId, Shell, ShellId, ShellOutput, ShellStatus};

/// The most lines of a shell's output that are kept.
pub const KEPT_LINES: usize = 600;
/// The most characters of one line that are drawn.
const LINE_CHARS: usize = 2_000;
/// The most bytes kept of a line that has not ended yet.
const OPEN_BYTES: usize = 4 * LINE_CHARS;
/// Stands for output that was left out.
const LEFT_OUT: &str = "\u{2026}";

/// Every chat's shells, by chat root.
#[derive(Default)]
pub struct Book {
    /// Oldest first.
    chats: HashMap<NodeId, Vec<Shell>>,
    /// Roots whose list this connection has asked for.
    asked: BTreeSet<NodeId>,
    /// Their tab was shown after they ended.
    seen: BTreeSet<ShellId>,
    /// "Tell Claude" was pressed here.
    told_here: BTreeSet<ShellId>,
    output: HashMap<ShellId, Output>,
}

impl Book {
    /// The read of `root`'s list, once per chat and connection.
    pub fn request(&mut self, root: NodeId, connected: bool) -> Option<Call> {
        (connected && self.asked.insert(root)).then_some(Call::ShellList { node_id: root })
    }

    /// The shells of chat `root`, oldest first.
    pub fn of(&self, root: NodeId) -> &[Shell] {
        self.chats.get(&root).map_or(&[], Vec::as_slice)
    }

    pub fn all(&self) -> impl Iterator<Item = &Shell> {
        self.chats.values().flatten()
    }

    pub fn find(&self, id: ShellId) -> Option<&Shell> {
        self.all().find(|s| s.id == id)
    }

    /// A lost socket: every shown chat is read again, and so is the output that was on its way.
    pub fn forget_asked(&mut self) {
        self.asked.clear();
        self.output.values_mut().for_each(|o| o.asked = None);
    }

    /// Another project opened. What was looked at or told stays so: ids are never used again.
    pub fn clear(&mut self) {
        self.chats.clear();
        self.asked.clear();
        self.output.clear();
    }

    /// `root`'s whole list, as the daemon answered it. One that an event already ended stays ended.
    /// A shell is in one list: a `/clear` moves those of a branch it cuts loose to that one's chat.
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

    /// The tab of shell `id` shows.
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

    /// Only the shells in `open` have a tab: the output of the others is dropped.
    pub fn keep_output(&mut self, open: &[ShellId]) {
        self.output.retain(|id, _| open.contains(id));
    }

    /// It runs and its output was read: what it writes next is asked for once a second, not each
    /// time something changes on screen (an answer is such a change).
    pub fn follows(&self, id: ShellId) -> bool {
        self.output.contains_key(&id)
            && (self.find(id)).is_some_and(|s| s.status == ShellStatus::Running)
    }

    /// The next read of shell `id`'s output; `None` while one is on its way, and once it is over
    /// and all was read.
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

    /// The answer to it (`None`: refused). True: there may be more at once.
    pub fn output_answer(&mut self, id: ShellId, piece: Option<ShellOutput>) -> bool {
        // Its tab may have closed meanwhile.
        self.output.get_mut(&id).is_some_and(|o| o.answer(piece))
    }

    pub fn output(&self, id: ShellId) -> Option<&Output> {
        self.output.get(&id)
    }
}

/// The last lines of what a shell wrote.
#[derive(Default)]
pub struct Output {
    lines: VecDeque<Arc<str>>,
    /// The number of `lines[0]`. A line keeps its number, and none is given twice.
    first: u64,
    /// What came after the last line end, as it was written.
    open: String,
    /// Where to read on, in bytes.
    next: u64,
    /// A read is on its way; whether the shell was over when it was asked.
    asked: Option<bool>,
    /// The shell is over and nothing is left to read.
    whole: bool,
}

impl Output {
    /// The lines with their numbers, oldest first; the last may not have ended yet.
    pub fn lines(&self) -> impl Iterator<Item = (u64, Arc<str>)> + '_ {
        let open = (!self.open.is_empty()).then(|| clean(&self.open).into());
        // Together with it there are never more than are kept.
        let skip = usize::from(open.is_some() && self.lines.len() == KEPT_LINES);
        (self.lines.iter().skip(skip).cloned().chain(open))
            .zip(self.first + skip as u64..)
            .map(|(line, n)| (n, line))
    }

    fn answer(&mut self, piece: Option<ShellOutput>) -> bool {
        let over = self.asked.take().unwrap_or(false);
        let Some(piece) = piece else {
            self.whole = true;
            return false;
        };
        if piece.from < self.next {
            // There is less now than before: this is all of it.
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

    /// `text` goes on where the last line stands. A progress bar writes its line again and again:
    /// only the last writing is kept.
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

/// A line as it is drawn: without colours and other codes for a terminal, tabs as spaces.
fn clean(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    let mut n = 0;
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // ESC [ … a letter: colours, the cursor.
                Some('[') => {
                    chars.find(|c| ('@'..='~').contains(c));
                }
                // ESC ] … BEL or ESC \: a title, a link.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || c == '\u{1b}' && chars.next_if_eq(&'\\').is_some() {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => out.push(c),
        }
        n += 1;
        if n == LINE_CHARS && chars.peek().is_some() {
            out.push_str(LEFT_OUT);
            break;
        }
    }
    out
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

    fn piece(from: u64, text: &str) -> Option<ShellOutput> {
        Some(ShellOutput {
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
        // One more that has not ended yet takes the place of the oldest.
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
        // A progress bar is one line, also when it comes in pieces.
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
        // It ends while that read is on its way: what it wrote last may not be in the answer.
        b.update(shell(3, ShellStatus::Done));
        assert!(!b.output_answer(3, piece(2, "")));
        assert_eq!(b.output_request(3, true), ask(2));
        assert!(b.output_answer(3, piece(2, "c")), "maybe there is more");
        assert_eq!(b.output_request(3, true), ask(3));
        assert!(!b.output_answer(3, piece(3, "")));
        assert_eq!(b.output_request(3, true), None, "all of it");
        b.keep_output(&[]);
        assert_eq!(b.output_request(3, true), ask(0), "closed and opened");
        assert!(!b.output_answer(3, None));
        assert_eq!(b.output_request(3, true), None, "refused: not again");
    }
}
