use std::rc::Rc;

use clerse_theme::{
    components::{self as ui, ComposerHit, DotState, FullComposer, KeepsPress},
    tokens::*,
};
use gpui::{AnyElement, App, IntoElement, MouseButton, SharedString, Window, div, prelude::*};

use super::live::TurnTime;
use super::slash::{SuggestBody, SuggestView};
use crate::app::ui_state::{ComposerView, Hit, Menu, Row};
use crate::canvas::scene::{Dot, Item, OpenCommand, RowTime, Told, ToolGroup, ToolRow, WinId};
use crate::derive::rows_shown;
use crate::state::Stoppable;

#[derive(Clone, Debug, PartialEq)]
pub struct CommandPart {
    pub command: SharedString,
    pub named: SharedString,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToolClick {
    Group(usize),
    Open(usize),
    Command(usize),
    Heredoc(usize, usize),
    Part(CommandPart),
    Minimise,
    Restore,
    Plan,
    DismissPlan,
    Window(WinId),
    Chat(clerse_protocol::NodeId),
    PinPlan,
    Retry,
    TellShell(clerse_protocol::ShellId),
    StopShell(clerse_protocol::ShellId),
    StopHelper(clerse_protocol::AgentId),
    StopAgents(clerse_protocol::NodeId),
}

pub const MINIMISE_TIP: &str = "Minimise to a wrench";
pub const UNFOLD_TIP: &str = "Show the full line";
pub const OUTPUT_TIP: &str = "Open its output";
pub const RETRY_TIP: &str = "Ask the same message again";
pub const TURN_TIME_TIP: &str = "How long this turn took";

pub type ToolHandler = Rc<dyn Fn(ToolClick, &mut Window, &mut App)>;

pub(super) fn press_part(command: SharedString, on: ToolHandler) -> ui::PressPart {
    Rc::new(move |part, w, cx| {
        let part = CommandPart {
            command: command.clone(),
            named: part.named.clone(),
        };
        on(ToolClick::Part(part), w, cx);
    })
}

fn tool_mark(s: crate::canvas::scene::ToolState) -> ui::ToolMark {
    use crate::canvas::scene::ToolState as S;
    match s {
        S::Running => ui::ToolMark::Running,
        S::Waiting => ui::ToolMark::Waiting,
        S::Done => ui::ToolMark::Done,
        S::Failed => ui::ToolMark::Failed,
        S::Stopped => ui::ToolMark::Stopped,
    }
}

pub fn tool_view(
    it: &Item,
    (size, agent): (f32, ui::AgentLook),
    key: &str,
    on: Option<ToolHandler>,
    can_open: bool,
    lit: bool,
) -> AnyElement {
    let dash = |id: String, finished: bool| -> Option<AnyElement> {
        let on = on.clone().filter(|_| finished)?;
        Some(
            ui::tool_dash(size, agent)
                .debug_selector({
                    let sel = id.clone();
                    move || sel
                })
                .id(SharedString::from(id))
                .cursor_pointer()
                .tooltip(ui::text_tip(MINIMISE_TIP))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    on(ToolClick::Minimise, w, cx);
                })
                .into_any_element(),
        )
    };
    let line = |row: gpui::Div,
                id: String,
                click: Option<ToolClick>,
                tip: Option<&'static str>|
     -> AnyElement {
        let (Some(on), Some(click)) = (on.clone(), click) else {
            return row.into_any_element();
        };
        let sel = id.clone();
        row.debug_selector(move || sel)
            .id(SharedString::from(id))
            .cursor_pointer()
            .hover(move |s| s.bg(color(agent.grey(CHAT_RAISED))))
            .on_click(move |_, w, cx| on(click.clone(), w, cx))
            .when_some(tip, |d, tip| d.tooltip(ui::text_tip(tip)))
            .into_any_element()
    };
    let also = |r: &ToolRow| -> Option<AnyElement> {
        let a = r.also.as_ref()?;
        let line = ui::also_edited_line(size, &format!("also edited in {}", a.name))
            .id(SharedString::from(format!("also-{key}-{}", r.index)))
            .debug_selector({
                let sel = format!("also-{key}-{}", r.index);
                move || sel
            });
        let Some(on) = on.clone() else {
            return Some(line.into_any_element());
        };
        let win = a.win;
        Some(
            line.keeps_press()
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on(ToolClick::Window(win), w, cx);
                })
                .into_any_element(),
        )
    };
    let steps = |index: usize, open: &OpenCommand| {
        let k = size / TOOL_ROW_TYPE;
        let key = format!("{key}-{index}");
        let lines = (open.lines.iter().enumerate()).map(|(n, line)| match line {
            ui::CommandLine::Step {
                text,
                inks,
                parts,
                risk,
                ..
            } => {
                let pressable = on.clone().map(|on| ui::PressableParts {
                    id: format!("tool-step-{key}-{n}"),
                    parts: parts.clone(),
                    on_press: press_part(open.command.clone(), on),
                });
                ui::command_step(k, text, inks, *risk, pressable).into_any_element()
            }
            ui::CommandLine::CantTell => ui::command_cant_tell(k).into_any_element(),
            ui::CommandLine::Heredoc { text, lines, risk } => {
                let is_open = open.unfolded.contains(&n);
                let id = format!("tool-heredoc-{key}-{n}");
                let sel = id.clone();
                let fold = ui::heredoc_fold(k, *lines, is_open, agent)
                    .id(SharedString::from(id))
                    .debug_selector(move || sel)
                    .when_some(on.clone(), |d, on| {
                        d.on_click(move |_, w, cx| on(ToolClick::Heredoc(index, n), w, cx))
                    });
                let text = is_open.then(|| {
                    let sel = format!("tool-heredoc-text-{key}-{n}");
                    ui::heredoc_text(k, text).debug_selector(move || sel)
                });
                let head = ui::heredoc_head(k, fold, *risk);
                (div().flex().flex_col().child(head).children(text)).into_any_element()
            }
        });
        let output = on.clone().filter(|_| can_open).map(|on| {
            ui::output_button(k, format!("tool-output-{key}"), agent)
                .tooltip(ui::text_tip(OUTPUT_TIP))
                .on_click(move |_, w, cx| on(ToolClick::Open(index), w, cx))
                .into_any_element()
        });
        let sel = format!("tool-steps-{key}");
        ui::command_steps(k, agent, lines, output).debug_selector(move || sel)
    };
    let one = |r: &ToolRow, wrench: Option<u32>| {
        let row = ui::tool_row_warned(
            (size, agent),
            wrench,
            ui::ToolText {
                lead: &r.verb,
                rest: &r.target,
                counts: "",
                note: &r.note(),
                command: r.command.as_ref().map(|c| ui::CommandHead {
                    says: &c.says,
                    risk: c.risk,
                    is_open: c.open.is_some(),
                }),
            },
            dash(format!("tool-min-{key}-{}", r.index), r.over()),
            tool_mark(r.state),
            also(r),
        );
        let click = match &r.command {
            Some(_) => Some(ToolClick::Command(r.index)),
            None => (r.opens && can_open).then_some(ToolClick::Open(r.index)),
        };
        let head = line(row, format!("tool-{key}-{}", r.index), click, None);
        let Some(open) = r.command.as_ref().and_then(|c| c.open.as_ref()) else {
            return head;
        };
        div()
            .w_full()
            .child(head)
            .child(steps(r.index, open))
            .into_any_element()
    };
    match it {
        Item::Tool(r) if r.verb == "You chose:" => ui::text(size, TEXT_SECONDARY)
            .whitespace_normal()
            .child(SharedString::from(format!("{} {}", r.verb, r.target)))
            .into_any_element(),
        Item::Tool(r) => one(r, Some(TEXT_HINT)),
        Item::Changed(c) => {
            let r = &c.row;
            ui::tool_row_warned(
                (size, agent),
                Some(TEXT_HINT),
                ui::ToolText {
                    lead: &r.verb,
                    rest: &r.target,
                    counts: "",
                    note: "",
                    command: None,
                },
                None,
                tool_mark(r.state),
                also(r),
            )
            .debug_selector(|| "reply-changed".to_string())
            .into_any_element()
        }
        Item::SameFile(same) => {
            let words = same.words();
            let by = same.by.as_ref().map(|(chat, name)| {
                let (chat, on) = (*chat, on.clone());
                let go = on.map(|on| -> ui::GoHandler {
                    Rc::new(move |w, cx| on(ToolClick::Chat(chat), w, cx))
                });
                (name.clone(), go)
            });
            let line = ui::SameFileLine {
                file: same.file.clone().into(),
                more: same.more(),
                branch: same.branch.clone().into(),
                by,
            };
            ui::same_file_line(size / TOOL_ROW_TYPE, key, line)
                .debug_selector(|| format!("same-file: {words}"))
                .into_any_element()
        }
        Item::ToolGroup(g) => {
            let mark = g.warn.as_ref().map(|tip| {
                ui::warn_mark(size)
                    .id(SharedString::from(format!("tools-warn-{key}")))
                    .debug_selector({
                        let sel = format!("tools-warn-{key}");
                        move || sel
                    })
                    .tooltip(ui::text_tip(tip.clone()))
                    .into_any_element()
            });
            let (counts, note) = summary_end(g);
            let head = ui::tool_row_warned(
                (size, agent),
                Some(if lit { ACCENT_TEXT } else { TEXT_HINT }),
                ui::ToolText {
                    lead: &g.lead,
                    rest: &g.rest,
                    counts,
                    note: &note,
                    command: None,
                },
                dash(format!("tools-min-{key}"), !g.state.busy()),
                tool_mark(g.state),
                mark,
            )
            .when(lit, |d| d.bg(color(agent.grey(CHAT_RAISED))));
            let head = line(
                head,
                format!("tools-{key}"),
                Some(ToolClick::Group(g.rows[0].index)),
                None,
            );
            let rows = g.open.then(|| {
                div()
                    .w_full()
                    .pl(u(23. * size / TOOL_ROW_TYPE))
                    .flex()
                    .flex_col()
                    .gap(u(1.))
                    .children(g.rows.iter().map(|r| one(r, None)))
            });
            div().w_full().child(head).children(rows).into_any_element()
        }
        Item::Plan(_) | Item::PlanNote { .. } => {
            plan_line((size, agent), it.plan_note().unwrap_or_default(), key, on)
        }
        Item::Stopped(t) => ui::stopped_row(size, t.as_deref()).into_any_element(),
        Item::Quiet(text) => {
            let k = size / TOOL_ROW_TYPE;
            ui::shell_news(k, text.clone(), div())
                .debug_selector(|| "reply-quiet".to_string())
                .into_any_element()
        }
        Item::Failed { why, more } => {
            let retry = on.map(|on| {
                ui::failed_retry(size, agent)
                    .id(SharedString::from(format!("retry-{key}")))
                    .debug_selector(|| "retry".to_string())
                    .tooltip(ui::text_tip(RETRY_TIP))
                    .on_click(move |_, w, cx| on(ToolClick::Retry, w, cx))
                    .into_any_element()
            });
            let more =
                (more.clone()).map(|m| (SharedString::from(format!("failed-{key}")).into(), m));
            ui::failed_row(size, why, more)
                .children(retry)
                .into_any_element()
        }
        Item::Woken(text) => {
            ui::shell_news(size / TOOL_ROW_TYPE, text.clone(), div()).into_any_element()
        }
        Item::Note(told) => ui::news_of(size / TOOL_ROW_TYPE, words_of(told), None)
            .debug_selector(|| format!("note: {told}"))
            .into_any_element(),
        Item::Silent { what, told } => {
            let (name, click) = match *what {
                Stoppable::Agent(id) => ("agent", ToolClick::StopHelper(id)),
                Stoppable::Shell(id) => ("shell", ToolClick::StopShell(id)),
            };
            let (Stoppable::Agent(id) | Stoppable::Shell(id)) = *what;
            let stop = on.map(|on| {
                let sel = format!("silent-stop-{name}-{id}");
                ui::quiet_button(sel, "Stop", SHELL_TELL, agent)
                    .mr(u(-8.))
                    .on_click(move |_, w, cx| on(click.clone(), w, cx))
                    .into_any_element()
            });
            ui::news_of(size / TOOL_ROW_TYPE, words_of(told), stop)
                .debug_selector(|| format!("silent: {told}"))
                .into_any_element()
        }
        Item::Repos { words, .. } => {
            let named = format!("repos-{key}: {words}");
            ui::account_line(size / TOOL_ROW_TYPE, words.clone(), agent)
                .debug_selector(|| named)
                .into_any_element()
        }
        Item::NowOn(text) => ui::account_line(size / TOOL_ROW_TYPE, text.clone(), agent)
            .debug_selector(|| "now-on".to_string())
            .into_any_element(),
        Item::Compacted(text) => ui::account_line(size / TOOL_ROW_TYPE, text.clone(), agent)
            .debug_selector(|| "compacted".to_string())
            .into_any_element(),
        Item::ShellRights { shell, text } => {
            let shell = *shell;
            let stop = on.map(|on| {
                ui::quiet_button(format!("rights-stop-{shell}"), "Stop", SHELL_TELL, agent)
                    .mr(u(-8.))
                    .on_click(move |_, w, cx| on(ToolClick::StopShell(shell), w, cx))
            });
            let k = size / TOOL_ROW_TYPE;
            ui::shell_news(k, text.clone(), div().children(stop)).into_any_element()
        }
        Item::AgentRights { text, stop } => {
            let stop = on.zip(*stop).map(|(on, (reply, n))| {
                let says = match n {
                    0 | 1 => "Stop".to_owned(),
                    n => format!("Stop {n} agents"),
                };
                ui::quiet_button("agents-rights-stop", says, SHELL_TELL, agent)
                    .mr(u(-8.))
                    .on_click(move |_, w, cx| on(ToolClick::StopAgents(reply), w, cx))
            });
            let k = size / TOOL_ROW_TYPE;
            ui::shell_news(k, text.clone(), div().children(stop)).into_any_element()
        }
        Item::ShellEnded {
            shell,
            text,
            told,
            agent: name,
        } => {
            let k = size / TOOL_ROW_TYPE;
            let shell = *shell;
            let end = match on.filter(|_| !told) {
                Some(on) => ui::quiet_button(
                    format!("tell-{shell}"),
                    format!("Tell {name}"),
                    SHELL_TELL,
                    agent,
                )
                .mr(u(-8.))
                .on_click(move |_, w, cx| on(ToolClick::TellShell(shell), w, cx))
                .into_any_element(),
                None if *told => ui::shell_told(k, format!("told {name}")).into_any_element(),
                None => div().into_any_element(),
            };
            ui::shell_news(k, text.clone(), end).into_any_element()
        }
        Item::ToolsFolded(tools) => {
            let k = size / TOOL_ROW_TYPE;
            let (wrenches, _) = wrenches(tools, (size, agent), key, on.clone(), can_open);
            let (tail, _) = tools_tail(tools, (size, agent), key, on);
            div()
                .relative()
                .w_full()
                .h(u(24. * k))
                .flex()
                .items_center()
                .child(wrenches)
                .child(div().absolute().right_0().bottom(u(2. * k)).child(tail))
                .into_any_element()
        }
        _ => div().into_any_element(),
    }
}

