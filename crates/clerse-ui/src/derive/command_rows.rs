use super::command::{OperatorKind, Part, PartKind, Split, split};
use super::*;
use crate::canvas::scene::{CommandRow, OpenCommand};
use clerse_theme::components::{CommandLine, CommandSays, StepInk};
use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

struct Kept {
    of: u64,
    lines: Arc<[CommandLine]>,
    seen: bool,
}

thread_local! {
    static KEPT: RefCell<HashMap<(NodeId, usize), Kept>> = RefCell::default();
}

pub(super) fn sweep_command_lines() {
    KEPT.with_borrow_mut(|kept| kept.retain(|_, k| std::mem::take(&mut k.seen)));
}

pub(super) fn command_row(
    id: NodeId,
    index: usize,
    t: &ToolCall,
    ui: &UiState,
) -> Option<CommandRow> {
    if t.kind != ToolKind::Command {
        return None;
    }
    let command = t.input.get("command").and_then(Value::as_str)?;
    if command.trim().is_empty() {
        return None;
    }
    let open = ui.commands_open.get(&(id, index));
    let description = described(&t.input);
    let lines = (open.is_some() || description.is_none()).then(|| kept_lines(id, index, command));
    let says = description.map_or_else(
        || CommandSays::AsWritten {
            cant_tell: (lines.iter()).any(|lines| lines.contains(&CommandLine::CantTell)),
        },
        CommandSays::Described,
    );
    let open = open.zip(lines).map(|(unfolded, lines)| OpenCommand {
        lines,
        unfolded: unfolded.clone(),
    });
    Some(CommandRow { says, open })
}

fn described(input: &Value) -> Option<String> {
    let words = input.get("description")?.as_str()?;
    let words: Vec<_> = words.split_whitespace().collect();
    (!words.is_empty()).then(|| plain_line(&words.join(" ")))
}

fn kept_lines(id: NodeId, index: usize, command: &str) -> Arc<[CommandLine]> {
    let mut hasher = DefaultHasher::new();
    command.hash(&mut hasher);
    let of = hasher.finish();
    KEPT.with_borrow_mut(|kept| {
        if let Some(k) = kept.get_mut(&(id, index)).filter(|k| k.of == of) {
            k.seen = true;
            return k.lines.clone();
        }
        let lines: Arc<[CommandLine]> = lines_of(&plain_command(command)).into();
        let new = Kept {
            of,
            lines: lines.clone(),
            seen: true,
        };
        kept.insert((id, index), new);
        lines
    })
}

struct Lines<'a> {
    text: &'a str,
    inks: Vec<(Range<usize>, StepInk)>,
    heredocs: Vec<(Range<usize>, usize)>,
    heredoc_ends: Vec<usize>,
    lines: Vec<CommandLine>,
}

fn lines_of(text: &str) -> Vec<CommandLine> {
    let split = split(text);
    let steps: Vec<Range<usize>> = whole_steps(text, &split);
    let unread = unread_steps(&split);
    let mut lines = Lines {
        text,
        inks: inks(&split),
        heredocs: heredocs(&split),
        heredoc_ends: heredoc_ends(&split),
        lines: vec![],
    };
    let outer = (split.steps.iter().enumerate()).filter(|(_, s)| s.inside_step.is_none());
    for ((n, step), at) in outer.zip(steps) {
        let led_by = (step.led_by.as_ref()).filter(|o| o.kind != OperatorKind::LineEnd);
        lines.step(at, led_by.map(|o| o.at.clone()));
        if unread.contains(&n) {
            lines.lines.push(CommandLine::CantTell);
        }
    }
    if split.steps.is_empty() {
        lines.words(0..text.len(), None);
    }
    lines.lines
}

