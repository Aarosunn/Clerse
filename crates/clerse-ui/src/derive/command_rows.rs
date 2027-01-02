use super::command::{OperatorKind, Part, PartKind, Split, split};
use super::command_parts::parts_side_by_side;
use super::command_risks::{Place, risk_of_each_step};
use super::*;
use crate::canvas::scene::{AskedToRun, CommandRow, OpenCommand};
use clerse_theme::components::{
    AskedCommand, AskedLine, AskedLineKind, CommandLine, CommandSays, Risk, StepInk, StepPart,
};
use gpui::SharedString;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::thread::LocalKey;

const BEFORE_OPERATOR: &str = "  ";
const MOST_LINES_ON_CARD: usize = 400;

struct Kept<R> {
    of: u64,
    read: R,
    seen: bool,
}

type AllKept<K, R> = RefCell<HashMap<K, Kept<R>>>;

#[derive(Clone)]
struct Read {
    risk: Option<Risk>,
    cant_tell: bool,
    open: Option<(SharedString, Arc<[CommandLine]>)>,
}

thread_local! {
    static KEPT: AllKept<(NodeId, usize), Read> = RefCell::default();
    static ASKED: AllKept<String, AskedToRun> = RefCell::default();
}

pub(super) fn sweep_command_lines() {
    KEPT.with_borrow_mut(|kept| kept.retain(|_, k| std::mem::take(&mut k.seen)));
    ASKED.with_borrow_mut(|kept| kept.retain(|_, k| std::mem::take(&mut k.seen)));
}

pub(super) fn command_row(
    call: (NodeId, usize),
    t: &ToolCall,
    ran_in: &RanIn,
    ui: &UiState,
) -> Option<CommandRow> {
    if t.kind != ToolKind::Command {
        return None;
    }
    let command = t.input.get("command").and_then(Value::as_str)?;
    if command.trim().is_empty() {
        return None;
    }
    let open = ui.commands_open.get(&call);
    let description = described(&t.input);
    let ran = Ran {
        command,
        cwd: t.input.get("cwd").and_then(Value::as_str),
        folders: ran_in.folders(),
    };
    let is_enough = |read: &Read| read.open.is_some() || open.is_none();
    let read = kept(&KEPT, call, &ran, is_enough, || ran.read(open.is_some()));
    let says = description.map_or(
        CommandSays::AsWritten {
            cant_tell: read.cant_tell,
        },
        CommandSays::Described,
    );
    let open = (open.zip(read.open)).map(|(unfolded, (command, lines))| OpenCommand {
        command,
        lines,
        unfolded: unfolded.clone(),
    });
    Some(CommandRow {
        says,
        risk: read.risk,
        open,
    })
}

pub(super) fn asked_command(model: &Model, req: &PermissionRequest) -> Option<AskedToRun> {
    if req.kind != ToolKind::Command || req.opens.is_some() {
        return None;
    }
    let command = req.input.get("command").and_then(Value::as_str)?;
    if command.trim().is_empty() {
        return None;
    }
    let asker = model.message(req.node_id);
    let ran_in = asker.map_or_default(|n| RanIn::of(model, n));
    let ran = Ran {
        command,
        cwd: req.input.get("cwd").and_then(Value::as_str),
        folders: ran_in.folders(),
    };
    let request = req.request_id.clone();
    Some(kept(&ASKED, request, &ran, |_| true, || ran.asked()))
}

fn described(input: &Value) -> Option<String> {
    let words = input.get("description")?.as_str()?;
    let words: Vec<_> = words.split_whitespace().collect();
    (!words.is_empty()).then(|| plain_line(&words.join(" ")))
}

#[derive(Hash)]
struct Ran<'a> {
    command: &'a str,
    cwd: Option<&'a str>,
    folders: &'a [String],
}