fn words_of(told: &Told) -> ui::NewsOf {
    ui::NewsOf {
        lead: told.lead,
        name: told.name.clone().into(),
        says: told.says,
    }
}

fn tool_label(it: &Item) -> String {
    let join = |a: &str, b: &str| {
        if b.is_empty() {
            a.to_string()
        } else {
            format!("{a} {b}")
        }
    };
    match it {
        Item::Tool(r) => join(&r.verb, &r.target),
        Item::ToolGroup(g) => join(&g.lead, &g.rest),
        _ => String::new(),
    }
}

fn rows_of(it: &Item) -> &[ToolRow] {
    match it {
        Item::Tool(r) => std::slice::from_ref(r),
        Item::ToolGroup(g) => &g.rows,
        _ => &[],
    }
}

fn time_passed<'a>(rows: impl Iterator<Item = &'a ToolRow>) -> String {
    let mut runs: Vec<(i64, i64)> = rows
        .filter_map(|r| match r.time {
            Some(RowTime::Ran { from, to }) => Some((from, to)),
            _ => None,
        })
        .collect();
    if runs.is_empty() {
        return String::new();
    }
    runs.sort_unstable();
    let (mut passed, mut counted_to) = (0, i64::MIN);
    for (from, to) in runs {
        passed += (to - from.max(counted_to)).max(0);
        counted_to = counted_to.max(to);
    }
    crate::derive::tool_run_time(passed)
}