fn whole_steps(text: &str, split: &Split) -> Vec<Range<usize>> {
    let first_part = |n| split.parts.iter().find(|p| p.step == n).map(|p| p.at.start);
    let outer = (split.steps.iter().enumerate()).filter(|(_, s)| s.inside_step.is_none());
    let mut starts: Vec<usize> = outer
        .map(|(n, s)| {
            s.led_by
                .as_ref()
                .map(|o| o.at.start)
                .or_else(|| first_part(n))
        })
        .map(|at| at.unwrap_or(text.len()))
        .collect();
    if let Some(first) = starts.first_mut() {
        *first = 0;
    }
    let ends = starts.iter().skip(1).copied().chain([text.len()]);
    (starts.iter().zip(ends))
        .map(|(from, to)| *from..to)
        .collect()
}

fn unread_steps(split: &Split) -> BTreeSet<usize> {
    let outermost = |mut n: usize| {
        while let Some(outer) = split.steps[n].inside_step {
            n = outer;
        }
        n
    };
    (split.steps.iter().enumerate())
        .filter(|(_, s)| s.cant_tell)
        .map(|(n, _)| outermost(n))
        .collect()
}

fn heredocs(split: &Split) -> Vec<(Range<usize>, usize)> {
    let heredoc = |p: &Part| match p.kind {
        PartKind::Heredoc { lines } => Some((p.at.clone(), lines)),
        _ => None,
    };
    let mut all: Vec<_> = split.parts.iter().filter_map(heredoc).collect();
    all.sort_by_key(|(at, _)| at.start);
    all
}

fn heredoc_ends(split: &Split) -> Vec<usize> {
    let ends = (split.parts.iter()).filter(|p| p.kind == PartKind::HeredocEnd);
    let mut all: Vec<_> = ends.map(|p| p.at.end).collect();
    all.sort_unstable();
    all
}

fn inks(split: &Split) -> Vec<(Range<usize>, StepInk)> {
    let of_part = |p: &Part| {
        let is_outer = split.steps[p.step].inside_step.is_none();
        match &p.kind {
            PartKind::HeredocEnd => Some((p.at.clone(), StepInk::Quiet)),
            PartKind::Command if is_outer => Some((p.at.clone(), StepInk::Name)),
            PartKind::Flag | PartKind::Comment if is_outer => Some((p.at.clone(), StepInk::Quiet)),
            PartKind::Redirection { file } if is_outer => {
                let end = file.as_ref().map_or(p.at.end, |file| file.start);
                Some((p.at.start..end, StepInk::Quiet))
            }
            _ => None,
        }
    };
    let operators = (split.steps.iter())
        .filter(|s| s.inside_step.is_none())
        .filter_map(|s| Some((s.led_by.as_ref()?.at.clone(), StepInk::Quiet)));
    let mut all: Vec<_> = (split.parts.iter().filter_map(of_part))
        .chain(operators)
        .collect();
    all.sort_by_key(|(at, _)| at.start);
    all
}

