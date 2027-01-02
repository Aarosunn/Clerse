//! Waiting's shell colouring: what runs never looks like a comment or a string.

use crate::derive::command::{Ink, pieces};
use crate::hub::model::{Tok, Tone};

pub(super) fn script(cmd: &str) -> Vec<Vec<Tok>> {
    let mut lines = vec![vec![]];
    for p in pieces(cmd) {
        push_lines(&mut lines, &cmd[p.at], tone(p.ink));
    }
    lines
}

pub(super) fn steps(cmd: &str) -> Vec<Vec<Tok>> {
    let mut lines = vec![vec![]];
    let mut parts = pieces(cmd).into_iter().peekable();
    while let Some(p) = parts.next() {
        let text = &cmd[p.at];
        let breaks = parts.peek().is_some_and(|next| next.breaks_line);
        match text.strip_suffix(' ').filter(|_| breaks) {
            Some(text) => {
                push_lines(&mut lines, text, tone(p.ink));
                lines.push(vec![]);
                push_lines(&mut lines, "  ", Tone::Plain);
            }
            None => push_lines(&mut lines, text, tone(p.ink)),
        }
    }
    lines
}

fn push_lines(lines: &mut Vec<Vec<Tok>>, text: &str, tone: Tone) {
    for (n, part) in text.split('\n').enumerate() {
        if n > 0 {
            lines.push(vec![]);
        }
        let line = lines.last_mut().expect("one line at least");
        match line.last_mut() {
            _ if part.is_empty() => {}
            Some(last) if last.tone == tone => last.text.push_str(part),
            _ => line.push(Tok {
                text: part.into(),
                tone,
            }),
        }
    }
}