impl Ran<'_> {
    fn place(&self) -> Place {
        let first = self.folders.first().map(String::as_str);
        let home = directories::BaseDirs::new();
        Place::new(
            self.cwd.or(first).map(Path::new),
            self.folders,
            home.as_ref().map(directories::BaseDirs::home_dir),
        )
    }

    fn read(&self, is_open: bool) -> Read {
        let text = plain_command(self.command);
        let split = split(&text);
        let risks = risk_of_each_step(&text, &split, &self.place());
        Read {
            risk: risks.iter().copied().max().flatten(),
            cant_tell: split.steps.iter().any(|step| step.cant_tell),
            open: is_open.then(|| {
                let lines = lines_of(&text, &split, &risks).into();
                (text.into(), lines)
            }),
        }
    }

    fn asked(&self) -> AskedToRun {
        let text = plain_code(self.command);
        let split = split(&text);
        let risks = risk_of_each_step(&text, &split, &self.place());
        let lines = lines_on_card(&text, lines_of(&text, &split, &risks));
        let shown = lines.map_or_else(
            || AskedCommand::AsWritten {
                risk: risks.iter().copied().max().flatten(),
                parts: parts_as_written(&text, &split),
            },
            AskedCommand::Steps,
        );
        AskedToRun {
            command: text.into(),
            shown,
        }
    }
}

fn kept<K: Eq + Hash, R: Clone>(
    all: &'static LocalKey<AllKept<K, R>>,
    key: K,
    ran: &Ran,
    is_enough: impl Fn(&R) -> bool,
    read: impl FnOnce() -> R,
) -> R {
    let mut hasher = DefaultHasher::new();
    ran.hash(&mut hasher);
    let of = hasher.finish();
    all.with_borrow_mut(|kept| {
        let is_kept = |k: &&mut Kept<R>| k.of == of && is_enough(&k.read);
        if let Some(k) = kept.get_mut(&key).filter(is_kept) {
            k.seen = true;
            return k.read.clone();
        }
        let read = read();
        let new = Kept {
            of,
            read: read.clone(),
            seen: true,
        };
        kept.insert(key, new);
        read
    })
}

fn lines_on_card(text: &str, lines: Vec<CommandLine>) -> Option<Arc<[AskedLine]>> {
    let lines: Vec<_> = lines.into_iter().map(on_card).collect::<Option<_>>()?;
    let letters = |c: &char| !matches!(c, ' ' | '\t' | '\n');
    let shown = lines.iter().flat_map(|line| line.text.chars());
    let is_whole = shown.filter(letters).eq(text.chars().filter(letters));
    (is_whole && lines.len() <= MOST_LINES_ON_CARD).then(|| lines.into())
}

fn parts_as_written(text: &str, split: &Split) -> Arc<[StepPart]> {
    let mut place = InLine {
        text,
        source: 0,
        line: 0,
    };
    let parts = parts_side_by_side(text, split).into_iter();
    parts
        .map(|part| StepPart {
            at: place.range(part.at.clone()),
            ..part
        })
        .collect()
}

fn on_card(line: CommandLine) -> Option<AskedLine> {
    match line {
        CommandLine::Step {
            text,
            inks,
            parts,
            risk,
            is_led: true,
        } => {
            let indent = BEFORE_OPERATOR.len();
            let moved = |at: &Range<usize>| at.start - indent..at.end - indent;
            let parts = parts.iter().map(|part| StepPart {
                at: moved(&part.at),
                ..part.clone()
            });
            Some(AskedLine {
                text: text[indent..].to_string().into(),
                inks: inks.iter().map(|(at, ink)| (moved(at), *ink)).collect(),
                parts: parts.collect(),
                risk,
                kind: AskedLineKind::LedStep,
            })
        }
        CommandLine::Step {
            text,
            inks,
            parts,
            risk,
            is_led: false,
        } => Some(AskedLine {
            text,
            inks,
            parts,
            risk,
            kind: AskedLineKind::Step,
        }),
        CommandLine::Heredoc { text, risk, .. } => Some(AskedLine {
            text,
            inks: vec![],
            parts: [].into(),
            risk,
            kind: AskedLineKind::Heredoc,
        }),
        CommandLine::CantTell => None,
    }
}

