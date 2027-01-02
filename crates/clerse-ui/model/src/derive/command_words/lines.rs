use std::io::Read;

const OWN: Lines = Lines {
    text: include_str!("own.txt"),
    depth: 0,
};
const FIG: &[u8] = include_bytes!("../../../../theme/assets/commands.bin");
const WHOLE: &str = "pack-commands.py wrote it whole";

#[derive(Clone, Copy)]
pub(super) struct Lines<'a> {
    text: &'a str,
    depth: usize,
}

#[derive(Clone, Copy)]
pub(super) struct Line<'a> {
    names: &'a str,
    pub(super) says: &'a str,
    pub(super) below: Lines<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Value {
    None,
    Attached,
    Follows,
}

pub(super) fn own(command: &str) -> Option<Line<'static>> {
    OWN.each()
        .find(|line| line.names().any(|name| name == command))
}

pub(super) fn unpack_fig(command: &str) -> Option<String> {
    let mut from = 0;
    let (index, blocks) = fig();
    for entry in index.lines() {
        let (name, bytes) = entry.split_once(' ').expect(WHOLE);
        let to = from + bytes.parse::<usize>().expect(WHOLE);
        if name == command {
            let mut text = String::new();
            let mut packed = flate2::read::DeflateDecoder::new(&blocks[from..to]);
            packed.read_to_string(&mut text).expect(WHOLE);
            return Some(text);
        }
        from = to;
    }
    None
}

fn fig() -> (&'static str, &'static [u8]) {
    let ends = FIG.windows(2).position(|w| w == b"\n\n").expect(WHOLE);
    let index = std::str::from_utf8(&FIG[..ends]).expect(WHOLE);
    (index, &FIG[ends + 2..])
}

impl<'a> Lines<'a> {
    pub(super) fn of(text: &'a str) -> Self {
        Lines { text, depth: 0 }
    }

    pub(super) fn each(self) -> impl Iterator<Item = Line<'a>> {
        let mut rest = self.text;
        std::iter::from_fn(move || {
            let (head, after) = rest.split_once('\n')?;
            let deeper = (after.split_inclusive('\n')).take_while(|l| indent(l) > self.depth);
            let (text, after) = after.split_at(deeper.map(str::len).sum());
            rest = after;
            let (names, says) = head[self.depth..].split_once(": ")?;
            let depth = self.depth + 1;
            let below = Lines { text, depth };
            Some(Line { names, says, below })
        })
    }

    pub(super) fn subcommands(self) -> impl Iterator<Item = Line<'a>> {
        self.each()
            .filter(|line| !line.names.starts_with(['-', '\'']) && !line.names.ends_with('='))
    }

    pub(super) fn subcommand(self, name: &str) -> Option<Line<'a>> {
        let line = (self.subcommands()).find(|line| line.names().any(|n| n == name))?;
        let same = line.names.split_once(" >").map(|(_, sibling)| sibling);
        match same.and_then(|sibling| self.subcommand(sibling)) {
            Some(Line { names, below, .. }) => Some(Line {
                names,
                below,
                says: line.says,
            }),
            None => Some(line),
        }
    }

    pub(super) fn flag(self, name: &str) -> Option<(&'a str, Value)> {
        self.each().find_map(|line| {
            let mut names = line.names.split(' ');
            names.find_map(|n| Some((line.says, value_after(name, n)?)))
        })
    }
}

impl<'a> Line<'a> {
    pub(super) fn adds_to_fig(self) -> bool {
        self.names.starts_with('+')
    }

    pub(super) fn name(self) -> &'a str {
        self.names().next().unwrap_or(self.names)
    }

    fn names(self) -> impl Iterator<Item = &'a str> {
        let all = self.names.trim_start_matches('+').split(' ');
        all.filter(|name| !name.starts_with('>'))
    }
}

pub(super) fn value_after(flag: &str, listed: &str) -> Option<Value> {
    match listed.strip_prefix(flag)? {
        "" => Some(Value::None),
        "~" => Some(Value::Attached),
        "=" => Some(Value::Follows),
        _ => None,
    }
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

#[cfg(test)]
pub(super) mod whole {
    use super::*;

    pub(in super::super) fn names_of_fig() -> impl Iterator<Item = &'static str> {
        (fig().0.lines()).map(|entry| entry.split_once(' ').unwrap().0)
    }

    pub(in super::super) fn own_text() -> &'static str {
        OWN.text
    }
}