fn summary_end(g: &ToolGroup) -> (&str, String) {
    if let Some(r) = g.rows.iter().find(|r| r.state.busy()) {
        return ("", r.note());
    }
    (
        g.stat.as_deref().unwrap_or_default(),
        time_passed(g.rows.iter()),
    )
}

pub fn tail_of(tools: &[Item]) -> (String, ui::ToolMark) {
    let state = |it: &Item| match it {
        Item::Tool(r) => r.state,
        Item::ToolGroup(g) => g.state,
        _ => crate::canvas::scene::ToolState::Done,
    };
    let time = time_passed(tools.iter().flat_map(rows_of));
    let failed = tools
        .iter()
        .any(|t| state(t) == crate::canvas::scene::ToolState::Failed);
    let mark = match tools.last() {
        _ if failed => ui::ToolMark::Failed,
        Some(t) => tool_mark(state(t)),
        None => ui::ToolMark::Done,
    };
    (time, mark)
}

pub fn wrenches(
    tools: &[Item],
    (size, agent): (f32, ui::AgentLook),
    key: &str,
    on: Option<ToolHandler>,
    can_open: bool,
) -> (AnyElement, f32) {
    let k = size / TOOL_ROW_TYPE;
    let row = div()
        .flex()
        .flex_none()
        .items_center()
        .children(tools.iter().map(|t| {
            let click = match t {
                Item::Tool(r) => (r.opens && can_open).then_some(ToolClick::Open(r.index)),
                Item::ToolGroup(g) => Some(ToolClick::Group(g.rows[0].index)),
                _ => None,
            };
            let n = match t {
                Item::Tool(r) => r.index,
                Item::ToolGroup(g) => g.rows[0].index,
                _ => 0,
            };
            let sel = format!("wrench-{key}-{n}");
            let label = tool_label(t);
            let w = ui::tool_wrench(k, agent)
                .id(SharedString::from(sel.clone()))
                .debug_selector(move || sel);
            match (on.clone(), click) {
                (Some(on), Some(click)) => w
                    .cursor_pointer()
                    .tooltip(ui::text_tip(format!("{label} \u{b7} click to open")))
                    .on_click(move |_, w, cx| on(click.clone(), w, cx))
                    .into_any_element(),
                _ => w.tooltip(ui::text_tip(label)).into_any_element(),
            }
        }));
    (row.into_any_element(), ui::tool_wrenches_w(tools.len(), k))
}