fn tone(ink: Ink) -> Tone {
    match ink {
        Ink::Plain => Tone::Plain,
        Ink::Command => Tone::Command,
        Ink::Flag => Tone::Flag,
        Ink::Quoted => Tone::Str,
        Ink::Variable => Tone::Var,
        Ink::Keyword => Tone::Keyword,
        Ink::Comment => Tone::Comment,
        Ink::Operator => Tone::Op,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn tones(text: &str) -> Vec<(String, Tone)> {
        script(text)
            .into_iter()
            .flatten()
            .filter(|t| !t.text.trim().is_empty())
            .map(|t| (t.text.trim().to_string(), t.tone))
            .collect()
    }

    fn of(text: &str, tone: Tone) -> Vec<String> {
        let all = tones(text).into_iter().filter(|(_, t)| *t == tone);
        all.map(|(text, _)| text).collect()
    }

    #[test]
    fn a_command_line_colours_like_the_artifact() {
        use Tone::*;
        assert_eq!(
            tones(r#"grep -E "FAILED|panicked" 2>&1 | tee $LOG ; echo exit=$? # done"#),
            vec![
                ("grep".into(), Command),
                ("-E".into(), Flag),
                (r#""FAILED|panicked""#.into(), Str),
                ("2>&1".into(), Op),
                ("|".into(), Op),
                ("tee".into(), Command),
                ("$LOG".into(), Var),
                (";".into(), Op),
                ("echo".into(), Command),
                ("exit=$?".into(), Plain),
                ("# done".into(), Comment),
            ]
        );
    }

    #[test]
    fn keywords_and_substitutions_restart_the_command_word() {
        use Tone::*;
        assert_eq!(
            tones("for f in $(ls ${DIR}); do rm $f; done"),
            vec![
                ("for".into(), Keyword),
                ("f".into(), Command),
                ("in".into(), Keyword),
                ("$(".into(), Var),
                ("ls".into(), Command),
                ("${DIR}".into(), Var),
                (")".into(), Plain),
                (";".into(), Op),
                ("do".into(), Keyword),
                ("rm".into(), Command),
                ("$f".into(), Var),
                (";".into(), Op),
                ("done".into(), Keyword),
            ]
        );
    }

    #[test]
    fn what_runs_is_never_a_comment_or_a_string() {
        for cmd in [
            r#"echo "a | # b"; rm x"#,
            r#"echo 'a ; # b' && rm x"#,
            "echo \"a\n# b\"; rm x",
            r"echo a\ # b; rm x",
            r#"echo \" a; rm x"#,
            r#"echo "\" # "; rm x"#,
            r"echo $'it\'s # b'; rm x",
            r#"echo "$(echo "a # b"; rm x)""#,
            r#"echo "${a:-"b # c"}"; rm x"#,
            r#"echo "${a:-'}" # '}"; rm x"#,
            "echo ${a#b} ${#a} $#; rm x",
            "echo a#b `echo c # d`; rm x",
            "echo $((16#ff << 2))\nrm x",
            "((a << 2))\nrm x",
            "cat <<< a\nrm x",
            "cat <<A\n# b \" ' \nA\nrm x",
            "cat <<'A' > f\n$(b \" \nA\nrm x",
            "cat <<-A\n\t\"\n\tA\nrm x",
            "cat <<A <<\"B C\"\n'\nA\n\"\nB C\nrm x",
            "cat <<A\n$(rm x)\nA\n",
            "echo \"$(cat <<A\n # \"\nA\n)\"; rm x",
            "echo $(cat <<A\n\"\nA); rm x",
            "case a in a) echo b;; esac; rm x",
            "echo \"$(case a in a) echo \"b # c\";; esac)\"; rm x",
            "sleep 1& rm x",
            "echo a \\\n # b\nrm x",
        ] {
            let runs = of(cmd, Tone::Command);
            assert!(runs.contains(&"rm".to_string()), "{cmd}: {:?}", tones(cmd));
        }
    }

    #[test]
    fn a_comment_ends_with_its_line_and_starts_only_where_a_word_could() {
        assert_eq!(of("a # b \" c\nd", Tone::Comment), ["# b \" c"]);
        assert_eq!(of("a;#b", Tone::Comment), ["#b"]);
        assert_eq!(of("(a)#b", Tone::Comment), ["#b"]);
        for none in ["a#b", "a\\ #b", "$(a)#b", "\"a\"#b", "${a}#b", "\"a #b\""] {
            assert_eq!(of(none, Tone::Comment), [""; 0], "{none}");
        }
    }

    #[test]
    fn a_step_starts_at_an_operator_and_not_at_one_in_a_string() {
        let lines = |cmd| -> Vec<String> {
            let text = |l: Vec<Tok>| l.into_iter().map(|t| t.text).collect();
            steps(cmd).into_iter().map(text).collect()
        };
        assert_eq!(
            lines(r#"echo "a | # b" && c 2>&1 | d; e"#),
            [r#"echo "a | # b""#, "  && c 2>&1", "  | d; e"]
        );
        assert_eq!(lines("a &"), ["a &"]);
    }

    proptest! {
        #[test]
        fn the_text_comes_back_whole(parts in proptest::collection::vec(
            prop::sample::select(vec![
                "\"", "'", "`", "$(", "$((", "${", "}", "(", ")", "((", "))", "\\", "#", " ", "\n",
                "\t", "<<A", "<<-A", "<<'A'", "A", "\nA\n", ";", "|", "&", "<(", "$'", "case ", "esac",
                "in ", "é", "$x", "a=1",
            ]),
            0..40,
        )) {
            let cmd: String = parts.concat();
            let lines: Vec<String> = (script(&cmd).into_iter())
                .map(|l| l.into_iter().map(|t| t.text).collect())
                .collect();
            prop_assert_eq!(lines.join("\n"), &cmd[..]);
            let kept = |s: &str| s.replace([' ', '\n'], "");
            let steps: String = steps(&cmd).into_iter().flatten().map(|t| t.text).collect();
            prop_assert_eq!(kept(&steps), kept(&cmd));
        }
    }
}
