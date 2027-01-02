use super::*;
use crate::derive::relative_time;
use clerse_protocol::{AccountId, NodeId, Session};

pub const RESUME: &str = "/resume ";
pub const WIPE_OTHERS: &str = "/wipe ";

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
        .filter_map(|session| {
            let talk = Talk {
                chat: None,
                title: session.title.as_deref(),
                last_used: session.last_used,
                messages: session.messages,
            };
            Some(SessionRow {
                session_id: session.session_id.clone(),
                account_id: session.account_id,
                drawn: row(talk, &words, now_ms)?,
            })
        })
        .collect()
}

struct Talk<'a> {
    chat: Option<NodeId>,
    title: Option<&'a str>,
    last_used: i64,
    messages: u32,
}

fn row(talk: Talk, words: &str, now_ms: i64) -> Option<SuggestRow> {
    let title = talk.title.map(on_one_line);
    let matched = match words {
        "" => 0..0,
        _ => {
            let at = title.as_ref()?.to_ascii_lowercase().find(words)?;
            at..at + words.len()
        }
    };
    let messages = match talk.messages {
        1 => "1 message".into(),
        n => format!("{n} messages").into(),
    };
    Some(SuggestRow {
        chat: talk.chat,
        label: title.map_or(UNTITLED.into(), SharedString::from),
        matched,
        note: Some(relative_time(talk.last_used, now_ms).into()),
        kind: SuggestKind::Session { messages },
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherChat {
    pub chat: NodeId,
    pub title: String,
    pub last_used: i64,
    pub messages: u32,
    pub sessions: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OtherChats {
    pub list: Vec<OtherChat>,
    pub own_sessions: Vec<String>,
}

pub fn wipe_query(text: &str) -> Option<String> {
    let typed = text.strip_prefix(WIPE)?;
    let words: Vec<&str> = typed.split_whitespace().collect();
    typed
        .starts_with(char::is_whitespace)
        .then(|| words.join(" "))
}

pub fn bare_wipe(text: &str) -> bool {
    wipe_query(text).as_deref() == Some("")
}

pub fn wipe_rows(chats: &[OtherChat], words: &str, now_ms: i64) -> Vec<SuggestRow> {
    let words = words.to_ascii_lowercase();
    let talks = chats.iter().map(|c| Talk {
        chat: Some(c.chat),
        title: Some(&c.title),
        last_used: c.last_used,
        messages: c.messages,
    });
    talks.filter_map(|talk| row(talk, &words, now_ms)).collect()
}

pub fn ids(words: &str) -> Option<Vec<&str>> {
    let ids: Vec<&str> = words.split(' ').collect();
    ids.iter().all(|word| is_session_id(word)).then_some(ids)
}

fn is_session_id(word: &str) -> bool {
    let parts: Vec<&str> = word.split('-').collect();
    let hex = |part: &&str| part.bytes().all(|b| b.is_ascii_hexdigit());
    parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12]) && parts.iter().all(hex)
}

impl OtherChats {
    pub fn of_ids(&self, ids: &[&str]) -> Result<Vec<OtherChat>, String> {
        let mut found: Vec<OtherChat> = vec![];
        for (i, id) in ids.iter().enumerate() {
            let is_it = |session: &String| session.eq_ignore_ascii_case(id);
            if ids[..i]
                .iter()
                .any(|before| before.eq_ignore_ascii_case(id))
            {
                return Err(format!("{id} stands there twice"));
            }
            if self.own_sessions.iter().any(is_it) {
                return Err(format!("{id} is this chat: /wipe alone wipes it"));
            }
            let mut of = (self.list.iter()).filter(|c| c.sessions.iter().any(is_it));
            match (of.next(), of.next()) {
                (Some(chat), None) if found.contains(chat) => {}
                (Some(chat), None) => found.push(chat.clone()),
                (Some(_), Some(_)) => {
                    return Err(format!("{id} is in several chats: pick one by its title"));
                }
                (None, _) => return Err(format!("No chat in this folder has the id {id}")),
            }
        }
        Ok(found)
    }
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
    fn a_line_break_behind_wipe_is_a_space_and_another_word_is_another_command() {
        for (text, words) in [
            ("/wipe ", Some("")),
            ("/wipe  \n ", Some("")),
            ("/wipe fix", Some("fix")),
            ("/wipe  fix\nthe \u{e9} ", Some("fix the \u{e9}")),
            ("/wipe\nfix", Some("fix")),
            ("/wipe", None),
            ("/wiped fix", None),
            ("/wipe-now fix", None),
            (" /wipe fix", None),
            ("see /wipe fix", None),
            ("", None),
        ] {
            assert_eq!(wipe_query(text).as_deref(), words, "{text:?}");
        }
    }

    #[test]
    fn only_whole_session_ids_count_as_ids() {
        let id = "0f0e0d0c-1111-4222-8333-00000000002A";
        assert_eq!(ids(id), Some(vec![id]));
        assert_eq!(ids(&format!("{id} {id}")), Some(vec![id, id]));
        let one_off = [
            &id[1..],
            &id[..35],
            &id.replace('-', "_"),
            &id.replace('A', "g"),
            &format!("{id}-"),
            &format!("{id} fix"),
            "40",
            "",
        ];
        for words in one_off {
            assert_eq!(ids(words), None, "{words:?}");
        }
    }

    #[test]
    fn an_old_id_of_a_chat_names_it_too_and_one_in_two_chats_names_none() {
        let chat = |chat, sessions: &[&str]| OtherChat {
            chat,
            title: String::new(),
            last_used: 0,
            messages: 1,
            sessions: sessions.iter().copied().map(String::from).collect(),
        };
        let chats = OtherChats {
            list: vec![chat(1, &["old", "new", "both"]), chat(3, &["both", "c"])],
            own_sessions: vec!["own".into()],
        };
        let found = |ids: &[&str]| {
            let found = chats.of_ids(ids);
            found.map(|found| found.iter().map(|c| c.chat).collect::<Vec<_>>())
        };
        assert_eq!(found(&["NEW"]), Ok(vec![1]));
        assert_eq!(found(&["c", "old", "new"]), Ok(vec![3, 1]));
        for wrong in ["both", "own", "none"] {
            let said = found(&["c", wrong]).unwrap_err();
            assert!(said.contains(wrong), "{said}");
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
                chat: None,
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