pub fn tools_tail(
    tools: &[Item],
    (size, agent): (f32, ui::AgentLook),
    key: &str,
    on: Option<ToolHandler>,
) -> (AnyElement, f32) {
    let k = size / TOOL_ROW_TYPE;
    let (time, mark) = tail_of(tools);
    let sel = format!("tools-unfold-{key}");
    let unfold = ui::tool_unfold(k, agent)
        .id(SharedString::from(sel.clone()))
        .debug_selector(move || sel)
        .tooltip(ui::text_tip(UNFOLD_TIP));
    let unfold = match on {
        Some(on) => unfold
            .cursor_pointer()
            .on_click(move |_, w, cx| on(ToolClick::Restore, w, cx))
            .into_any_element(),
        None => unfold.into_any_element(),
    };
    let w = ui::tool_tail_w(&time, k);
    (
        ui::tool_tail((k, agent), &time, mark, unfold).into_any_element(),
        w,
    )
}

pub fn syntax_runs(runs: crate::viewer::highlight::Runs<'_>, plain: u32) -> Vec<ui::CodeRun> {
    use crate::viewer::highlight::Tok;
    runs.into_iter()
        .map(|(tok, text)| {
            let c = match tok {
                Tok::Plain => plain,
                Tok::Comment => SYN_COMMENT,
                Tok::Str => SYN_STRING,
                Tok::Attr => SYN_ATTR,
                Tok::Keyword => SYN_KEYWORD,
                Tok::Macro => SYN_MACRO,
                Tok::Type => SYN_TYPE,
                Tok::Number => SYN_NUMBER,
                Tok::Heading => SYN_HEADING,
                Tok::Prompt => SYN_PROMPT,
                Tok::Ok => SYN_OK,
                Tok::Bad => TOOL_BAD,
            };
            ui::CodeRun {
                italic: tok == Tok::Comment,
                bold: tok == Tok::Heading,
                ..ui::CodeRun::new(text.to_string(), c)
            }
        })
        .collect()
}

