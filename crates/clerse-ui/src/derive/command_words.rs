mod lines;
#[cfg(test)]
mod tests;
mod values;

use super::command::{Part, PartKind, Split};
use lines::{Line, Lines, Value};
use std::collections::HashMap;

const SYSTEM_FOLDERS: [&str; 6] = [
    "/bin/",
    "/sbin/",
    "/usr/bin/",
    "/usr/sbin/",
    "/usr/local/bin/",
    "/opt/homebrew/bin/",
];
const ROOT_FLAGS_HOLD_BELOW: [&str; 2] = ["helm", "kubectl"];
const FLAGS_END_AT_FIRST_WORD: [&str; 16] = [
    "awk", "bash", "bunx", "echo", "node", "npx", "perl", "php", "printf", "python", "python3",
    "ruby", "ssh", "strace", "tsx", "watch",
];
const STARTS_A_PROGRAM: [&str; 6] = ["dlx", "exec", "foreach", "run", "shell", "x"];
pub(super) const FIND_STARTS_A_PROGRAM: [&str; 4] = ["-exec", "-execdir", "-ok", "-okdir"];
pub(super) const FIND_GOES_ON: [&str; 4] = ["\\;", "';'", "\";\"", "+"];

pub fn about_each(text: &str, split: &Split) -> Vec<Option<String>> {
    let word = |part: &Part| &text[part.at.clone()];
    let mut packed = HashMap::new();
    for command in (split.parts.iter()).filter(|part| part.kind == PartKind::Command) {
        let name = name_of(word(command));
        packed.entry(name).or_insert_with(|| fig_text(name));
    }
    let lists: HashMap<_, _> = (packed.iter())
        .map(|(name, fig)| {
            (
                *name,
                (lines::own(name), fig.as_deref().and_then(first_line)),
            )
        })
        .collect();
    let mut readers = HashMap::new();
    let about = |(at, part): (usize, &Part)| match part.kind {
        PartKind::Command => {
            let (own, fig) = lists[name_of(word(part))];
            let root = Node::new(None, own, fig)?;
            let says = root.says();
            readers.insert(at, Reader::new(root));
            says
        }
        PartKind::Flag | PartKind::Argument | PartKind::Quoted | PartKind::Variable => {
            let command = part.of_command?;
            let reader: &mut Reader = readers.get_mut(&command)?;
            let says = match part.kind {
                PartKind::Flag | PartKind::Argument => reader.about(word(part)),
                _ => None,
            };
            if reader.go_on_if_known(word(part)).is_none() {
                readers.remove(&command);
            }
            says
        }
        _ => None,
    };
    split.parts.iter().enumerate().map(about).collect()
}

fn first_line(text: &str) -> Option<Line<'_>> {
    Lines::of(text).each().next()
}

fn name_of(typed: &str) -> &str {
    let bare = SYSTEM_FOLDERS
        .iter()
        .find_map(|folder| typed.strip_prefix(folder));
    bare.unwrap_or(typed)
}

fn fig_text(name: &str) -> Option<String> {
    match lines::own(name) {
        Some(own) if !own.adds_to_fig() => None,
        _ => lines::unpack_fig(name),
    }
}

struct Reader<'a> {
    root: Option<Node<'a>>,
    node: Node<'a>,
    words: usize,
    next: Next,
}

#[derive(PartialEq)]
enum Next {
    AnyWord,
    ValueOfFlag,
    WordOfOtherCommand,
}

impl<'a> Reader<'a> {
    fn new(root: Node<'a>) -> Self {
        Reader {
            root: None,
            node: root,
            words: 0,
            next: Next::AnyWord,
        }
    }

    fn go_on_if_known(&mut self, word: &str) -> Option<()> {
        self.words += 1;
        match self.next {
            Next::ValueOfFlag => self.next = Next::AnyWord,
            Next::WordOfOtherCommand if FIND_GOES_ON.contains(&word) => self.next = Next::AnyWord,
            Next::WordOfOtherCommand => {}
            Next::AnyWord if word == "--" => return None,
            Next::AnyWord if word.starts_with('-') => self.next = self.after_flag(word),
            Next::AnyWord if word.starts_with('+') => {}
            Next::AnyWord => match self.node.subcommand(word) {
                Some(below) => {
                    let above = std::mem::replace(&mut self.node, below);
                    self.root.get_or_insert(above);
                }
                None if self.node.flags_end_at_first_word() => return None,
                None => {}
            },
        }
        Some(())
    }

    fn after_flag(&self, word: &str) -> Next {
        if self.node.path == "find" && FIND_STARTS_A_PROGRAM.contains(&word) {
            return Next::WordOfOtherCommand;
        }
        let last = self.flags(word).and_then(|mut flags| flags.pop());
        match last.map_or_else(|| self.node.listed_value(word), |flag| Some(flag.value)) {
            Some(Value::Follows) => Next::ValueOfFlag,
            _ => Next::AnyWord,
        }
    }