impl Lines<'_> {
    fn step(&mut self, at: Range<usize>, operator: Option<Range<usize>>) {
        let mut from = operator.as_ref().map_or(at.start, |o| o.start);
        self.words(at.start..from, None);
        let mut lead = operator;
        let first = (self.heredocs).partition_point(|(h, _)| h.start < at.start);
        let inside = self.heredocs[first..]
            .iter()
            .take_while(|(h, _)| h.start < at.end);
        let inside: Vec<_> = inside.cloned().collect();
        for (heredoc, lines) in inside {
            if heredoc.start < from {
                continue;
            }
            self.words(from..heredoc.start, lead.take());
            let text = self.text[heredoc.clone()].trim_end_matches('\n');
            self.lines.push(CommandLine::Heredoc {
                text: with_spaces(text).into(),
                lines,
            });
            from = heredoc.end;
            let next = self.heredoc_ends.partition_point(|end| *end < from);
            if let Some(&end) = self.heredoc_ends.get(next).filter(|end| **end <= at.end) {
                self.words(from..end, None);
                from = end;
            }
        }
        self.words(from..at.end, lead);
    }

    fn words(&mut self, at: Range<usize>, operator: Option<Range<usize>>) {
        let mut line = String::new();
        let mut inks = vec![];
        let mut from = at.start;
        if let Some(operator) = operator {
            line.push_str("  ");
            let start = line.len();
            line.push_str(&self.text[operator.clone()]);
            inks.push((start..line.len(), StepInk::Quiet));
            let rest = &self.text[operator.end..at.end];
            from = at.end - rest.trim_start().len();
            if from < at.end {
                line.push(' ');
            }
        } else {
            let words = &self.text[at.clone()];
            let blank = words.len() - words.trim_start().len();
            from += words[..blank].rfind('\n').map_or(0, |i| i + 1);
        }
        let to = from + self.text[from..at.end].trim_end().len();
        let mut done = from;
        let first = self.inks.partition_point(|(at, _)| at.start < from);
        for (ink_at, ink) in self.inks[first..]
            .iter()
            .take_while(|(at, _)| at.start < to)
        {
            if ink_at.start < done || ink_at.end > to {
                continue;
            }
            line.push_str(&with_spaces(&self.text[done..ink_at.start]));
            let start = line.len();
            line.push_str(&with_spaces(&self.text[ink_at.clone()]));
            inks.push((start..line.len(), *ink));
            done = ink_at.end;
        }
        line.push_str(&with_spaces(&self.text[done..to]));
        if !line.trim().is_empty() {
            self.lines.push(CommandLine::Step {
                text: line.into(),
                inks,
            });
        }
    }
}