pub fn perm_preview(
    p: &crate::canvas::scene::PermissionCard,
    key: &str,
    agent: ui::AgentLook,
    on_more: Rc<impl Fn(&mut Window, &mut App) + 'static>,
) -> Option<AnyElement> {
    if p.files.is_empty() && p.details.is_empty() && p.opening.is_none() {
        return None;
    }
    let details = p.details.iter().map(|d| d.clone().into()).collect();
    let shown = rows_shown(&p.files, p.open).enumerate();
    let files = p.files.iter().zip(shown).map(|(f, (i, shown))| {
        let more = (f.rows.len() > shown).then(|| {
            let (sel, on_more) = (format!("ask-more-{key}-{i}"), on_more.clone());
            let id = SharedString::from(sel.clone());
            ui::diff_more(id, f.rows.len() - shown, move |_, w, cx| on_more(w, cx))
                .debug_selector(move || sel)
                .into_any_element()
        });
        let diff = (shown > 0 || more.is_some()).then(|| {
            let rows = AskRows {
                files: p.files.clone(),
                file: i,
                shown,
                lang: crate::canvas::scene::CodeLang::of_path(&f.path),
            };
            let id = SharedString::from(format!("ask-rows-{key}-{i}"));
            ui::diff_preview(id, rows, more, agent)
        });
        if p.files.len() == 1 && f.path == p.command {
            return diff.unwrap_or_else(gpui::div);
        }
        let counts = (f.added + f.removed > 0).then_some((f.added, f.removed));
        ui::perm_file(f.path.clone(), f.change, counts, diff)
    });
    Some(ui::perm_facts(p.opening.clone(), details, files.collect()).into_any_element())
}

struct AskRows {
    files: std::sync::Arc<[crate::canvas::scene::AskFile]>,
    file: usize,
    shown: usize,
    lang: crate::canvas::scene::CodeLang,
}

impl AskRows {
    fn row(&self, i: usize) -> &crate::canvas::scene::DiffLine {
        &self.files[self.file].rows[i]
    }
}

impl ui::Lines for AskRows {
    fn count(&self) -> usize {
        self.shown
    }
    fn text(&self, i: usize) -> &str {
        &self.row(i).text
    }
    fn runs(&self, i: usize) -> Vec<ui::CodeRun> {
        let row = self.row(i);
        if row.kind == crate::canvas::scene::DiffKind::Gap {
            return vec![];
        }
        let runs = crate::viewer::highlight::highlight(&row.text, self.lang);
        syntax_runs(runs, PERM_CARD_TEXT)
    }
    fn same(&self, was: &Self) -> bool {
        (self.file, self.shown) == (was.file, was.shown) && self.files == was.files
    }
}

impl ui::DiffLines for AskRows {
    fn kind(&self, i: usize) -> ui::DiffKind {
        self.row(i).kind.into()
    }
    fn number(&self, i: usize) -> (Option<u32>, Option<u32>) {
        (self.row(i).number, self.row(i).new_number)
    }
}

impl From<crate::canvas::scene::DiffKind> for ui::DiffKind {
    fn from(kind: crate::canvas::scene::DiffKind) -> Self {
        use crate::canvas::scene::DiffKind as K;
        match kind {
            K::Added => ui::DiffKind::Added,
            K::Removed => ui::DiffKind::Removed,
            K::Context => ui::DiffKind::Context,
            K::Gap => ui::DiffKind::Gap,
        }
    }
}

pub(super) fn decision_key(
    p: &crate::canvas::scene::PermissionCard,
    o: &crate::canvas::scene::PermOption,
) -> Option<&'static str> {
    if !p.is_question() {
        ["y", "a", "n", "d", "r"].into_iter().find(|k| *k == o.key)
    } else {
        let keys = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "enter", "n"];
        keys.into_iter().find(|k| *k == o.key)
    }
}

