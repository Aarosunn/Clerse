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
            "Agent x is done.",
            "An Agent 12 is done.",
            "Another chat, number 12 (\"Docs\"), is done.",
            "Command 12 (\"ls\") is done.",
        ] {
            assert_eq!(read_helper_note(text), None, "{text}");
        }
    }
}
