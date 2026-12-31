use clerse_protocol::{NodeContent, ToolCall, ToolKind, ViewItem};

pub(super) fn last_read_in<'a>(reply: &'a NodeContent, file: &ViewItem) -> Option<&'a ToolCall> {
    let path = file.path.as_deref()?;
    let gave_it = |t: &&ToolCall| {
        t.kind == ToolKind::Read && !t.is_error && t.input["file_path"].as_str() == Some(path)
    };
    reply.tools.iter().rev().find(gave_it)
}

pub(super) fn is_whole_file(read: &str, text: &str) -> bool {
    let numbered: Option<Vec<&str>> = (1..).zip(read.lines()).map(without_number).collect();
    let is_numbered_text = |mut lines: Vec<&str>| {
        lines.pop_if(|after_the_last_break| after_the_last_break.is_empty());
        lines.into_iter().eq(text.lines())
    };
    read.lines().eq(text.lines()) || numbered.is_some_and(is_numbered_text)
}

fn without_number((n, line): (u32, &str)) -> Option<&str> {
    let (number, line) = line.trim_start().split_once('\t')?;
    (number.parse() == Ok(n)).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::CUT_MARK;
    use serde_json::json;

    #[test]
    fn a_read_gave_the_whole_file_with_or_without_numbers() {
        for text in ["a\n\tb", "a\n\tb\n", "a\r\n\tb\r\n"] {
            assert!(is_whole_file("1\ta\n2\t\tb\n3\t", text), "{text:?}");
            assert!(is_whole_file("     1\ta\n     2\t\tb", text), "{text:?}");
            assert!(is_whole_file("a\n\tb\n", text), "{text:?}");
        }
        assert!(is_whole_file("1\ta\n2\t\n3\t", "a\n\n"));
        assert!(is_whole_file("1\t1\té", "1\té"), "a number of the file");
        assert!(is_whole_file("1\té", "1\té"), "a number of the file");
    }

    #[test]
    fn a_part_of_a_file_or_another_text_is_not_the_whole_file() {
        let cut = format!("1\ta\n{CUT_MARK}");
        for (read, text) in [
            ("1\ta\n2\tb", "a"),
            ("1\ta", "a\nb"),
            ("1\ta\n2\t", "a\n\n"),
            ("2\tb", "b"),
            ("1\ta\n3\tc", "a\nc"),
            ("1\ta", "a "),
            ("1\ta\n2\t\n3\tb", "a\nb"),
            (cut.as_str(), "a"),
            ("", "a"),
        ] {
            assert!(!is_whole_file(read, text), "{read:?} and {text:?}");
        }
    }

    #[test]
    fn the_last_read_of_a_file_is_the_newest_one_that_worked() {
        let call = |id: &str, kind: &str, path: &str, is_error: bool| {
            json!({"id": id, "name": kind, "kind": kind, "input": {"file_path": path},
                "is_error": is_error})
        };
        let reply = json!({"text": "", "tools": [
            call("first", "read", "/a.md", false),
            call("newest", "read", "/a.md", false),
            call("failed", "read", "/a.md", true),
            call("edit", "edit", "/a.md", false),
            call("another", "read", "/b.md", false),
        ]});
        let reply: NodeContent = serde_json::from_value(reply).unwrap();
        let last = |path: Option<&str>| {
            let item = json!({"kind": "file", "title": "a", "path": path});
            let item: ViewItem = serde_json::from_value(item).unwrap();
            last_read_in(&reply, &item).map(|t| t.id.clone())
        };
        assert_eq!(last(Some("/a.md")).as_deref(), Some("newest"));
        assert_eq!(last(Some("/c.md")), None);
        assert_eq!(last(None), None);
    }
}
