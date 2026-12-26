use crate::{NodeContent, ViewItem};

struct Fence<'a> {
    indent: usize,
    mark: char,
    marks: usize,
    says: &'a str,
}

impl<'a> Fence<'a> {
    fn of(line: &'a str) -> Option<Self> {
        let at = line.trim_start_matches(' ');
        let mark = at.chars().next().filter(|c| matches!(c, '`' | '~'))?;
        let says = at.trim_start_matches(mark);
        let marks = at.len() - says.len();
        let inline = mark == '`' && says.contains('`');
        (marks >= 3 && !inline).then(|| Self {
            indent: line.len() - at.len(),
            mark,
            marks,
            says: says.trim(),
        })
    }

    fn is_closed_by(&self, line: &str) -> bool {
        Fence::of(line).is_some_and(|end| {
            end.mark == self.mark && end.marks >= self.marks && end.says.is_empty()
        })
    }

    fn within<'l>(&self, line: &'l str) -> &'l str {
        let spaces = line.len() - line.trim_start_matches(' ').len();
        &line[spaces.min(self.indent)..]
    }
}

fn is_figure_block(language: Option<&str>) -> bool {
    matches!(language, Some("ui" | "genui"))
}

impl NodeContent {
    fn holds_figure(&self, source: &str) -> bool {
        let whole = |text: &str| -> Vec<String> {
            let text = text.trim_end().trim_start_matches(['\r', '\n']);
            text.lines().map(str::to_owned).collect()
        };
        let source = whole(source);
        let mut lines = self.text.lines();
        while let Some(line) = lines.next() {
            let Some(open) = Fence::of(line) else {
                continue;
            };
            let block = lines.by_ref().take_while(|l| !open.is_closed_by(l));
            let block: Vec<&str> = block.map(|l| open.within(l)).collect();
            let language = open.says.split_whitespace().next();
            if is_figure_block(language) && whole(&block.join("\n")) == source {
                return true;
            }
        }
        false
    }
}

impl ViewItem {
    pub fn is_as_written(&self, reply: &NodeContent) -> bool {
        let text = self.text.as_deref().filter(|t| !t.trim().is_empty());
        self.versions.is_empty() && text.is_some_and(|t| reply.holds_figure(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_figure_is_as_written_while_its_reply_holds_the_whole_block() {
        let reply = NodeContent {
            text:
                "Two:\n```ui\na = 1\nb = 2\n```\n- in a list\n\n  ````ui\n  c = 3\n  ```\n  ````\n\
                ~~~ ui wide\nd = [\n  4\n```\n~~~\n```python\ne = 5\n```\n```ui\nf = 6"
                    .into(),
            ..Default::default()
        };
        let written = |text: &str, versions: &[&str]| {
            let item = json!({"kind": "figure", "title": "f", "text": text, "versions": versions});
            let item: ViewItem = serde_json::from_value(item).unwrap();
            item.is_as_written(&reply)
        };
        assert!(written("a = 1\nb = 2", &[]));
        assert!(written("a = 1\nb = 2\n", &[]));
        assert!(written("c = 3\n```", &[]));
        assert!(written("d = [\n  4\n```", &[]), "between tildes");
        assert!(written("f = 6", &[]), "never closed");
        assert!(!written("d = [\n4\n```", &[]), "another indentation");
        assert!(!written("e = 5", &[]), "not a figure");
        for part in ["a = 1", "b = 2", "a = 1\nb = 3", "Two:", " ", "- in a list"] {
            assert!(!written(part, &[]), "{part}");
        }
        assert!(
            !written("a = 1\nb = 2", &["c = 3"]),
            "the other block of the reply"
        );
    }
}
