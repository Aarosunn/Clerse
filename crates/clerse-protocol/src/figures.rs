use crate::{NodeContent, ViewItem};

fn fence(line: &str) -> usize {
    let line = line.trim();
    let ticks = line.len() - line.trim_start_matches('`').len();
    if ticks < 3 || line[ticks..].contains('`') {
        return 0;
    }
    ticks
}

impl NodeContent {
    fn holds_block(&self, source: &str) -> bool {
        let source = || source.trim().lines().map(str::trim);
        let mut lines = self.text.lines();
        while let Some(line) = lines.next() {
            let open = fence(line);
            if open == 0 {
                continue;
            }
            let closes = |l: &&str| fence(l) >= open && l.trim().len() == fence(l);
            let block: Vec<&str> = lines.by_ref().take_while(|l| !closes(l)).collect();
            if block.join("\n").trim().lines().map(str::trim).eq(source()) {
                return true;
            }
        }
        false
    }
}

impl ViewItem {
    pub fn is_as_written(&self, reply: &NodeContent) -> bool {
        let text = self.text.as_deref().filter(|t| !t.trim().is_empty());
        self.versions.is_empty() && text.is_some_and(|t| reply.holds_block(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_figure_is_as_written_while_its_reply_holds_the_whole_block() {
        let reply = NodeContent {
            text: "Two:\n```ui\na = 1\nb = 2\n```\n- in a list\n\n  ````ui\n  c = 3\n  ```\n  ````"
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
        for part in ["a = 1", "b = 2", "a = 1\nb = 3", "Two:", " ", "- in a list"] {
            assert!(!written(part, &[]), "{part}");
        }
        assert!(
            !written("a = 1\nb = 2", &["c = 3"]),
            "the other block of the reply"
        );
    }
}
