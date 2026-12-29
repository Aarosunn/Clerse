use super::*;
use crate::derive::relative_time;
use clerse_protocol::{AccountId, Session};

pub const RESUME: &str = "/resume ";

const UNTITLED: &str = "Untitled session";

#[derive(Clone, Debug, PartialEq)]
pub struct SessionRow {
    pub session_id: String,
    pub account_id: AccountId,
    pub drawn: SuggestRow,
}

pub fn query(text: &str, caret: usize) -> Option<&str> {
    let typed = text.get(..caret)?.strip_prefix(RESUME)?;
    (!typed.contains('\n')).then(|| typed.trim())
}

pub fn rows(sessions: &[Session], words: &str, now_ms: i64) -> Vec<SessionRow> {
    let words = words.to_ascii_lowercase();
    (sessions.iter())
        .filter_map(|session| row(session, &words, now_ms))
        .collect()
}

fn row(session: &Session, words: &str, now_ms: i64) -> Option<SessionRow> {
    let title = session.title.as_deref().map(on_one_line);
    let matched = match words {
        "" => 0..0,
        _ => {
            let at = title.as_ref()?.to_ascii_lowercase().find(words)?;
            at..at + words.len()
        }
    };
    let messages = match session.messages {
        1 => "1 message".into(),
        n => format!("{n} messages").into(),
    };
    Some(SessionRow {
        session_id: session.session_id.clone(),
        account_id: session.account_id,
        drawn: SuggestRow {
            label: title.map_or(UNTITLED.into(), SharedString::from),
            matched,
            note: Some(relative_time(session.last_used, now_ms).into()),
            kind: SuggestKind::Session { messages },
        },
    })
}

fn on_one_line(title: &str) -> String {
    title.replace("\r\n", " ").replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_192_800_000;
    const MINUTE: i64 = 60_000;

    fn session(id: &str, title: Option<&str>) -> Session {
        Session {
            session_id: id.into(),
            account_id: 1,
            title: title.map(str::to_string),
            last_used: NOW,
            messages: 2,
        }
    }

    fn found(titles: &[&str], words: &str) -> Vec<(String, Range<usize>)> {
        let sessions: Vec<_> = titles.iter().map(|t| session("a", Some(t))).collect();
        (rows(&sessions, words, NOW).into_iter())
            .map(|r| (r.drawn.label.to_string(), r.drawn.matched))
            .collect()
    }

    #[test]
    fn the_words_behind_resume_are_looked_for_without_the_spaces_around_them() {
        let at_end = |text: &'static str| query(text, text.len());
        assert_eq!(at_end("/resume fix"), Some("fix"));
        assert_eq!(at_end("/resume   fix the "), Some("fix the"));
        assert_eq!(at_end("/resume "), Some(""));
        assert_eq!(at_end("/resume    "), Some(""));
    }

    #[test]
    fn only_resume_with_a_space_at_the_very_start_looks_for_sessions() {
        for text in [
            "",
            "/resume",
            "/resumed fix",
            "see /resume x",
            " /resume x",
            "\n/resume x",
            "/resume\nfix",
            "/resume fix\n",
            "/resume fix\nthe",
        ] {
            assert_eq!(query(text, text.len()), None, "{text:?}");
        }
    }

    #[test]
    fn only_what_stands_before_the_caret_is_looked_for() {
        assert_eq!(query("/resume fix the", 11), Some("fix"));
        assert_eq!(query("/resume fix the", 10), Some("fi"));
        assert_eq!(query("/resume   fix", 8), Some(""));
        assert_eq!(query("/resume fix", 7), None, "before the space");
        assert_eq!(query("/resume fix", 0), None);
        assert_eq!(query("/resume fix\nthe", 11), Some("fix"));
        assert_eq!(query("/resume \u{e9}", 9), None, "inside a letter");
    }

    #[test]
    fn a_title_is_found_by_words_anywhere_in_it_whatever_their_case() {
        let titles = [
            "Fix the Parser",
            "Tidy tree",
            "the parser, again: the parser",
        ];
        assert_eq!(
            found(&titles, "THE parser"),
            [
                ("Fix the Parser".to_string(), 4..14),
                ("the parser, again: the parser".to_string(), 0..10),
            ],
            "the first place is lit"
        );
        assert_eq!(found(&titles, "parser fix"), []);
        assert_eq!(found(&[], "fix"), []);
    }

    #[test]
    fn the_lit_range_cuts_at_whole_letters_behind_umlauts() {
        let title = "\u{dc}ber gr\u{f6}\u{df}ere Men\u{fc}s";
        let (label, lit) = found(&[title], "MEN\u{fc}").remove(0);
        assert_eq!(&label[lit], "Men\u{fc}");
        assert_eq!(
            found(&["\u{130}stanbul"], "STAN"),
            [("\u{130}stanbul".to_string(), 2..6)]
        );
    }

    #[test]
    fn without_words_every_session_is_listed_in_its_order_and_nothing_is_lit() {
        let sessions = [
            session("c", Some("Zebra")),
            session("a", None),
            session("b", Some("Apple")),
        ];
        let listed: Vec<_> = (rows(&sessions, "", NOW).into_iter())
            .map(|r| (r.session_id, r.drawn.label.to_string(), r.drawn.matched))
            .collect();
        let row = |id: &str, label: &str| (id.to_string(), label.to_string(), 0..0);
        assert_eq!(
            listed,
            [
                row("c", "Zebra"),
                row("a", "Untitled session"),
                row("b", "Apple")
            ]
        );
    }

    #[test]
    fn a_session_without_a_title_is_not_found_by_the_words_shown_for_it() {
        assert_eq!(rows(&[session("a", None)], "untitled", NOW), []);
    }

    #[test]
    fn a_row_names_its_session_and_says_when_it_was_used_and_how_long_it_is() {
        let of = |messages, last_used| Session {
            session_id: "9f-1".into(),
            account_id: 7,
            title: Some("Fix the parser".into()),
            last_used,
            messages,
        };
        let row = |note: &'static str, messages: &'static str| SessionRow {
            session_id: "9f-1".into(),
            account_id: 7,
            drawn: SuggestRow {
                label: "Fix the parser".into(),
                matched: 0..3,
                note: Some(note.into()),
                kind: SuggestKind::Session {
                    messages: messages.into(),
                },
            },
        };
        let sessions = [
            of(1, NOW),
            of(12, NOW - 5 * MINUTE),
            of(1234, NOW - 3 * 60 * MINUTE),
            of(0, NOW - 24 * 60 * MINUTE),
        ];
        assert_eq!(
            rows(&sessions, "fix", NOW),
            [
                row("just now", "1 message"),
                row("5 min ago", "12 messages"),
                row("3 h ago", "1234 messages"),
                row("yesterday", "0 messages"),
            ]
        );
    }

    #[test]
    fn a_line_break_in_a_title_becomes_one_space_and_is_found_as_one() {
        assert_eq!(
            found(&["Fix\nthe parser", "Fix\r\nthe tree"], "fix the"),
            [
                ("Fix the parser".to_string(), 0..7),
                ("Fix the tree".to_string(), 0..7),
            ]
        );
    }
}
