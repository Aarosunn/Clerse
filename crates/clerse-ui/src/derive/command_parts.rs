use super::command::{Part, Split};
use super::command_words::about_each;
use super::short;
use clerse_theme::components::StepPart;
use std::cmp::Reverse;

const NAME_MAX: usize = 60;

pub(super) fn parts_side_by_side(text: &str, split: &Split) -> Vec<StepPart> {
    let mut inner_last: Vec<_> = split.parts.iter().zip(about_each(text, split)).collect();
    inner_last.sort_by_key(|(part, _)| (part.at.start, Reverse(part.at.end)));
    let mut row = Row {
        text,
        parts: &split.parts,
        done: 0,
        open: vec![],
        all: vec![],
    };
    for (part, says) in &inner_last {
        row.close_before(part.at.start);
        row.fill(part.at.start);
        row.open.push((part, says.as_deref()));
    }
    row.close_before(text.len());
    row.fill(text.len());
    row.all
}

struct Row<'a> {
    text: &'a str,
    parts: &'a [Part],
    done: usize,
    open: Vec<(&'a Part, Option<&'a str>)>,
    all: Vec<StepPart>,
}

impl Row<'_> {
    fn close_before(&mut self, start: usize) {
        while let Some((part, _)) = self.open.last()
            && part.at.end <= start
        {
            self.fill(part.at.end);
            self.open.pop();
        }
    }

    fn fill(&mut self, end: usize) {
        if end <= self.done {
            return;
        }
        let between = &self.text[self.done..end];
        let from = std::mem::replace(&mut self.done, end);
        let part = match self.open.last() {
            Some((part, says)) => StepPart {
                at: from..end,
                named: self.named(part).into(),
                says: says.map(|says| says.to_string().into()),
            },
            None if between.trim().is_empty() => return,
            None => {
                let start = from + between.len() - between.trim_start().len();
                StepPart {
                    at: start..start + between.trim().len(),
                    named: in_ticks(between).into(),
                    says: None,
                }
            }
        };
        self.all.push(part);
    }

    fn named(&self, part: &Part) -> String {
        let name = in_ticks(&self.text[part.at.clone()]);
        match part.of_command {
            Some(command) => {
                let command = in_ticks(&self.text[self.parts[command].at.clone()]);
                format!("{name} of {command}")
            }
            None => name,
        }
    }
}

fn in_ticks(words: &str) -> String {
    let words = short(words, NAME_MAX);
    let ticks = "`".repeat(longest_ticks(&words) + 1);
    match words.starts_with('`') || words.ends_with('`') {
        true => format!("{ticks} {words} {ticks}"),
        false => format!("{ticks}{words}{ticks}"),
    }
}

fn longest_ticks(text: &str) -> usize {
    let runs = text.split(|c| c != '`').map(str::len);
    runs.max().unwrap_or(0)
}

pub(crate) struct Question {
    pub text: String,
    pub asks_until: usize,
}

pub(crate) fn question_about(named: &str, command: &str) -> Question {
    let asks = format!("What does {named} do in this command?");
    let fence = "`".repeat((longest_ticks(command) + 1).max(3));
    let command = command.trim_matches('\n');
    Question {
        text: format!("{asks}\n\n{fence}\n{command}\n{fence}"),
        asks_until: asks.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::command::split;
    use super::*;

    fn told(text: &str) -> Vec<(&str, String, bool)> {
        let all = parts_side_by_side(text, &split(text));
        all.iter()
            .map(|p| (&text[p.at.clone()], p.named.to_string(), p.says.is_some()))
            .collect()
    }

    fn check(text: &str, wanted: &[(&str, &str, bool)]) {
        let told = told(text);
        let told: Vec<_> = told
            .iter()
            .map(|(at, name, says)| (*at, &**name, *says))
            .collect();
        assert_eq!(told, wanted, "{text}");
    }

    #[test]
    fn each_sign_of_a_command_belongs_to_one_part_that_names_its_command() {
        check(
            "ls -la x | sort -zrh 2>&1",
            &[
                ("ls", "`ls`", true),
                ("-la", "`-la` of `ls`", true),
                ("x", "`x` of `ls`", false),
                ("|", "`|`", false),
                ("sort", "`sort`", true),
                ("-zrh", "`-zrh` of `sort`", true),
                ("2>&1", "`2>&1`", false),
            ],
        );
        check("", &[]);
        check(" \n", &[]);
        check("é", &[("é", "`é`", false)]);
    }

    #[test]
    fn a_part_inside_another_one_is_asked_about_alone() {
        check(
            "echo \"a $(ls -l) é\"",
            &[
                ("echo", "`echo`", true),
                ("\"a $(", "`\"a $(ls -l) é\"` of `echo`", false),
                ("ls", "`ls`", true),
                (" ", "`\"a $(ls -l) é\"` of `echo`", false),
                ("-l", "`-l` of `ls`", true),
                (") é\"", "`\"a $(ls -l) é\"` of `echo`", false),
            ],
        );
    }

    #[test]
    fn a_question_holds_the_part_and_the_whole_command() {
        let of = |named: &str, command: &str| {
            let question = question_about(named, command);
            (question.text, question.asks_until)
        };
        let asks = "What does `-n` of `tail` do in this command?";
        assert_eq!(
            of("`-n` of `tail`", "ls &&\n  tail -n 2\n"),
            (
                format!("{asks}\n\n```\nls &&\n  tail -n 2\n```"),
                asks.len()
            )
        );
        assert_eq!(in_ticks("`date`"), "`` `date` ``");
        assert_eq!(
            question_about("x", "echo '```'").text,
            "What does x do in this command?\n\n````\necho '```'\n````"
        );
    }

    #[test]
    fn a_long_part_is_named_by_its_beginning() {
        let words = format!("'one\ntwo {}'", "word ".repeat(40));
        let name = in_ticks(&words);
        assert!(name.starts_with("`'one two word"), "{name}");
        assert!(name.ends_with("…`") && name.chars().count() <= NAME_MAX + 2);
    }
}
