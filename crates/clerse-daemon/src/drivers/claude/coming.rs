//! A call whose input the model still writes: what of it can be read already. The CLI prints the
//! input in pieces of JSON, cut anywhere (`dev/fixtures/claude/allow.ndjson`).

use super::parser::call_row;
use crate::drivers::event::ToolStart;
use serde_json::{Map, Value};

/// What a row says of a call. Of all else the input has, only the whole of it is told.
const SHOWN: [&str; 9] = [
    "command",
    "description",
    "file_path",
    "name",
    "notebook_path",
    "path",
    "pattern",
    "query",
    "url",
];

pub(super) struct Coming {
    id: String,
    name: String,
    known: Map<String, Value>,
    /// The JSON from the string or the token on that is not closed yet.
    open: String,
    /// How much of `open` was looked at.
    seen: usize,
    in_string: bool,
    escaped: bool,
    depth: usize,
    /// Of the outermost object: the key whose value comes.
    key: Option<String>,
}

impl Coming {
    pub(super) fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            known: Map::new(),
            open: String::new(),
            seen: 0,
            in_string: false,
            escaped: false,
            depth: 0,
            key: None,
        }
    }

    pub(super) fn call(&self) -> ToolStart {
        let (name, kind, input) = call_row(self.name.clone(), self.known.clone().into());
        ToolStart {
            id: self.id.clone(),
            name,
            kind,
            input,
        }
    }

    /// True: more of what is shown is known now. Text counts once its closing quote is there.
    pub(super) fn reads(&mut self, piece: &str) -> bool {
        self.open.push_str(piece);
        let (mut news, mut start) = (false, 0);
        for at in self.seen..self.open.len() {
            let c = self.open.as_bytes()[at];
            if self.in_string {
                match c {
                    _ if self.escaped => self.escaped = false,
                    b'\\' => self.escaped = true,
                    b'"' => {
                        self.in_string = false;
                        news |= self.closes(start, at);
                        start = at + 1;
                    }
                    _ => {}
                }
                continue;
            }
            start = at;
            match c {
                b'"' => self.in_string = true,
                b'{' | b'[' => self.depth += 1,
                b'}' | b']' => self.depth = self.depth.saturating_sub(1),
                b',' if self.depth == 1 => self.key = None,
                _ => {}
            }
        }
        if self.in_string {
            self.open.drain(..start);
        } else {
            self.open.clear();
        }
        self.seen = self.open.len();
        news
    }

    /// The string from the quote at `start` to the one at `end`.
    fn closes(&mut self, start: usize, end: usize) -> bool {
        if self.depth != 1 {
            return false;
        }
        let shown = self.key.as_deref().map(|key| SHOWN.contains(&key));
        if shown == Some(false) {
            return false;
        }
        let Ok(text) = serde_json::from_str::<String>(&self.open[start..=end]) else {
            return false;
        };
        match self.key.clone() {
            Some(key) => self.known.insert(key, text.into()).is_none(),
            None => {
                self.key = Some(text);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(pieces: &[&str]) -> (Vec<bool>, Value) {
        let mut c = Coming::new("t".into(), "Write".into());
        let news = pieces.iter().map(|p| c.reads(p)).collect();
        (news, c.call().input)
    }

    #[test]
    fn a_path_is_read_once_its_closing_quote_is_there() {
        let all = [
            "",
            "{\"file_pa",
            "th\": \"/p/a \\\"b\\\\",
            "c.md\"",
            ", \"content\": \"# A\\n\\\"path\\\": \\\"x\\\"",
        ];
        assert_eq!(read(&all[..3]), (vec![false; 3], json!({})));
        let (news, input) = read(&all);
        assert_eq!(news, [false, false, false, true, false]);
        assert_eq!(input, json!({"file_path": "/p/a \"b\\c.md"}));
    }

    #[test]
    fn only_the_outermost_object_counts_wherever_the_pieces_are_cut() {
        let whole = json!({
            "edits": [{"path": "no", "url": ["no"]}], "content": "a, \"path\": \"no\" \u{e9}\u{1f600}",
            "n": 1, "path": "caf\u{e9} \u{1f600}", "last": {"command": "no"}
        });
        let text = whole.to_string();
        let pieces: Vec<String> = text.chars().map(String::from).collect();
        let pieces: Vec<&str> = pieces.iter().map(String::as_str).collect();
        let want = json!({"path": "caf\u{e9} \u{1f600}"});
        assert_eq!(read(&pieces).1, want);
        assert_eq!(read(&[&text]).1, want);
    }
}
