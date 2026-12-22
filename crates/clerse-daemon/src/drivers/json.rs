//! Lines of a CLI that are no JSON as they stand. Pure.

use serde::de::IgnoredAny;
use std::borrow::Cow;

/// `line` as JSON takes it, if it can be mended: bytes that are no UTF-8, and halves of a surrogate
/// pair, are replaced. JavaScript writes such a half when it cuts a text inside an emoji. `None`:
/// there is nothing of the kind in it.
pub(crate) fn mend(line: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(line);
    whole_pairs(&text).or(match text {
        Cow::Owned(replaced) => Some(replaced),
        Cow::Borrowed(_) => None,
    })
}

/// `text` without halves of surrogate pairs; `None`: it has none.
fn whole_pairs(text: &str) -> Option<String> {
    // The UTF-16 unit that is escaped at `at`.
    let unit = |at: usize| {
        let hex = text.get(at..at + 6)?.strip_prefix("\\u")?;
        u16::from_str_radix(hex, 16).ok()
    };
    let (mut mended, mut done, mut at) = (String::new(), 0, 0);
    while let Some(next) = text.get(at..).and_then(|rest| rest.find('\\')) {
        at += next;
        match (unit(at), unit(at + 6)) {
            (Some(0xD800..=0xDBFF), Some(0xDC00..=0xDFFF)) => at += 12,
            (Some(0xD800..=0xDFFF), _) => {
                mended.push_str(&text[done..at]);
                mended.push_str("\\ufffd");
                at += 6;
                done = at;
            }
            (Some(_), _) => at += 6,
            (None, _) => at += 2, // e.g. an escaped backslash
        }
    }
    (done > 0).then(|| mended + &text[done..])
}

/// Is it one message and nothing else?
pub(crate) fn is_whole(line: &[u8]) -> bool {
    serde_json::from_slice::<IgnoredAny>(line).is_ok()
}

/// Where the whole message begins that follows the first part of another one in `line`, which was cut
/// before its line end.
pub(crate) fn second_message(line: &str) -> Option<usize> {
    // What stands inside a message does not reach to its end.
    (line.match_indices("{\"").map(|(at, _)| at))
        .filter(|at| *at > 0)
        .find(|at| is_whole(&line.as_bytes()[*at..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn half_a_pair_and_foreign_bytes_are_replaced_and_nothing_else() {
        let read = |line: &[u8]| -> Value { serde_json::from_str(&mend(line).unwrap()).unwrap() };
        assert_eq!(
            read(br#"["a\ud83d", "\ude00b"]"#),
            json!(["a\u{fffd}", "\u{fffd}b"])
        );
        // A whole pair stays, also beside a half; an escaped backslash begins no escape.
        assert_eq!(
            read(br#"["\ud83d\ude00\ud83d", "\\ud83d"]"#),
            json!(["\u{1f600}\u{fffd}", "\\ud83d"])
        );
        assert_eq!(read(b"[\"a\xffb\"]"), json!(["a\u{fffd}b"]));
        for fine in [
            r#"["\ud83d\ude00", "\n\\ud83d"]"#,
            "",
            "\\",
            "\\u",
            "\\\u{e9}",
        ] {
            assert_eq!(mend(fine.as_bytes()), None, "{fine}");
        }
    }

    #[test]
    fn a_whole_message_is_found_behind_a_cut_one() {
        let whole = r#"{"type":"b","x":[{"type":"c"}]}"#;
        for cut in [r#"{"type":"a","x":[{"type":"t"#, "Warning: "] {
            let line = format!("{cut}{whole}");
            assert_eq!(second_message(&line), Some(cut.len()));
        }
        assert_eq!(second_message(whole), None);
        assert_eq!(second_message(&whole[..20]), None);
    }
}