pub fn hit(h: ComposerHit) -> Option<Hit> {
    Some(match h {
        ComposerHit::Send
        | ComposerHit::Stop
        | ComposerHit::QueueEdit
        | ComposerHit::QueueClear
        | ComposerHit::Chip(_)
        | ComposerHit::OpenChip(_)
        | ComposerHit::PressChips
        | ComposerHit::Suggest(_)
        | ComposerHit::BranchHere
        | ComposerHit::SendAnyway
        | ComposerHit::Press
        | ComposerHit::Type => return None,
        ComposerHit::Attach => Hit::Attach,
        ComposerHit::Model => Hit::Model,
        ComposerHit::Context => Hit::Context,
        ComposerHit::Pick(i) => Hit::Pick(i),
        ComposerHit::Picker(at) => Hit::PickRow(at),
        ComposerHit::PickerHover(at) => Hit::Point(at),
        ComposerHit::Dismiss => Hit::Dismiss,
    })
}

pub fn full_composer(
    slot: AnyElement,
    state: FullComposer,
    view: Option<&ComposerView>,
    context: &clerse_theme::components::ContextData,
    composer_w: f32,
    on_hit: impl Fn(ComposerHit, &mut Window, &mut App) + 'static,
) -> ui::Composer {
    let on_hit = Rc::new(on_hit);
    let hit = on_hit.clone();
    let Some(v) = view else {
        return ui::Composer::full(slot, state).on_hit(move |h, w, cx| hit(h, w, cx));
    };
    let (agent, has_numbers) = (state.agent, state.context.share.is_some());
    let mut c = ui::Composer::full(slot, state)
        .chips(v.chips.clone())
        .cue(v.cue.as_ref().map(|s| SharedString::from(s.clone())))
        .picker(v.picker.clone())
        .on_hit(move |h, w, cx| hit(h, w, cx));
    if let Some(s) = &v.suggest {
        let (list, at) = suggest_list(s, v.suggest_closing, agent, composer_w, on_hit);
        c = c.suggest(list, at);
    }
    let mut context = context.clone();
    if !has_numbers {
        context.model = v.model.clone();
    }
    c = c.context(context);
    match &v.menu {
        Some((Menu::Attach, rows, cursor)) => c.menu(
            ui::ComposerMenu::Attach,
            rows.iter().map(popover_row).collect(),
            *cursor,
        ),
        Some((Menu::Context, ..)) => c.menu(ui::ComposerMenu::Context, vec![], None),
        Some((Menu::Folders, ..)) => c.menu(ui::ComposerMenu::Folders, vec![], None),
        Some((Menu::Copies, ..)) => c.menu(ui::ComposerMenu::Copies, vec![], None),
        Some((Menu::Model | Menu::Later, ..)) | None => c,
    }
}

fn suggest_list(
    s: &SuggestView,
    closing: bool,
    agent: ui::AgentLook,
    composer_w: f32,
    on_hit: ui::HitHandler,
) -> (AnyElement, gpui::Point<f32>) {
    let at_zero = gpui::Bounds::new(gpui::point(0., 0.), gpui::size(composer_w, 0.));
    let key = gpui::ElementId::NamedInteger(
        if closing {
            "composer-suggest-out"
        } else {
            "composer-suggest"
        }
        .into(),
        s.opened,
    );
    match &s.body {
        SuggestBody::Rows {
            rows,
            cursor,
            scroll,
        } => {
            let content_w = ui::suggest_content_w(rows);
            let g = ui::suggest_geom(
                at_zero,
                content_w,
                rows.len(),
                SUGGEST_ROW_H,
                SUGGEST_MAX_ROWS,
            );
            let pick: ui::PickHandler =
                Rc::new(move |i, w, cx| on_hit(ComposerHit::Suggest(i), w, cx));
            let list = ui::suggest_list(g, rows, *cursor, scroll, (closing, agent), key, pick);
            (list, g.origin())
        }
        SuggestBody::Message(text) => {
            let g = ui::suggest_message_geom(at_zero, text);
            (
                ui::suggest_message(g, text.clone(), closing, key, agent),
                g.origin(),
            )
        }
    }
}

fn popover_row(r: &Row) -> ui::PopoverRow {
    let mut p = ui::popover_row(r.label)
        .selected(r.selected)
        .disabled(r.disabled)
        .apart(r.apart)
        .switched(r.switched);
    if let Some(h) = r.hint {
        p = p.right(h);
    }
    p
}