    fn about(&self, word: &str) -> Option<String> {
        if self.next != Next::AnyWord {
            return None;
        }
        if word.starts_with('-') {
            return self.flags(word).map(told);
        }
        if let Some(below) = self.node.subcommand(word) {
            return below.says();
        }
        if let Some((name, _)) = word.split_once('=') {
            let setting = self.node.flag(name.to_string())?;
            return (setting.value == Value::Follows).then(|| told(vec![setting]));
        }
        let first = (self.words == 0).then_some(word)?;
        let letters = first.chars().map(|c| self.node.flag(format!("'{c}")));
        letters.collect::<Option<_>>().map(told)
    }

    fn flag(&self, name: String) -> Option<Flag<'a>> {
        let root = self.root.as_ref().filter(|root| root.flags_hold_below());
        (self.node.flag(name.clone())).or_else(|| root?.flag(name))
    }

    fn flags(&self, word: &str) -> Option<Vec<Flag<'a>>> {
        let (name, attached) = match word.split_once('=') {
            Some((name, _)) => (name, true),
            None => (word, false),
        };
        if let Some(mut flag) = self.flag(name.to_string()) {
            if attached {
                flag.value = Value::Attached;
            }
            return Some(vec![flag]);
        }
        let letters = word.strip_prefix('-')?;
        self.group(letters).or_else(|| {
            let is_number = !letters.is_empty() && letters.chars().all(|c| c.is_ascii_digit());
            Some(vec![self.flag(is_number.then(|| "-#".to_string())?)?])
        })
    }

    fn group(&self, letters: &str) -> Option<Vec<Flag<'a>>> {
        if letters.is_empty() || letters.starts_with('-') || !self.node.reads_groups() {
            return None;
        }
        let mut flags: Vec<Flag> = vec![];
        let mut rest = letters.chars();
        while let Some(letter) = rest.next() {
            let mut flag = self.flag(format!("-{letter}"))?;
            let has_value = flag.value != Value::None;
            if has_value && !rest.as_str().is_empty() {
                flag.value = Value::Attached;
            }
            if flags.iter().all(|before| before.name != flag.name) {
                flags.push(flag);
            }
            if has_value {
                break;
            }
        }
        Some(flags)
    }
}

struct Flag<'a> {
    name: String,
    says: &'a str,
    value: Value,
}

fn told(flags: Vec<Flag>) -> String {
    if let [one] = &flags[..] {
        return one.says.to_string();
    }
    let each = flags
        .iter()
        .map(|f| format!("{}: {}", f.name.trim_start_matches('\''), f.says));
    each.collect::<Vec<_>>().join(" · ")
}

struct Node<'a> {
    path: String,
    own: Option<Line<'a>>,
    fig: Option<Line<'a>>,
}

impl<'a> Node<'a> {
    fn new(above: Option<&str>, own: Option<Line<'a>>, fig: Option<Line<'a>>) -> Option<Self> {
        let name = own.or(fig)?.name();
        let path = above.map_or(name.to_string(), |above| format!("{above} {name}"));
        Some(Node { path, own, fig })
    }

    fn sources(&self) -> impl Iterator<Item = Line<'a>> {
        self.own.into_iter().chain(self.fig)
    }

    fn says(&self) -> Option<String> {
        let mut says = self.sources().map(|line| line.says);
        says.find(|says| !says.is_empty()).map(str::to_string)
    }

    fn subcommand(&self, name: &str) -> Option<Self> {
        let below = |line: Option<Line<'a>>| line?.below.subcommand(name);
        Node::new(Some(&self.path), below(self.own), below(self.fig))
    }

    fn flag(&self, name: String) -> Option<Flag<'a>> {
        let (says, value) = self.sources().find_map(|line| line.below.flag(&name))?;
        let value = self.listed_value(&name).unwrap_or(value);
        Some(Flag { name, says, value })
    }

    fn listed_value(&self, flag: &str) -> Option<Value> {
        let mut listed = values::of(&self.path)?.split_whitespace();
        listed.find_map(|listed| lines::value_after(flag, listed))
    }

    fn is_all_our_own(&self) -> bool {
        self.fig.is_none()
    }

    fn reads_groups(&self) -> bool {
        self.is_all_our_own() || values::of(&self.path).is_some()
    }

    fn flags_hold_below(&self) -> bool {
        self.is_all_our_own() || ROOT_FLAGS_HOLD_BELOW.contains(&&*self.path)
    }

    fn flags_end_at_first_word(&self) -> bool {
        let starts_a_program =
            (self.path.rsplit_once(' ')).is_some_and(|(_, last)| STARTS_A_PROGRAM.contains(&last));
        starts_a_program
            || FLAGS_END_AT_FIRST_WORD.contains(&&*self.path)
            || (self.sources()).any(|line| line.below.subcommands().next().is_some())
    }
}
