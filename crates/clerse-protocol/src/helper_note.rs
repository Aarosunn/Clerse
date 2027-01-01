use crate::AgentId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperState {
    Done,
    Failed,
    Stopped,
    Silent,
}

impl HelperState {
    const ALL: [Self; 4] = [Self::Done, Self::Failed, Self::Stopped, Self::Silent];

    pub fn in_words(self) -> &'static str {
        match self {
            Self::Done => "is done",
            Self::Failed => "has failed",
            Self::Stopped => "was stopped",
            Self::Silent => "still runs and has given no sign",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelperNote<'a> {
    pub id: AgentId,
    pub name: Option<&'a str>,
    pub state: HelperState,
}

pub fn start_helper_note(id: AgentId, name: &str, most: usize, state: HelperState) -> String {
    let (name, how) = (in_quotes(name, most), state.in_words());
    format!("Agent {id}{name} {how}")
}

pub fn read_helper_note(text: &str) -> Option<HelperNote<'_>> {
    let (id, rest) = text.strip_prefix("Agent ")?.split_once(' ')?;
    let quoted = rest.strip_prefix("(\"").and_then(|r| r.split_once("\") "));
    let (name, how) = quoted.map_or((None, rest), |(name, how)| (Some(name), how));
    let says = |state: &HelperState| {
        let after = how.strip_prefix(state.in_words());
        after.is_some_and(|after| !after.starts_with(char::is_alphanumeric))
    };
    Some(HelperNote {
        id: id.parse().ok()?,
        name,
        state: HelperState::ALL.into_iter().find(says)?,
    })
}

pub fn in_quotes(name: &str, most: usize) -> String {
    let is_quote = |c: &char| matches!(c, '"' | '\u{201c}'..='\u{201f}');
    let name: String = name.chars().filter(|c| !is_quote(c)).collect();
    let words = name.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    match words.is_empty() {
        true => String::new(),
        false => {
            let name: String = words.join(" ").chars().take(most).collect();
            format!(" (\"{}\")", name.trim_end())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use HelperState::{Done, Failed, Silent, Stopped};

    const MOST: usize = 40;

    #[test]
    fn what_is_written_about_a_helper_is_read_back() {
        let long = "ä".repeat(MOST + 1);
        let cut = "ä".repeat(MOST);
        for state in [Done, Failed, Stopped, Silent] {
            for (given, name) in [
                ("Docs", Some("Docs")),
                ("", None),
                ("\"\u{201c}\n", None),
                ("a (b) c", Some("a (b) c")),
                ("a) is done", Some("a) is done")),
                ("was stopped", Some("was stopped")),
                ("say \"yes\") has failed", Some("say yes) has failed")),
                ("two\nlines", Some("two lines")),
                (&long, Some(&cut)),
            ] {
                let written = start_helper_note(12, given, MOST, state);
                let note = HelperNote {
                    id: 12,
                    name,
                    state,
                };
                for after in ["", ". Call agent_result.", " for at least 5 minutes."] {
                    let text = format!("{written}{after}");
                    assert_eq!(read_helper_note(&text), Some(note), "{text}");
                }
            }
        }
    }

    #[test]
    fn a_note_about_a_helper_begins_with_these_words() {
        for (name, state, text) in [
            ("Docs", Done, "Agent 12 (\"Docs\") is done"),
            ("Docs", Failed, "Agent 12 (\"Docs\") has failed"),
            ("", Stopped, "Agent 12 was stopped"),
            (
                "Docs",
                Silent,
                "Agent 12 (\"Docs\") still runs and has given no sign",
            ),
        ] {
            assert_eq!(start_helper_note(12, name, MOST, state), text);
        }
    }

    #[test]
    fn a_text_that_is_no_note_about_a_helper_gives_nothing() {
        for text in [
            "",
            "Agent ",
            "Agent 12",
            "Agent 12 ",
            "Agent 12 (\"Docs",
            "Agent 12 (\"Docs\") ",
            "Agent 12 (\"Docs\") sleeps.",
            "Agent 12 has failedover.",
            "Agent 12 (\"Docs\") is doneé",
            "Agent 12 was stopped2",
            "Agent 12 still runs and has given no signal.",
            "Agent x is done.",
            "An Agent 12 is done.",
            "Another chat, number 12 (\"Docs\"), is done.",
            "Command 12 (\"ls\") is done.",
        ] {
            assert_eq!(read_helper_note(text), None, "{text}");
        }
    }
}
