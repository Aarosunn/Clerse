mod scan;
#[cfg(test)]
mod tests;
pub(super) mod wrappers;

use std::ops::Range;

use scan::Does;
pub(crate) use scan::{Ink, pieces};
use wrappers::{Next, Wrapper};

pub(super) const SHELLS: [&str; 8] = ["sh", "bash", "zsh", "dash", "ksh", "mksh", "ash", "fish"];
const RUN_BUILT_TEXT: [&str; 2] = ["eval", "su"];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Split {
    pub steps: Vec<Step>,
    pub parts: Vec<Part>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Step {
    pub led_by: Option<Operator>,
    pub run: usize,
    pub inside_step: Option<usize>,
    pub cant_tell: bool,
    pub groups_closed_before: usize,
    pub groups_opened: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operator {
    pub at: Range<usize>,
    pub kind: OperatorKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperatorKind {
    And,
    Or,
    Pipe,
    Semicolon,
    Background,
    LineEnd,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Part {
    pub at: Range<usize>,
    pub kind: PartKind,
    pub step: usize,
    pub of_command: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartKind {
    Command,
    Argument,
    Flag,
    Quoted,
    Variable,
    Assignment,
    Keyword,
    Redirection { file: Option<Range<usize>> },
    Comment,
    Heredoc { lines: usize },
    HeredocEnd,
}

pub fn split(text: &str) -> Split {
    let mut splitter = Splitter {
        text,
        split: Split::default(),
        outer: vec![],
        run: Run::new(0, None),
        runs: 1,
    };
    for piece in pieces(text) {
        splitter.enter(piece.substitutions);
        splitter.piece(piece.at, piece.ink, piece.does);
    }
    splitter.enter(0);
    splitter.end_step();
    splitter.split
}

struct Splitter<'a> {
    text: &'a str,
    split: Split,
    outer: Vec<Run>,
    run: Run,
    runs: usize,
}

struct Run {
    number: usize,
    inside_step: Option<usize>,
    led_by: Option<Operator>,
    step: Option<usize>,
    only_comments: bool,
    open: Open,
    expects: Expects,
    cases: usize,
    opens_shell: bool,
    groups_closed: usize,
    groups_opened: usize,
}

#[derive(Clone, Copy)]
enum Open {
    Nothing,
    Word { part: usize, look: Look },
    Redirection { part: usize },
    Target { part: usize, from: usize },
    Heredoc { part: usize },
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Quoted,
    Variable,
    Mixed,
}

#[derive(Clone, Copy)]
enum Expects {
    Command,
    ArgumentsOf(usize),
    WrappedBy {
        part: usize,
        wrapper: &'static Wrapper,
        value: bool,
        operands: usize,
    },
    ScriptOf {
        part: usize,
        value: bool,
    },
    TestOf(usize),
    LoopHead {
        words: usize,
    },
    CaseHead {
        words: usize,
    },
    CasePattern,
    FunctionName,
}

impl Run {
    fn new(number: usize, inside_step: Option<usize>) -> Self {
        Run {
            number,
            inside_step,
            led_by: None,
            step: None,
            only_comments: true,
            open: Open::Nothing,
            expects: Expects::Command,
            cases: 0,
            opens_shell: false,
            groups_closed: 0,
            groups_opened: 0,
        }
    }
}

impl<'a> Splitter<'a> {
    fn enter(&mut self, substitutions: usize) {
        while self.outer.len() > substitutions {
            self.end_step();
            self.run = self.outer.pop().expect("it is longer");
        }
        while self.outer.len() < substitutions {
            let step = match self.run.open {
                Open::Nothing => self.run.step,
                Open::Word { part, .. }
                | Open::Redirection { part }
                | Open::Target { part, .. }
                | Open::Heredoc { part } => Some(self.split.parts[part].step),
            };
            let outer = std::mem::replace(&mut self.run, Run::new(self.runs, step));
            self.runs += 1;
            self.outer.push(outer);
        }
    }

    fn piece(&mut self, at: Range<usize>, ink: Ink, does: Does) {
        if self.ends_word(does) {
            self.end_word();
        }
        let in_test = matches!(self.run.expects, Expects::TestOf(_));
        let in_pattern = matches!(self.run.expects, Expects::CasePattern);
        match does {
            Does::Gap | Does::JoinsLines => {}
            Does::EndsLine if in_test => {}
            Does::EndsLine => self.end_line(at),
            Does::Word => self.word(
                at,
                match ink {
                    Ink::Quoted => Look::Quoted,
                    Ink::Variable | Ink::Operator => Look::Variable,
                    _ => Look::Mixed,
                },
            ),
            Does::InsideWord => match self.run.open {
                Open::Word { part, .. } | Open::Heredoc { part } => self.grow(part, at.end),
                _ => self.word(at, Look::Mixed),
            },
            Does::EndsCommand => self.operator(at, in_test),
            Does::Redirects if in_test => self.test_operator(at),
            Does::Redirects => self.redirection(at),
            Does::OpensGroup | Does::DefinesFunction | Does::ClosesGroup if in_test => {
                self.test_operator(at);
            }
            Does::OpensGroup if in_pattern => {}
            Does::OpensGroup => {
                self.open_group();
                self.run.expects = Expects::Command;
            }
            Does::DefinesFunction => {
                self.open_group();
                self.function_head();
            }
            Does::ClosesGroup if in_pattern => self.run.expects = Expects::Command,
            Does::ClosesGroup => {
                self.end_step();
                self.close_group();
            }
            Does::Comment => {
                self.add(at, PartKind::Comment);
            }
            Does::Heredoc { asked_at } => match self.run.open {
                Open::Heredoc { part } => self.grow(part, at.end),
                _ => {
                    let part = self.add_heredoc(at, PartKind::Heredoc { lines: 0 }, asked_at);
                    self.run.open = Open::Heredoc { part };
                }
            },
            Does::HeredocEnd { asked_at } => {
                self.add_heredoc(at, PartKind::HeredocEnd, asked_at);
            }
        }
    }

    fn open_group(&mut self) {
        match self.run.step {
            Some(step) => self.split.steps[step].groups_opened += 1,
            None => self.run.groups_opened += 1,
        }
    }

    fn close_group(&mut self) {
        match self.run.groups_opened.checked_sub(1) {
            Some(left) => self.run.groups_opened = left,
            None => self.run.groups_closed += 1,
        }
    }

    fn ends_word(&self, does: Does) -> bool {
        match (does, self.run.open) {
            (Does::JoinsLines | Does::Word | Does::InsideWord | Does::Heredoc { .. }, _) => false,
            (Does::Gap | Does::Redirects | Does::EndsCommand, Open::Redirection { .. }) => false,
            (Does::Redirects, Open::Word { part, .. }) => !is_descriptor(self.text_of(part)),
            _ => true,
        }
    }

    fn text_of(&self, part: usize) -> &'a str {
        &self.text[self.split.parts[part].at.clone()]
    }

    fn grow(&mut self, part: usize, end: usize) {
        self.split.parts[part].at.end = end;
    }

    fn add(&mut self, at: Range<usize>, kind: PartKind) -> usize {
        let step = self.run.step.unwrap_or_else(|| {
            self.split.steps.push(Step {
                led_by: self.run.led_by.take(),
                run: self.run.number,
                inside_step: self.run.inside_step,
                cant_tell: false,
                groups_closed_before: std::mem::take(&mut self.run.groups_closed),
                groups_opened: std::mem::take(&mut self.run.groups_opened),
            });
            self.run.only_comments = true;
            self.split.steps.len() - 1
        });
        self.run.step = Some(step);
        self.run.only_comments &= kind == PartKind::Comment;
        self.add_to(step, at, kind)
    }

    fn add_to(&mut self, step: usize, at: Range<usize>, kind: PartKind) -> usize {
        self.split.parts.push(Part {
            at,
            kind,
            step,
            of_command: None,
        });
        self.split.parts.len() - 1
    }

    fn add_heredoc(&mut self, at: Range<usize>, kind: PartKind, asked_at: usize) -> usize {
        self.end_word();
        let parts = &self.split.parts;
        let asks = parts[parts.partition_point(|p| p.at.start <= asked_at) - 1].step;
        let same_run = self.split.steps[asks].inside_step == self.run.inside_step;
        match same_run {
            true => self.add_to(asks, at, kind),
            false => self.add(at, kind),
        }
    }

    fn word(&mut self, at: Range<usize>, new: Look) {
        match self.run.open {
            Open::Word { part, look } => {
                self.grow(part, at.end);
                let look = if look == new { look } else { Look::Mixed };
                self.run.open = Open::Word { part, look };
            }
            Open::Redirection { part } => {
                self.grow(part, at.end);
                let from = at.start;
                self.run.open = Open::Target { part, from };
            }
            Open::Target { part, .. } => self.grow(part, at.end),
            Open::Nothing | Open::Heredoc { .. } => {
                self.end_word();
                let part = self.add(at, PartKind::Argument);
                self.run.open = Open::Word { part, look: new };
            }
        }
    }

    fn redirection(&mut self, at: Range<usize>) {
        let has_its_target = &self.text[at.clone()] == "2>&1";
        let part = match self.run.open {
            Open::Word { part, .. } => part,
            Open::Redirection { part } if self.split.parts[part].at.end == at.start => part,
            _ => self.add(at.clone(), PartKind::Redirection { file: None }),
        };
        self.grow(part, at.end);
        self.split.parts[part].kind = PartKind::Redirection { file: None };
        self.run.open = match has_its_target {
            true => Open::Nothing,
            false => Open::Redirection { part },
        };
    }

    fn test_operator(&mut self, at: Range<usize>) {
        self.end_word();
        let part = self.add(at, PartKind::Argument);
        if let Expects::TestOf(test) = self.run.expects {
            self.split.parts[part].of_command = Some(test);
        }
    }

    fn operator(&mut self, at: Range<usize>, in_test: bool) {
        use OperatorKind::*;
        let kind = match &self.text[at.clone()] {
            "&&" => And,
            "||" => Or,
            "|" | "|&" => Pipe,
            ";" => Semicolon,
            _ => Background,
        };
        if in_test && matches!(kind, And | Or | Pipe) {
            return self.test_operator(at);
        }
        if kind == Pipe && matches!(self.run.expects, Expects::CasePattern) {
            return;
        }
        if let Open::Redirection { part } = self.run.open
            && self.text[..at.end].ends_with(">|")
        {
            return self.grow(part, at.end);
        }
        self.end_step();
        let before = self.run.led_by.replace(Operator {
            at: at.clone(),
            kind,
        });
        let ends_clause = before.is_some_and(|b| b.kind == Semicolon && b.at.end == at.start);
        if ends_clause && self.run.cases > 0 {
            self.run.expects = Expects::CasePattern;
        }
    }

    fn end_line(&mut self, at: Range<usize>) {
        let Some(step) = self.run.step else {
            return;
        };
        let led_by = &self.split.steps[step].led_by;
        let waits = (led_by.as_ref()).is_some_and(|o| o.kind != OperatorKind::LineEnd);
        if waits && self.run.only_comments {
            return;
        }
        self.end_step();
        let kind = OperatorKind::LineEnd;
        self.run.led_by = Some(Operator { at, kind });
    }

    fn end_step(&mut self) {
        self.end_word();
        let opens_shell = std::mem::take(&mut self.run.opens_shell);
        if opens_shell || matches!(self.run.expects, Expects::ScriptOf { .. }) {
            self.cant_tell();
        }
        if !matches!(self.run.expects, Expects::CasePattern) {
            self.run.expects = Expects::Command;
        }
        self.run.step = None;
    }

    fn cant_tell(&mut self) {
        if let Some(step) = self.run.step {
            self.split.steps[step].cant_tell = true;
        }
    }

    fn function_head(&mut self) {
        let last = self.split.parts.last_mut();
        let last = last.filter(|p| Some(p.step) == self.run.step);
        if let Some(name) = last.filter(|p| p.kind == PartKind::Command) {
            name.kind = PartKind::Argument;
            self.split.steps[name.step].cant_tell = false;
        }
        self.run.expects = Expects::Command;
    }

    fn end_word(&mut self) {
        match std::mem::replace(&mut self.run.open, Open::Nothing) {
            Open::Nothing | Open::Redirection { .. } => {}
            Open::Heredoc { part } => {
                let lines = self.text_of(part).lines().count();
                self.split.parts[part].kind = PartKind::Heredoc { lines };
            }
            Open::Target { part, from } => {
                let at = self.split.parts[part].at.clone();
                let file = names_a_file(&self.text[at.start..from], &self.text[from..at.end]);
                let file = file.then_some(from..at.end);
                self.split.parts[part].kind = PartKind::Redirection { file };
            }
            Open::Word { part, look } => {
                let word = self.text_of(part);
                let kind = match look {
                    Look::Quoted => PartKind::Quoted,
                    Look::Variable => PartKind::Variable,
                    Look::Mixed if word.starts_with('-') && word != "-" => PartKind::Flag,
                    Look::Mixed => PartKind::Argument,
                };
                self.split.parts[part].kind = kind;
                self.place(part, word);
            }
        }
    }

    fn place(&mut self, part: usize, word: &str) {
        let of = match self.run.expects {
            Expects::Command => return self.command_word(part, word),
            Expects::ArgumentsOf(command) => command,
            Expects::WrappedBy { part, value, .. } if value || word.starts_with('-') => part,
            Expects::WrappedBy { operands: 0, .. } => return self.command_word(part, word),
            Expects::WrappedBy { part, .. } | Expects::ScriptOf { part, .. } => part,
            Expects::TestOf(command) => command,
            Expects::LoopHead { words } | Expects::CaseHead { words } => {
                return self.head_word(part, word, words);
            }
            Expects::CasePattern if word == "esac" => return self.command_word(part, word),
            Expects::CasePattern => return,
            Expects::FunctionName => {
                self.run.expects = Expects::Command;
                return;
            }
        };
        self.split.parts[part].of_command = Some(of);
        self.run.expects = match self.run.expects {
            Expects::WrappedBy {
                part,
                wrapper,
                value,
                operands,
            } => self.after_wrapper_word(part, wrapper, value, operands, word),
            Expects::ScriptOf { part, value } => self.after_shell_word(part, value, word),
            Expects::TestOf(command) if word == "]]" => Expects::ArgumentsOf(command),
            same => same,
        };
    }

    fn after_wrapper_word(
        &mut self,
        part: usize,
        wrapper: &'static Wrapper,
        value: bool,
        operands: usize,
        word: &str,
    ) -> Expects {
        let wrapped = |value, operands| Expects::WrappedBy {
            part,
            wrapper,
            value,
            operands,
        };
        if value {
            return wrapped(false, operands);
        }
        if !word.starts_with('-') {
            return wrapped(false, operands - 1);
        }
        self.run.opens_shell |= wrapper.opens_shell(word);
        match wrapper.after_flag(word) {
            Next::Command => wrapped(false, operands),
            Next::Value => wrapped(true, operands),
            Next::NoCommand => {
                self.run.opens_shell = false;
                Expects::ArgumentsOf(part)
            }
            Next::Unknown => {
                self.cant_tell();
                Expects::ArgumentsOf(part)
            }
        }
    }

    fn after_shell_word(&mut self, part: usize, value: bool, word: &str) -> Expects {
        let script = |value| Expects::ScriptOf { part, value };
        if value {
            return script(false);
        }
        if name_of(self.text_of(part)).is_some_and(|shell| gives_text(&shell, word)) {
            self.cant_tell();
            return Expects::ArgumentsOf(part);
        }
        match word.strip_prefix("--") {
            Some("version" | "help") => return Expects::ArgumentsOf(part),
            Some(long) => return script(matches!(long, "rcfile" | "init-file")),
            None => {}
        }
        let is_flag = word.starts_with(['-', '+']);
        if is_flag && !word.contains(['c', 's']) {
            return script(word.contains(['o', 'O']));
        }
        if is_flag || as_read_by_the_shell(word).is_none() {
            self.cant_tell();
        }
        Expects::ArgumentsOf(part)
    }

    fn head_word(&mut self, part: usize, word: &str, words: usize) {
        let is_in = words == 1 && word == "in";
        if is_in {
            self.split.parts[part].kind = PartKind::Keyword;
        }
        let words = words + 1;
        self.run.expects = match self.run.expects {
            Expects::CaseHead { .. } if is_in => {
                self.run.cases += 1;
                Expects::CasePattern
            }
            Expects::CaseHead { .. } => Expects::CaseHead { words },
            _ => Expects::LoopHead { words },
        };
    }

    fn command_word(&mut self, part: usize, word: &str) {
        let (kind, next) = match word {
            "if" | "then" | "else" | "elif" | "fi" | "while" | "until" | "do" | "done" | "{"
            | "}" | "!" => (PartKind::Keyword, Expects::Command),
            "for" | "select" => (PartKind::Keyword, Expects::LoopHead { words: 0 }),
            "case" => (PartKind::Keyword, Expects::CaseHead { words: 0 }),
            "function" => (PartKind::Keyword, Expects::FunctionName),
            "esac" => {
                self.run.cases = self.run.cases.saturating_sub(1);
                (PartKind::Keyword, Expects::Command)
            }
            _ if is_assignment(word) => (PartKind::Assignment, Expects::Command),
            _ if word.starts_with("((") => (PartKind::Argument, Expects::Command),
            _ => (PartKind::Command, self.after_command(part, word)),
        };
        self.split.parts[part].kind = kind;
        self.run.expects = next;
    }

    fn after_command(&mut self, part: usize, word: &str) -> Expects {
        let is_for_shell = std::mem::take(&mut self.run.opens_shell);
        if is_for_shell && as_read_by_the_shell(word).is_some_and(|read| has_shell_sign(&read)) {
            self.cant_tell();
        }
        let name = name_of(word).filter(|n| !RUN_BUILT_TEXT.contains(&&**n));
        let Some(name) = name.as_deref() else {
            self.cant_tell();
            return Expects::ArgumentsOf(part);
        };
        if SHELLS.contains(&name) {
            Expects::ScriptOf { part, value: false }
        } else if name == "[[" {
            Expects::TestOf(part)
        } else if let Some(wrapper) = wrappers::named(name) {
            Expects::WrappedBy {
                part,
                wrapper,
                value: false,
                operands: wrapper.operands,
            }
        } else {
            Expects::ArgumentsOf(part)
        }
    }
}

pub(super) fn gives_text(shell: &str, flag: &str) -> bool {
    shell == "fish"
        && match flag.strip_prefix("--") {
            Some(long) => {
                let name = long.split_once('=').map_or(long, |(name, _)| name);
                matches!(name, "command" | "init-command")
            }
            None => flag.starts_with('-') && flag.contains('C'),
        }
}

fn has_shell_sign(word: &str) -> bool {
    word.contains(|c: char| c.is_whitespace() || "|&;<>()$`\\\"'#!=".contains(c))
}

fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_assignment(word: &str) -> bool {
    let Some((to, _)) = word.split_once('=') else {
        return false;
    };
    let to = to.strip_suffix('+').unwrap_or(to);
    let list = to.strip_suffix(']').and_then(|t| t.split_once('['));
    is_name(list.map_or(to, |(list, _)| list))
}

fn is_descriptor(word: &str) -> bool {
    let variable = (word.strip_prefix('{')).and_then(|w| w.strip_suffix('}'));
    word.chars().all(|c| c.is_ascii_digit()) || variable.is_some_and(is_name)
}

fn names_a_file(redirection: &str, target: &str) -> bool {
    let is_command = target.starts_with("<(") || target.starts_with(">(");
    let operator = redirection.trim_start_matches(|c| !matches!(c, '<' | '>' | '&'));
    match operator.trim_end_matches(|c: char| c.is_whitespace() || c == '\\') {
        ">" | ">>" | ">|" | "<" | "<>" | "&>" | "&>>" => !is_command,
        ">&" => target.contains(|c: char| !(c.is_ascii_digit() || c == '-')),
        _ => false,
    }
}

fn may_be_many_words(word: &str) -> bool {
    !matches!(word, "[" | "[[") && word.contains(['*', '?', '[', '{'])
}

pub(super) fn name_of(command: &str) -> Option<String> {
    let path = as_read_by_the_shell(command).filter(|_| !may_be_many_words(command))?;
    let name = path.rsplit('/').next()?;
    (!name.is_empty()).then(|| name.to_string())
}

pub(super) fn as_read_by_the_shell(word: &str) -> Option<String> {
    let mut read = String::new();
    let mut quote = None;
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('\''), c) => read.push(c),
            (_, '$' | '`') => return None,
            (None, '<' | '>' | '(') => return None,
            (None, '"' | '\'') => quote = Some(c),
            (_, '\\') => match chars.next()? {
                '\n' => {}
                c if quote.is_some() && !matches!(c, '"' | '\\' | '$' | '`') => {
                    read.extend(['\\', c]);
                }
                c => read.push(c),
            },
            (_, c) => read.push(c),
        }
    }
    (quote.is_none() && !read.starts_with('-')).then_some(read)
}