pub fn dot_state(d: Dot) -> DotState {
    match d {
        Dot::None => DotState::None,
        Dot::Waiting => DotState::Waiting,
        Dot::Running => DotState::Running,
        Dot::Idle => DotState::Idle,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnHover {
    On,
    Leaving,
    Off,
}

pub const TURN_FADE_MS: u64 = clerse_theme::motion::TURN_TIME.ms;

pub fn turn_time_opacity(hover: TurnHover, e: f32) -> f32 {
    match hover {
        TurnHover::On => e,
        TurnHover::Leaving => 1. - e,
        TurnHover::Off => 0.,
    }
}

pub fn turn_time_room(big: bool) -> (f32, f32) {
    let k = if big {
        1.
    } else {
        TYPE_TOOL_LINE / TYPE_TURN_TIME
    };
    (TURN_TIME_ROOM * k, TURN_TIME_DROP * k)
}

fn plan_line(
    (size, agent): (f32, ui::AgentLook),
    (done, total): (usize, usize),
    key: &str,
    on: Option<ToolHandler>,
) -> AnyElement {
    let note = ui::plan_note(size, done, total);
    let Some(on) = on else {
        return div().flex().child(note).into_any_element();
    };
    let note = note
        .id(SharedString::from(format!("plan-note-{key}")))
        .debug_selector(|| "plan-note".to_string())
        .cursor_pointer()
        .hover(move |s| s.bg(color(agent.grey(PLAN_NOTE_HOVER))))
        .on_click(move |_, w, cx| on(ToolClick::Plan, w, cx));
    div().flex().child(note).into_any_element()
}

pub fn turn_time(t: &TurnTime, big: bool, hover: TurnHover) -> AnyElement {
    use clerse_theme::motion;
    let size = if big { TYPE_TURN_TIME } else { TYPE_TOOL_LINE };
    let (room, drop) = turn_time_room(big);
    let label = div()
        .absolute()
        .right_0()
        .bottom(u(-room))
        .h(u(room))
        .pt(u(drop))
        .id(("turn-time", t.node as usize))
        .tooltip(ui::text_tip(TURN_TIME_TIP))
        .child(
            ui::mono(size, TEXT_HINT)
                .child(SharedString::from(crate::derive::format_duration(t.ms))),
        );
    if motion::disabled() {
        return label.into_any_element();
    }
    if hover != TurnHover::Off {
        let id = gpui::ElementId::Name(
            format!(
                "turn-fade-{}-{}",
                t.node,
                if hover == TurnHover::On { "in" } else { "out" }
            )
            .into(),
        );
        return motion::play(label, id, motion::TURN_TIME, move |l, e| {
            l.opacity(turn_time_opacity(hover, e))
        });
    }
    let label = label.opacity(0.);
    if crate::chat::live::unix_ms() - t.ended_ms < motion::TURN_LINGER.ms as i64 {
        motion::linger(label, ("turn-time", t.node as usize), gpui::Styled::opacity)
    } else {
        label.into_any_element()
    }
}

#[cfg(test)]
mod turn_time_tests {
    use super::*;
    use clerse_protocol::{ToolCall, ToolKind};

    #[test]
    fn the_time_fades_in_on_hover_and_out_after_it_and_is_gone_at_rest() {
        assert_eq!(turn_time_opacity(TurnHover::On, 0.25), 0.25);
        assert_eq!(turn_time_opacity(TurnHover::Leaving, 0.25), 0.75);
        assert_eq!(turn_time_opacity(TurnHover::Off, 0.5), 0.);
        assert_eq!(TURN_FADE_MS, 300);
    }

    #[test]
    fn minimised_lines_show_their_total_time_and_the_last_mark_or_a_cross() {
        use crate::canvas::scene::ToolState as T;
        let ran = |from, to| Some(RowTime::Ran { from, to });
        let row = |time, state, index| ToolRow {
            verb: "Read".into(),
            target: "a.rs".into(),
            file: None,
            stat: None,
            time,
            state,
            index,
            opens: true,
            also: None,
            background: None,
            command: None,
        };
        let one = |time, state| Item::Tool(row(time, state, 0));
        assert_eq!(
            tail_of(&[one(ran(0, 1200), T::Done)]),
            ("1.2s".into(), ui::ToolMark::Done)
        );
        let group = Item::ToolGroup(ToolGroup {
            lead: "Read 2 files".into(),
            rest: String::new(),
            stat: None,
            state: T::Done,
            rows: vec![
                row(ran(0, 900), T::Done, 0),
                row(ran(900, 3100), T::Done, 1),
            ],
            open: false,
            warn: None,
        });
        assert_eq!(
            tail_of(&[
                group.clone(),
                one(Some(RowTime::Says("not run".into())), T::Done)
            ]),
            ("3.1s".into(), ui::ToolMark::Done)
        );
        assert_eq!(
            tail_of(&[one(None, T::Failed), group]),
            ("3.1s".into(), ui::ToolMark::Failed)
        );
        assert_eq!(
            tail_of(&[one(None, T::Done)]),
            (String::new(), ui::ToolMark::Done)
        );
    }

    #[test]
    fn a_line_says_its_time_while_it_runs_and_its_counts_once_it_is_through() {
        use crate::canvas::scene::ToolState as T;
        let says = |words: &str| RowTime::Says(words.into());
        let ran = |from, to| RowTime::Ran { from, to };
        let row = |verb: &str, stat: &str, time, state| ToolRow {
            verb: verb.into(),
            target: "a.rs".into(),
            file: None,
            stat: Some(stat.into()),
            time: Some(time),
            state,
            index: 0,
            opens: true,
            also: None,
            background: None,
            command: None,
        };
        let edit = |time, state| row("Edit", "+2 \u{2212}1", time, state);
        assert_eq!(edit(says("running 3s"), T::Running).note(), "running 3s");
        assert_eq!(edit(says("waiting"), T::Waiting).note(), "waiting");
        assert_eq!(edit(says("not run"), T::Stopped).note(), "not run");
        assert_eq!(edit(ran(0, 1200), T::Done).note(), "+2 \u{2212}1");
        let command = row("$", "exit 1", ran(0, 1200), T::Failed);
        assert_eq!(command.note(), "exit 1  1.2s");
        let mut group = ToolGroup {
            lead: "Edited 2 files".into(),
            rest: String::new(),
            stat: Some("+4 \u{2212}2".into()),
            state: T::Done,
            rows: vec![edit(ran(0, 1200), T::Done), edit(ran(1200, 1700), T::Done)],
            open: false,
            warn: None,
        };
        assert_eq!(summary_end(&group), ("+4 \u{2212}2", "1.7s".into()));
        group.rows[1] = edit(says("running 3s"), T::Running);
        assert_eq!(summary_end(&group), ("", "running 3s".into()));
    }

    fn items_of(tools: &[(ToolKind, i64, Option<i64>)]) -> Vec<Item> {
        let call = |(i, (kind, from, to)): (usize, &(ToolKind, i64, Option<i64>))| ToolCall {
            id: format!("t{i}"),
            kind: *kind,
            result: Some("ok".into()),
            started_at: Some(*from),
            finished_at: *to,
            ..Default::default()
        };
        let mut m = crate::state::tests::model();
        m.nodes[1].content.tools = tools.iter().enumerate().map(call).collect();
        let scene = crate::derive::derive(&m, &Default::default(), 0).scene;
        let threads = scene.windows.iter().filter_map(|w| match &w.body {
            crate::canvas::scene::Body::Thread { items, .. } => Some(items.iter()),
            _ => None,
        });
        (threads.flatten())
            .filter(|it| matches!(it, Item::Tool(_) | Item::ToolGroup(_)))
            .cloned()
            .collect()
    }

    #[test]
    fn tools_that_ran_side_by_side_show_the_time_that_passed() {
        use ToolKind::{Command, Read};
        for (case, tools, passed) in [
            (
                "side by side",
                &[(0, Some(2000)), (500, Some(1500)), (1000, Some(3000))][..],
                "3.0s",
            ),
            (
                "the later one first",
                &[(1000, Some(3000)), (0, Some(2000))],
                "3.0s",
            ),
            (
                "one after another",
                &[(0, Some(1000)), (5000, Some(7000))],
                "3.0s",
            ),
            ("no end", &[(0, Some(1000)), (500, None)], "1.0s"),
            ("no end at all", &[(0, None), (500, None)], ""),
            (
                "over an hour",
                &[(0, Some(3_900_000)), (500, Some(1500))],
                "1h 5m",
            ),
        ] {
            let tools: Vec<_> = tools.iter().map(|(from, to)| (Read, *from, *to)).collect();
            let items = items_of(&tools);
            let [Item::ToolGroup(g)] = &items[..] else {
                panic!("{items:?}");
            };
            assert_eq!(summary_end(g).1, passed, "{case}");
            assert_eq!(tail_of(&items).0, passed, "{case}, minimised");
        }
        let items = items_of(&[(Command, 0, Some(2000)), (Read, 1000, Some(3000))]);
        assert_eq!(items.len(), 2);
        assert_eq!(tail_of(&items).0, "3.0s", "two lines");
    }

    #[test]
    fn a_finished_tool_says_the_same_time_in_its_row_its_groups_line_and_minimised() {
        use ToolKind::{Command, Read};
        for (ms, says) in [
            (12_300, "12.3s"),
            (59_949, "59.9s"),
            (59_950, "1m 0s"),
            (59_960, "1m 0s"),
            (60_000, "1m 0s"),
            (119_960, "1m 59s"),
            (240_000, "4m 0s"),
            (3_599_999, "59m 59s"),
            (3_900_000, "1h 5m"),
        ] {
            let alone = items_of(&[(Command, 0, Some(ms))]);
            let [Item::Tool(row)] = &alone[..] else {
                panic!("{alone:?}");
            };
            let group = items_of(&[(Read, 0, Some(ms)), (Read, 0, Some(500))]);
            let [Item::ToolGroup(g)] = &group[..] else {
                panic!("{group:?}");
            };
            let said = [
                row.note(),
                summary_end(g).1,
                tail_of(&alone).0,
                tail_of(&group).0,
            ];
            assert_eq!(
                said, [says; 4],
                "{ms} ms: row, group's line, both minimised"
            );
        }
    }
}