fn with_spaces(text: &str) -> String {
    text.replace('\t', "    ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn drawn(text: &str) -> Vec<String> {
        let line = |line: &CommandLine| match line {
            CommandLine::Step { text, inks } => {
                let mut out = String::new();
                let mut done = 0;
                for (at, ink) in inks {
                    let (open, close) = match ink {
                        StepInk::Name => ('<', '>'),
                        StepInk::Quiet => ('[', ']'),
                    };
                    out.push_str(&text[done..at.start]);
                    out.push(open);
                    out.push_str(&text[at.clone()]);
                    out.push(close);
                    done = at.end;
                }
                out + &text[done..]
            }
            CommandLine::Heredoc { text, lines } => format!("heredoc, {lines}: {text:?}"),
            CommandLine::CantTell => "can't tell".to_string(),
        };
        lines_of(text).iter().map(line).collect()
    }

    #[test]
    fn the_commands_of_the_drawing_are_split_as_it_draws_them() {
        assert_eq!(
            drawn("npm test -- --run src/login"),
            ["<npm> test [--] [--run] src/login"]
        );
        assert_eq!(
            drawn("cd site && npm run build 2>&1 | tail -n 20 && du -h dist/* | sort -rh"),
            [
                "<cd> site",
                "  [&&] <npm> run build [2>&1]",
                "  [|] <tail> [-n] 20",
                "  [&&] <du> [-h] dist/*",
                "  [|] <sort> [-rh]",
            ]
        );
        assert_eq!(
            drawn("cat > src/limits.json <<'EOF'\n{\n\t\"perDay\": 50\n}\nEOF\nnpm run check"),
            [
                "<cat> [> ]src/limits.json [<<'EOF']",
                "heredoc, 3: \"{\\n    \\\"perDay\\\": 50\\n}\"",
                "[EOF]",
                "<npm> run check",
            ]
        );
        assert_eq!(
            drawn("sh -c \"$(cat scripts/setup.txt)\""),
            ["<sh> [-c] \"$(cat scripts/setup.txt)\"", "can't tell"]
        );
    }

    #[test]
    fn a_heredoc_inside_a_quoted_word_is_folded_too() {
        assert_eq!(
            drawn("git commit -m \"$(cat <<'EOF'\nfix: a\n\nWhy.\nEOF\n)\" && git push"),
            [
                "<git> commit [-m] \"$(cat <<'EOF'",
                "heredoc, 3: \"fix: a\\n\\nWhy.\"",
                "[EOF]",
                ")\"",
                "  [&&] <git> push",
            ]
        );
        assert_eq!(
            drawn("cat <<A | wc -l\none\nA"),
            [
                "<cat> [<<A]",
                "  [|] <wc> [-l]",
                "heredoc, 1: \"one\"",
                "[A]"
            ]
        );
    }

    #[test]
    fn lines_keep_the_indent_they_were_written_with() {
        assert_eq!(
            drawn("\n\n  make all &&\n    make test\n\n\techo 'a\nb'\n"),
            ["  <make> all", "  [&&] <make> test", "    <echo> 'a\nb'"]
        );
        assert_eq!(drawn("&&"), ["&&"]);
    }

    #[test]
    fn signs_that_hide_or_turn_text_show_in_the_steps() {
        let lines = kept_lines(900, 0, "echo a\u{202e}b \u{1b}[8mc");
        let CommandLine::Step { text, .. } = &lines[0] else {
            panic!("{lines:?}");
        };
        assert_eq!(text, "echo a\u{fffd}b \u{fffd}[8mc");
    }

    #[test]
    fn a_command_is_split_once_and_dropped_when_no_longer_shown() {
        let ran = |command: &str| ToolCall {
            kind: ToolKind::Command,
            input: json!({ "command": command }),
            ..Default::default()
        };
        let mut ui = UiState::default();
        ui.commands_open.insert((901, 0), BTreeSet::new());
        let lines = |command| {
            let row = command_row(901, 0, &ran(command), &ui).unwrap();
            row.open.unwrap().lines
        };
        let first = lines("ls | wc");
        sweep_command_lines();
        assert!(Arc::ptr_eq(&first, &lines("ls | wc")));
        assert_eq!(lines("ls | wc -l").len(), 2);
        assert_ne!(first, lines("ls | wc -l"));
        sweep_command_lines();
        sweep_command_lines();
        assert_eq!(KEPT.with_borrow(HashMap::len), 0);
    }

    #[test]
    fn a_closed_row_with_a_description_is_not_split() {
        let t = ToolCall {
            kind: ToolKind::Command,
            input: json!({"command": "eval $x", "description": " Run\n it\u{202e} "}),
            ..Default::default()
        };
        let row = command_row(902, 0, &t, &UiState::default()).unwrap();
        assert_eq!(row.says, CommandSays::Described("Run it\u{fffd}".into()));
        assert_eq!(row.open, None);
        assert!(!KEPT.with_borrow(|kept| kept.contains_key(&(902, 0))));
    }

    fn no_spaces(text: &str) -> String {
        text.split_whitespace().collect()
    }

    proptest! {
        #[test]
        fn the_lines_hold_all_of_the_command(
            pieces in prop::collection::vec(prop::sample::select(vec![
                "ls", " ", " ", "\n", "\t", "&&", "||", "|", ";", "&", "(", ")", "{ ", " }",
                "$(", "`", "\"", "'", "\\", "<<E\n", "\nE\n", "<<-'E'", "> f", "2>&1", "-x",
                "é", "日本", "# c", "if ", "then ", "fi", "case x in ", "a) ", ";;", "esac",
                "eval ", "$x", "A=1 ", "for i in ", "do ", "done",
            ]), 0..24)
        ) {
            let text = pieces.concat();
            let lines = lines_of(&text);
            let mut all = String::new();
            for line in &lines {
                match line {
                    CommandLine::Step { text, inks } => {
                        all.push_str(text);
                        let mut done = 0;
                        for (at, _) in inks {
                            prop_assert!(done <= at.start && at.start < at.end);
                            prop_assert!(text.get(at.clone()).is_some());
                            done = at.end;
                        }
                    }
                    CommandLine::Heredoc { text, .. } => all.push_str(text),
                    CommandLine::CantTell => {}
                }
            }
            prop_assert_eq!(no_spaces(&all), no_spaces(&text));
        }
    }
}