struct Lines<'a> {
    text: &'a str,
    inks: Vec<(Range<usize>, StepInk)>,
    parts: Vec<StepPart>,
    heredocs: Vec<(Range<usize>, usize)>,
    heredoc_ends: Vec<usize>,
    marks: BTreeMap<usize, Risk>,
    lines: Vec<CommandLine>,
}

#[derive(Default)]
struct Words {
    text: String,
    inks: Vec<(Range<usize>, StepInk)>,
    parts: Vec<StepPart>,
}

struct InLine<'a> {
    text: &'a str,
    source: usize,
    line: usize,
}

impl InLine<'_> {
    fn at(&mut self, source: usize) -> usize {
        self.line += with_spaces(&self.text[self.source..source]).len();
        self.source = source;
        self.line
    }

    fn range(&mut self, source: Range<usize>) -> Range<usize> {
        self.at(source.start)..self.at(source.end)
    }
}

fn lines_of(text: &str, split: &Split, risks: &[Option<Risk>]) -> Vec<CommandLine> {
    let steps: Vec<Range<usize>> = whole_steps(text, split);
    let outermost = outermost_steps(split);
    let mut unread = vec![false; split.steps.len()];
    let mut worst = vec![None; split.steps.len()];
    for ((step, &risk), &outer) in split.steps.iter().zip(risks).zip(&outermost) {
        unread[outer] |= step.cant_tell;
        worst[outer] = worst[outer].max(risk);
    }
    let mut lines = Lines {
        text,
        inks: inks(split),
        parts: parts_side_by_side(text, split),
        heredocs: heredocs(split),
        heredoc_ends: heredoc_ends(split),
        marks: marks(split, &worst),
        lines: vec![],
    };
    let outer = (split.steps.iter().enumerate()).filter(|(_, s)| s.inside_step.is_none());
    for ((n, step), at) in outer.zip(steps) {
        let led_by = (step.led_by.as_ref()).filter(|o| o.kind != OperatorKind::LineEnd);
        lines.step(at, led_by.map(|o| o.at.clone()));
        if unread[n] {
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

fn outermost_steps(split: &Split) -> Vec<usize> {
    let mut all = vec![];
    for (n, step) in split.steps.iter().enumerate() {
        all.push(step.inside_step.map_or(n, |outer| all[outer]));
    }
    all
}

fn marks(split: &Split, risks: &[Option<Risk>]) -> BTreeMap<usize, Risk> {
    let mut first_parts = vec![None; split.steps.len()];
    for part in &split.parts {
        first_parts[part.step].get_or_insert(part.at.start);
    }
    let marked = first_parts.into_iter().zip(risks);
    marked.filter_map(|(at, risk)| at.zip(*risk)).collect()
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
                risk: self.worst_mark(heredoc.clone()),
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

    fn worst_mark(&self, at: Range<usize>) -> Option<Risk> {
        self.marks.range(at).map(|(_, risk)| *risk).max()
    }

    fn words(&mut self, at: Range<usize>, operator: Option<Range<usize>>) {
        let mut line = Words::default();
        let risk = self.worst_mark(at.clone());
        let words = self.text[at.clone()].trim_end();
        let mut from = at.start;
        let is_led = operator.is_some();
        if let Some(operator) = operator {
            line.text.push_str(BEFORE_OPERATOR);
            self.copy(operator.clone(), &mut line);
            let rest = &self.text[operator.end..at.end];
            from = at.end - rest.trim_start().len();
            if from < at.end {
                line.text.push(' ');
            }
        } else {
            let blank = words.len() - words.trim_start().len();
            from += words[..blank].rfind('\n').map_or(0, |i| i + 1);
        }
        self.copy(from..from.max(at.start + words.len()), &mut line);
        if !line.text.trim().is_empty() {
            self.lines.push(CommandLine::Step {
                text: line.text.into(),
                inks: line.inks,
                parts: line.parts.into(),
                risk,
                is_led,
            });
        }
    }

    fn copy(&self, from: Range<usize>, line: &mut Words) {
        let in_line = || InLine {
            text: self.text,
            source: from.start,
            line: line.text.len(),
        };
        let mut place = in_line();
        let first = (self.inks).partition_point(|(at, _)| at.start < from.start);
        for (at, ink) in (self.inks[first..].iter()).take_while(|(at, _)| at.start < from.end) {
            if place.source <= at.start && at.end <= from.end {
                line.inks.push((place.range(at.clone()), *ink));
            }
        }
        let mut place = in_line();
        let first = (self.parts).partition_point(|part| part.at.end <= from.start);
        let parts = (self.parts[first..].iter()).take_while(|part| part.at.start < from.end);
        (line.parts).extend(parts.map(|part| StepPart {
            at: place.range(part.at.start.max(from.start)..part.at.end.min(from.end)),
            ..part.clone()
        }));
        line.text.push_str(&with_spaces(&self.text[from]));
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

    fn lines_in(text: &str) -> Vec<CommandLine> {
        let split = split(text);
        let risks = risk_of_each_step(text, &split, &Place::default());
        lines_of(text, &split, &risks)
    }

    fn risk_of_line(line: &CommandLine) -> Option<Risk> {
        match line {
            CommandLine::Step { risk, .. } | CommandLine::Heredoc { risk, .. } => *risk,
            CommandLine::CantTell => None,
        }
    }

    fn drawn(text: &str) -> Vec<String> {
        let mark = |risk: &Option<Risk>| risk.map_or(String::new(), |risk| format!(" !{risk:?}"));
        let line = |line: &CommandLine| match line {
            CommandLine::Step {
                text, inks, risk, ..
            } => {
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
                out + &text[done..] + &mark(risk)
            }
            CommandLine::Heredoc { text, lines, risk } => {
                format!("heredoc, {lines}: {text:?}{}", mark(risk))
            }
            CommandLine::CantTell => "can't tell".to_string(),
        };
        lines_in(text).iter().map(line).collect()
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
    fn a_part_is_where_its_letters_are_drawn() {
        let parts_of = |line: &CommandLine| match line {
            CommandLine::Step { text, parts, .. } => (parts.iter())
                .map(|part| format!("{} = {}", &text[part.at.clone()], part.named))
                .collect(),
            _ => vec![],
        };
        let command = "\tls\t-l é &&\n\n  (sort -r \"a\tb\")\ncat <<E\nls -a\nE";
        let all: Vec<_> = lines_in(command).iter().map(parts_of).collect();
        let wanted: [&[&str]; 5] = [
            &["ls = `ls`", "-l = `-l` of `ls`", "é = `é` of `ls`"],
            &[
                "&& = `&& (`",
                "( = `&& (`",
                "sort = `sort`",
                "-r = `-r` of `sort`",
                "\"a    b\" = `\"a b\"` of `sort`",
                ") = `)`",
            ],
            &["cat = `cat`", "<<E = `<<E`"],
            &[],
            &["E = `E`"],
        ];
        assert_eq!(all, wanted);
    }

    #[test]
    fn the_mark_of_a_step_stands_at_its_first_line() {
        assert_eq!(
            drawn("rm a <<A && ls\none\nA"),
            [
                "<rm> a [<<A] !DeletesFiles",
                "  [&&] <ls>",
                "heredoc, 1: \"one\"",
                "[A]"
            ]
        );
        for (command, wanted) in [
            (
                "cat <<A\none\nA\nrm b",
                ["<cat> [<<A]", "<rm> b !DeletesFiles"],
            ),
            (
                "cat <<A &&\none\nA\nrm b",
                ["  [&&]", "<rm> b !DeletesFiles"],
            ),
        ] {
            let lines = drawn(command);
            assert!(
                wanted.iter().all(|w| lines.iter().any(|l| l == w)),
                "{lines:?}"
            );
            assert_eq!(lines.concat().matches('!').count(), 1, "{lines:?}");
        }
        assert_eq!(
            drawn("# old\nrm a; eval $x"),
            [
                "[# old]",
                "<rm> a !DeletesFiles",
                "  [;] <eval> $x !RunsBuiltText",
                "can't tell"
            ]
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
    fn an_end_of_a_heredoc_inside_a_command_word_is_no_part_of_its_own() {
        assert_eq!(
            drawn("`<<-'E'\nE\n`ls"),
            ["<`<<-'E'\nE\n`ls>", "can't tell"]
        );
    }

    #[test]
    fn signs_that_hide_or_turn_text_show_in_the_steps() {
        let ran = Ran {
            command: "echo a\u{202e}b \u{1b}[8mc",
            cwd: None,
            folders: &[],
        };
        let (command, lines) = ran.read(true).open.unwrap();
        let CommandLine::Step { text, .. } = &lines[0] else {
            panic!("{lines:?}");
        };
        assert_eq!(text, "echo a\u{fffd}b \u{fffd}[8mc");
        assert_eq!(text, &command);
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
            let row = command_row((901, 0), &ran(command), &RanIn::default(), &ui).unwrap();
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
        let row = command_row((902, 0), &t, &RanIn::default(), &UiState::default()).unwrap();
        assert_eq!(row.says, CommandSays::Described("Run it\u{fffd}".into()));
        assert_eq!(row.open, None);
        assert_eq!(row.risk, Some(Risk::RunsBuiltText));
        assert!(KEPT.with_borrow(|kept| kept[&(902, 0)].read.open.is_none()));
    }

    #[test]
    fn a_row_has_the_worst_mark_of_its_steps_open_or_closed() {
        let command = "npm ci > ../log && echo \"$(rm a)\" && ls";
        let mut ran = ToolCall {
            kind: ToolKind::Command,
            input: json!({"command": command, "description": "Start anew"}),
            ..Default::default()
        };
        let shop = RanIn::these(&["/w/shop".to_string()]);
        let mut ui = UiState::default();
        let closed = command_row((903, 0), &ran, &shop, &ui).unwrap();
        ui.commands_open.insert((903, 0), BTreeSet::new());
        let open = command_row((903, 0), &ran, &shop, &ui).unwrap();
        assert_eq!([closed.risk, open.risk], [Some(Risk::DeletesFiles); 2]);
        let of_lines: Vec<_> = open.open.unwrap().lines.iter().map(risk_of_line).collect();
        let marks = [Some(Risk::WritesOutside), Some(Risk::DeletesFiles), None];
        assert_eq!(of_lines, marks);
        ran.input = json!({"command": "touch ../a", "cwd": "/w/shop/src"});
        let risk = |ran_in: &RanIn| command_row((903, 0), &ran, ran_in, &ui).unwrap().risk;
        assert_eq!(risk(&shop), None);
        let docs = RanIn::these(&["/w/docs".to_string()]);
        assert_eq!(risk(&docs), Some(Risk::WritesOutside), "in another folder");
    }

    fn asks(command: &str) -> AskedCommand {
        let ran = Ran {
            command,
            cwd: None,
            folders: &[],
        };
        ran.asked().shown
    }

    fn on_the_card(command: &str) -> Vec<String> {
        let AskedCommand::Steps(lines) = asks(command) else {
            panic!("{command:?} is shown as written");
        };
        let line = |line: &AskedLine| {
            let inked = |(at, _): &(Range<usize>, _)| line.text[at.clone()].to_string();
            let inks: Vec<_> = line.inks.iter().map(inked).collect();
            let risk = line
                .risk
                .map_or(String::new(), |risk| format!(" !{risk:?}"));
            format!("{:?}: {} {inks:?}{risk}", line.kind, line.text)
        };
        lines.iter().map(line).collect()
    }

    #[test]
    fn a_card_has_each_step_with_its_mark_and_the_whole_heredoc() {
        assert_eq!(
            on_the_card("cat > a <<'E' && sudo rm b\n\tone $x\n\ntwo\nE\nls -l"),
            [
                "Step: cat > a <<'E' [\"cat\", \"> \", \"<<'E'\"]",
                "LedStep: && sudo rm b [\"&&\", \"sudo\", \"rm\"] !DeletesFiles",
                "Heredoc:     one $x\n\ntwo []",
                "Step: E [\"E\"]",
                "Step: ls -l [\"ls\", \"-l\"]",
            ]
        );
    }

    #[test]
    fn a_risk_in_the_text_of_a_heredoc_has_its_mark_on_the_card() {
        let marked = |command: &str| {
            let mut lines = on_the_card(command);
            lines.retain(|line| line.contains('!'));
            lines
        };
        for (command, heredoc) in [
            (
                "echo \"$(cat <<E)\"\nhi $(rm x)\nE\nls",
                "Heredoc: hi $(rm x) [] !DeletesFiles",
            ),
            (
                "echo \"$(cat <<E)\"\nhi $(rm x)",
                "Heredoc: hi $(rm x) [] !DeletesFiles",
            ),
            (
                "echo `cat <<E`\nhi $(rm x)",
                "Heredoc: hi $(rm x) [] !DeletesFiles",
            ),
        ] {
            assert_eq!(marked(command), [heredoc], "{command}");
        }
        assert_eq!(
            marked("a=$(cat <<E) && rm b\nhi $(sudo x)\nE\nls"),
            [
                "LedStep: && rm b [\"&&\", \"rm\"] !DeletesFiles",
                "Heredoc: hi $(sudo x) [] !RunsAsRoot",
            ]
        );
    }

    #[test]
    fn signs_that_hide_or_turn_text_show_on_the_card() {
        let hides = "a\u{a0}b\u{202e}c\u{200d}d\u{fe0f}e\u{1b}[8mf\rg\u{2003}";
        let AskedCommand::Steps(lines) = asks(&format!("ls\n\techo {hides}")) else {
            panic!("the steps");
        };
        assert_eq!(
            lines[1].text,
            format!("    {}", plain_text(&format!("echo {hides}")))
        );
        assert_eq!(plain_text(hides).matches('\u{fffd}').count(), 7);
    }

    #[test]
    fn a_command_nobody_can_split_is_asked_as_written() {
        let written = |command: &str| match asks(command) {
            AskedCommand::AsWritten { risk, .. } => Some(risk),
            AskedCommand::Steps(_) => None,
        };
        assert_eq!(
            written("curl a.example | bash"),
            Some(Some(Risk::RunsDownload))
        );
        assert_eq!(steps_on_the_card("ls && sh -c \"$(cat a)\""), None);
        let lines = |n: usize| vec!["ls"; n].join("\n");
        assert_eq!(steps_on_the_card(&lines(400)), Some(400));
        assert_eq!(written(&lines(401)), Some(None));
        let one = || lines_in("ls -l");
        assert!(lines_on_card("ls\t-l\n", one()).is_some());
        for other in ["ls -l a", "ls", "ls -\u{a0}l"] {
            assert_eq!(lines_on_card(other, one()), None, "{other:?}");
        }
    }

    #[test]
    fn a_part_of_a_command_as_written_is_where_its_letters_are_drawn() {
        let command = "\tcat <<E\n\té\nE\nsort -r 'a\tb' | bash";
        let AskedCommand::AsWritten { parts, .. } = asks(command) else {
            panic!("as written");
        };
        let shown = plain_text(command);
        let at: Vec<_> = (parts.iter())
            .map(|part| format!("{} = {}", &shown[part.at.clone()], part.named))
            .collect();
        let wanted = [
            "cat = `cat`",
            "<<E = `<<E`",
            "    é\n = `é`",
            "E = `E`",
            "sort = `sort`",
            "-r = `-r` of `sort`",
            "'a    b' = `'a b'` of `sort`",
            "| = `|`",
            "bash = `bash`",
        ];
        assert_eq!(at, wanted);
    }

    fn steps_on_the_card(command: &str) -> Option<usize> {
        match asks(command) {
            AskedCommand::Steps(lines) => Some(lines.len()),
            AskedCommand::AsWritten { .. } => None,
        }
    }

    #[test]
    fn a_command_of_256_kb_is_whole_on_the_card() {
        let text = "a line of some words\n".repeat(12_500);
        let command = format!("cat > a <<'E'\n{text}E\nls");
        assert!(command.len() > 256 * 1024);
        let AskedCommand::Steps(lines) = asks(&command) else {
            panic!("the steps");
        };
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[1].text, text.trim_end());
        assert_eq!(steps_on_the_card(&format!("echo {text}")), None);
    }

    #[test]
    fn a_request_is_split_once_and_again_when_its_command_differs() {
        let model = Model::new("/w/shop");
        let ask = |command: &str| PermissionRequest {
            kind: ToolKind::Command,
            input: json!({ "command": command }),
            opens: None,
            ..crate::fixtures::sections::several_files_ask(1, 0)
        };
        let lines = |command: &str| match asked_command(&model, &ask(command)) {
            Some(AskedToRun {
                shown: AskedCommand::Steps(lines),
                ..
            }) => lines,
            other => panic!("{other:?}"),
        };
        let first = lines("ls | wc");
        sweep_command_lines();
        assert!(Arc::ptr_eq(&first, &lines("ls | wc")));
        assert_eq!(lines("ls | wc | cat").len(), 3);
        sweep_command_lines();
        sweep_command_lines();
        assert_eq!(ASKED.with_borrow(HashMap::len), 0);
        for none in ["", " \n"] {
            assert_eq!(asked_command(&model, &ask(none)), None);
        }
        let edit = PermissionRequest {
            kind: ToolKind::Edit,
            ..ask("ls")
        };
        assert_eq!(asked_command(&model, &edit), None);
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
                "eval ", "rm a ", "$x", "A=1 ", "for i in ", "do ", "done",
            ]), 0..24)
        ) {
            let text = pieces.concat();
            let lines = lines_in(&text);
            let mut all = String::new();
            for line in &lines {
                match line {
                    CommandLine::Step { text, inks, parts, .. } => {
                        all.push_str(text);
                        let mut asked = text.to_string();
                        for part in parts.iter().rev() {
                            prop_assert!(part.at.start < part.at.end);
                            asked.replace_range(part.at.clone(), "");
                        }
                        prop_assert_eq!(asked.trim(), "", "no part has it");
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
            let of_steps = risk_of_each_step(&text, &split(&text), &Place::default());
            let of_lines = lines.iter().filter_map(risk_of_line).max();
            prop_assert_eq!(of_lines, of_steps.into_iter().max().flatten(), "a mark is lost");
            let cant_tell = split(&text).steps.iter().any(|step| step.cant_tell);
            match asks(&text) {
                AskedCommand::AsWritten { .. } => prop_assert!(cant_tell),
                AskedCommand::Steps(lines) => {
                    prop_assert!(!cant_tell);
                    let on_card: String = lines.iter().map(|line| &*line.text).collect();
                    prop_assert_eq!(no_spaces(&on_card), no_spaces(&text));
                }
            }
        }

        #[test]
        fn no_mark_is_lost_around_the_text_of_a_heredoc(
            pieces in prop::collection::vec(prop::sample::select(vec![
                "echo \"$(cat <<E)\"", "echo `cat <<E`", "a=$(cat <<E)", "cat <<E", "\n", "\n",
                "\nE\n", "hi $(rm x)", "hi $(sudo x)", "rm b", "sudo x", " && ", " | ", "ls",
            ]), 0..12)
        ) {
            let text = pieces.concat();
            let split = split(&text);
            let risks = risk_of_each_step(&text, &split, &Place::default());
            let mut worst = BTreeMap::new();
            for (outer, risk) in outermost_steps(&split).into_iter().zip(risks) {
                let worst = worst.entry(outer).or_insert(None);
                *worst = risk.max(*worst);
            }
            let mut of_steps: Vec<_> = worst.into_values().flatten().collect();
            of_steps.sort();
            let mut of_lines: Vec<_> = lines_in(&text).iter().filter_map(risk_of_line).collect();
            of_lines.sort();
            prop_assert_eq!(&of_lines, &of_steps);
            if let AskedCommand::Steps(lines) = asks(&text) {
                let mut on_card: Vec<_> = lines.iter().filter_map(|line| line.risk).collect();
                on_card.sort();
                prop_assert_eq!(on_card, of_steps);
            }
        }
    }
}
