//! Item drawing shared by the canvas windows and the menu: tool lines, permission
//! previews, the full composer, turn times and dots.

use std::rc::Rc;

use clerse_theme::{
    components::{self as ui, ComposerHit, DotState, FullComposer},
    tokens::*,
};
use gpui::{AnyElement, App, IntoElement, MouseButton, SharedString, Window, div, prelude::*};

use super::live::TurnTime;
use super::slash::{SuggestBody, SuggestView};
use crate::app::ui_state::{ComposerView, Hit, Menu, Row};
use crate::canvas::scene::{Dot, Item, ToolGroup, ToolRow, WinId};
use crate::derive::rows_shown;
use crate::state::side_windows::SideKind;

/// What a click on a tool line means.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolClick {
    /// A summary line: fold or unfold its rows (the index of its first tool use names it).
    Group(usize),
    /// A single line: open or close that tool's attachment window (index into the reply's tools).
    Open(usize),
    /// The dash on a finished line: fold every finished tool line of every chat (D5).
    Minimise,
    /// The `+` beside minimised lines' time: bring them all back.
    Restore,
    /// The quiet Progress note: unfold the plan's card, or go to the View it is pinned to.
    Plan,
    /// The plan card's Dismiss.
    DismissPlan,
    /// "also edited in X" on an edit row (M55): go to that window.
    Window(WinId),
    /// The plan card's "Pin to View" button: open or show the chat's Progress tab.
    PinPlan,
    /// The Retry button of a failed reply: `turn.resend` of its prompt (a new sibling turn).
    Retry,
    /// "Tell Claude" on the line of a shell that ended.
    TellShell(clerse_protocol::ShellId),
    /// Ends the background command.
    StopShell(clerse_protocol::ShellId),
    /// Ends the agents that work in the chat of this reply, where no turn runs.
    StopAgents(clerse_protocol::NodeId),
}

/// The tooltips the UX page puts on a tool line's dash (`.tfold`), the `+` beside minimised
/// lines' time (`.tunfold`) and a failed reply's Retry button.
pub const MINIMISE_TIP: &str = "Minimise to a wrench";
pub const UNFOLD_TIP: &str = "Show the full line";
/// The line of a command that was left running in the background.
pub const SHELL_TIP: &str = "Open its output";
pub const RETRY_TIP: &str = "Ask the same message again";
/// A finished turn's time (`.tdur`).
pub const TURN_TIME_TIP: &str = "How long this turn took";

pub type ToolHandler = Rc<dyn Fn(ToolClick, &mut Window, &mut App)>;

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

/// The tool lines of a thread item. `key` tells this item's
/// lines apart from the others'; `on` is the live click handler (none: lines are plain);
/// `can_open`: a single line may open its attachment window (canvas only). `lit`: the panel of
/// this line is open.
pub fn tool_view(
    it: &Item,
    size: f32,
    key: &str,
    on: Option<ToolHandler>,
    can_open: bool,
    lit: bool,
) -> AnyElement {
    // The dash of a finished line. It acts on mouse down and stops there, so the line's own
    // click (open / unfold) does not also fire.
    let dash = |id: String, finished: bool| -> Option<AnyElement> {
        let on = on.clone().filter(|_| finished)?;
        Some(
            ui::tool_dash(size)
                .debug_selector({
                    let sel = id.clone();
                    move || sel.clone()
                })
                .id(SharedString::from(id))
                .cursor_pointer()
                .tooltip(ui::text_tip(MINIMISE_TIP))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    on(ToolClick::Minimise, w, cx)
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
        row.debug_selector(move || sel.clone())
            .id(SharedString::from(id))
            .cursor_pointer()
            .hover(|s| s.bg(color(WINDOW_RAISED)))
            .on_click(move |_, w, cx| on(click, w, cx))
            .when_some(tip, |d, tip| d.tooltip(ui::text_tip(tip)))
            .into_any_element()
    };
    // The amber "also edited in X" on an edit row: a click goes to X, not to the row's own action.
    let also = |r: &ToolRow| -> Option<AnyElement> {
        let a = r.also.as_ref()?;
        let line = ui::also_edited_line(size, &format!("also edited in {}", a.name))
            .id(SharedString::from(format!("also-{key}-{}", r.index)))
            .debug_selector({
                let sel = format!("also-{key}-{}", r.index);
                move || sel.clone()
            });
        let Some(on) = on.clone() else {
            return Some(line.into_any_element());
        };
        let win = a.win;
        Some(
            line.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on(ToolClick::Window(win), w, cx)
                })
                .into_any_element(),
        )
    };
    let one = |r: &ToolRow, wrench: Option<u32>| {
        let row = ui::tool_row_warned(
            size,
            wrench,
            [&r.verb, &r.target, "", &r.note()],
            dash(format!("tool-min-{key}-{}", r.index), r.over()),
            tool_mark(r.state),
            also(r),
        );
        line(
            row,
            format!("tool-{key}-{}", r.index),
            (r.opens && can_open).then_some(ToolClick::Open(r.index)),
            (r.background == Some(SideKind::Shells)).then_some(SHELL_TIP),
        )
    };
    match it {
        Item::Tool(r) if r.verb == "You chose:" => ui::text(size, TEXT_SECONDARY)
            .child(SharedString::from(format!("{} {}", r.verb, r.target)))
            .into_any_element(),
        Item::Tool(r) => one(r, Some(TEXT_HINT)),
        Item::ToolGroup(g) => {
            let mark = g.warn.as_ref().map(|tip| {
                ui::warn_mark(size)
                    .id(SharedString::from(format!("tools-warn-{key}")))
                    .debug_selector({
                        let sel = format!("tools-warn-{key}");
                        move || sel.clone()
                    })
                    .tooltip(ui::text_tip(tip.clone()))
                    .into_any_element()
            });
            let (counts, note) = summary_end(g);
            let head = ui::tool_row_warned(
                size,
                Some(if lit { ACCENT_TEXT } else { TEXT_HINT }),
                [&g.lead, &g.rest, counts, &note],
                dash(format!("tools-min-{key}"), !g.state.busy()),
                tool_mark(g.state),
                mark,
            )
            .when(lit, |d| d.bg(color(WINDOW_RAISED)));
            let head = line(
                head,
                format!("tools-{key}"),
                Some(ToolClick::Group(g.rows[0].index)),
                None,
            );
            // UX page `.trows { gap: 1px; padding-left: 23px }` at 13 px.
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
            plan_line(size, it.plan_note().unwrap_or_default(), key, on)
        }
        // "stopped · 12s", small and right-aligned like a turn's time (UX page `.tdur.stopped`).
        Item::Stopped(t) => ui::stopped_row(size, t.as_deref()).into_any_element(),
        Item::Quiet(text) => {
            let k = size / TOOL_ROW_TYPE;
            ui::shell_news(k, text.clone(), div())
                .debug_selector(|| "reply-quiet".to_string())
                .into_any_element()
        }
        Item::Failed { why, more } => {
            let retry = on.map(|on| {
                ui::failed_retry(size)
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
        Item::NowOn(text) => ui::account_line(size / TOOL_ROW_TYPE, text.clone())
            .debug_selector(|| "now-on".to_string())
            .into_any_element(),
        Item::Compacted(text) => ui::account_line(size / TOOL_ROW_TYPE, text.clone())
            .debug_selector(|| "compacted".to_string())
            .into_any_element(),
        Item::ShellRights { shell, text } => {
            let shell = *shell;
            let stop = on.map(|on| {
                ui::quiet_button(format!("rights-stop-{shell}"), "Stop", SHELL_TELL)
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
                ui::quiet_button("agents-rights-stop", says, SHELL_TELL)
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
            agent,
        } => {
            let k = size / TOOL_ROW_TYPE;
            let shell = *shell;
            let end = match on.filter(|_| !told) {
                Some(on) => {
                    ui::quiet_button(format!("tell-{shell}"), format!("Tell {agent}"), SHELL_TELL)
                        .mr(u(-8.))
                        .on_click(move |_, w, cx| on(ToolClick::TellShell(shell), w, cx))
                        .into_any_element()
                }
                None if *told => ui::shell_told(k, format!("told {agent}")).into_any_element(),
                None => div().into_any_element(),
            };
            ui::shell_news(k, text.clone(), end).into_any_element()
        }
        Item::ToolsFolded(tools) => {
            // UX page `.tmin-bare`: a 24 px line, its wrenches at the start, their time and mark
            // 2 px off its foot at the right.
            let k = size / TOOL_ROW_TYPE;
            let (wrenches, _) = wrenches(tools, size, key, on.clone(), can_open);
            let (tail, _) = tools_tail(tools, size, key, on);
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

/// What a minimised tool line was (its wrench's tip): "Read 3 files", "$ cargo test".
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

/// The seconds a tool line's time says ("1.2s"; none for "running 3s", "not run").
fn seconds(time: Option<&str>) -> Option<f32> {
    time?.strip_suffix('s')?.parse().ok()
}

/// How long a minimised tool line ran: its own time, or its rows' together (a summary line).
fn line_seconds(it: &Item) -> Option<f32> {
    match it {
        Item::Tool(r) => seconds(r.time.as_deref()),
        Item::ToolGroup(g) => group_seconds(g),
        _ => None,
    }
}

fn group_seconds(g: &ToolGroup) -> Option<f32> {
    let of = |r: &ToolRow| seconds(r.time.as_deref());
    (g.rows.iter().filter_map(of)).reduce(|a, b| a + b)
}

/// The counts after a summary line's words and the time at its end (UX page `runGroup`): how long
/// the running one takes, then the counts and what all of them took.
fn summary_end(g: &ToolGroup) -> (&str, String) {
    if let Some(r) = g.rows.iter().find(|r| r.state.busy()) {
        return ("", r.note());
    }
    let time = group_seconds(g).map(|s| format!("{s:.1}s"));
    (
        g.stat.as_deref().unwrap_or_default(),
        time.unwrap_or_default(),
    )
}

/// What the time and mark at the end of minimised tool lines say (UX page `ptSum`): one line's
/// own time ("3.1s"), several lines' total; the last one's mark, a cross if any of them failed.
pub fn tail_of(tools: &[Item]) -> (String, ui::ToolMark) {
    let state = |it: &Item| match it {
        Item::Tool(r) => r.state,
        Item::ToolGroup(g) => g.state,
        _ => crate::canvas::scene::ToolState::Done,
    };
    let times: Vec<f32> = tools.iter().filter_map(line_seconds).collect();
    let time = if times.is_empty() {
        String::new()
    } else {
        format!("{:.1}s", times.iter().sum::<f32>())
    };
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

/// The wrenches of minimised tool lines (UX page `.twrs`): one per line, in one row that wraps
/// as a whole; and the line width they take. A click on one does what a click on its line did:
/// a summary line opens its panel or diffs, a single line its View.
pub fn wrenches(
    tools: &[Item],
    size: f32,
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
            let w = ui::tool_wrench(k, false)
                .id(SharedString::from(sel.clone()))
                .debug_selector(move || sel.clone());
            match (on.clone(), click) {
                (Some(on), Some(click)) => w
                    .cursor_pointer()
                    .tooltip(ui::text_tip(format!("{label} \u{b7} click to open")))
                    .on_click(move |_, w, cx| on(click, w, cx))
                    .into_any_element(),
                _ => w.tooltip(ui::text_tip(label)).into_any_element(),
            }
        }));
    (row.into_any_element(), ui::tool_wrenches_w(tools.len(), k))
}

/// The total time and mark of minimised tool lines with the `+` that brings every line back
/// (UX page `.ptail`), and its width.
pub fn tools_tail(
    tools: &[Item],
    size: f32,
    key: &str,
    on: Option<ToolHandler>,
) -> (AnyElement, f32) {
    let k = size / TOOL_ROW_TYPE;
    let (time, mark) = tail_of(tools);
    let sel = format!("tools-unfold-{key}");
    let unfold = ui::tool_unfold(k)
        .id(SharedString::from(sel.clone()))
        .debug_selector(move || sel.clone())
        .tooltip(ui::text_tip(UNFOLD_TIP));
    let unfold = match on {
        Some(on) => unfold
            .cursor_pointer()
            .on_click(move |_, w, cx| on(ToolClick::Restore, w, cx))
            .into_any_element(),
        None => unfold.into_any_element(),
    };
    let w = ui::tool_tail_w(&time, k);
    (ui::tool_tail(k, &time, mark, unfold).into_any_element(), w)
}

/// A line's runs with their colours: the theme's syntax colour for each kind, `plain` for text
/// that is no token (the code colour in a View, the card's text in a permission preview).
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

/// What a request card shows under its head: what else an allow covers, then every file of an
/// edit over its change; a file the head names stands without its path. Until the card is open it
/// shows the first few rows of the change, and a click on the line that counts the rest is `on_more`.
pub fn perm_preview(
    p: &crate::canvas::scene::PermissionCard,
    key: &str,
    on_more: Rc<impl Fn(&mut Window, &mut App) + 'static>,
) -> Option<AnyElement> {
    if p.files.is_empty() && p.details.is_empty() && !p.whole {
        return None;
    }
    let details = p.details.iter().map(|d| d.clone().into()).collect();
    let shown = rows_shown(&p.files, p.open).enumerate();
    let files = p.files.iter().zip(shown).map(|(f, (i, shown))| {
        let more = (f.rows.len() > shown).then(|| {
            let (sel, on_more) = (format!("ask-more-{key}-{i}"), on_more.clone());
            let id = SharedString::from(sel.clone());
            ui::diff_more(id, f.rows.len() - shown, move |_, w, cx| on_more(w, cx))
                .debug_selector(move || sel.clone())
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
            ui::diff_preview(id, rows, more)
        });
        if p.files.len() == 1 && f.path == p.command {
            return diff.unwrap_or_else(gpui::div);
        }
        let counts = (f.added + f.removed > 0).then_some((f.added, f.removed));
        ui::perm_file(f.path.clone(), f.change, counts, diff)
    });
    let whole = p.whole.then(|| p.command.clone().into());
    Some(ui::perm_facts(whole, details, files.collect()).into_any_element())
}

/// The first `shown` rows of file `file` in the colours of the file's language (UX page `askEdit`:
/// `highlight(line, lang)` by the path's extension, as the diff View does).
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
        // The same `Arc` is equal at once.
        (self.file, self.shown) == (was.file, was.shown) && self.files == was.files
    }
}

impl ui::DiffLines for AskRows {
    fn kind(&self, i: usize) -> ui::DiffKind {
        self.row(i).kind.into()
    }
    fn number(&self, i: usize) -> (u32, Option<u32>) {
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

/// The key a click on option `o` of card `p` stands for: permission card decisions (`y`, `a`, `n`,
/// `d`, `r` for commands) and question card options (`1`..`9`, `n`).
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

/// The theme's composer click, minus sending, in `ui_state` terms.
pub fn hit(h: ComposerHit) -> Option<Hit> {
    Some(match h {
        ComposerHit::Send
        | ComposerHit::Stop
        | ComposerHit::QueueEdit
        | ComposerHit::QueueClear
        | ComposerHit::Chip(_)
        | ComposerHit::Suggest(_)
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

/// The full composer with this thread's UI-only state (model label, the open
/// popover) and its clicks going to `on_hit`.
pub fn full_composer(
    slot: AnyElement,
    mut state: FullComposer,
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
    state.model = v.model.clone().into();
    state.effort = v.effort.clone().unwrap_or_default().into();
    let mut c = ui::Composer::full(slot, state)
        .chips(v.chips.clone())
        .cue(v.cue.as_ref().map(|s| SharedString::from(s.clone())))
        .picker(v.picker.clone())
        .on_hit(move |h, w, cx| hit(h, w, cx));
    if let Some(s) = &v.suggest {
        let (list, at) = suggest_list(s, v.suggest_closing, composer_w, on_hit);
        c = c.suggest(list, at);
    }
    // The panel names the model the box shows (a pick changes it before the next turn).
    let mut context = context.clone();
    context.model = v.model.clone();
    c = c.context(context);
    match &v.menu {
        Some((Menu::Attach, rows, cursor)) => c.menu(
            ui::ComposerMenu::Attach,
            rows.iter().map(popover_row).collect(),
            *cursor,
        ),
        // The panel draws itself from the scene's numbers.
        Some((Menu::Context, ..)) => c.menu(ui::ComposerMenu::Context, vec![], None),
        Some((Menu::Model, ..)) | None => c,
    }
}

/// The `/` list for a composer box `composer_w` wide, and where it goes from the box's top
/// left; a picked row reports `ComposerHit::Suggest`.
fn suggest_list(
    s: &SuggestView,
    closing: bool,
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
            let list = ui::suggest_list(g, rows, *cursor, *scroll, closing, key, pick);
            (list, g.origin())
        }
        SuggestBody::Message(text) => {
            let g = ui::suggest_message_geom(at_zero, text);
            (
                ui::suggest_message(g, text.clone(), closing, key),
                g.origin(),
            )
        }
    }
}

fn popover_row(r: &Row) -> ui::PopoverRow {
    let mut p = ui::popover_row(r.label)
        .selected(r.selected)
        .disabled(r.disabled);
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
        Dot::Done => DotState::Done,
    }
}

/// Whether the pointer is on a finished turn's reply, as its time sees it: on it, just off it
/// (still fading out), or not for a while.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnHover {
    On,
    Leaving,
    Off,
}

/// A finished turn's time fading in as the pointer comes to its reply and out as it leaves
/// (page `.tdur { transition: opacity .3s }`).
pub const TURN_FADE_MS: u64 = clerse_theme::motion::TURN_TIME.ms;

/// The time's opacity at eased progress `e` of a fade: in when the pointer is on the reply, out
/// when it just left, never there at rest.
pub fn turn_time_opacity(hover: TurnHover, e: f32) -> f32 {
    match hover {
        TurnHover::On => e,
        TurnHover::Leaving => 1. - e,
        TurnHover::Off => 0.,
    }
}

/// The room a finished turn's time takes under its reply (UX page `.tdur`: `margin: -18px 0
/// -8px; padding: 8px 0` around an 11.5 px line in a column with 20 px gaps, so finished turns
/// stand 25 px further apart), and how far below the reply its text starts (10 px), in a big
/// window; a small one scales both with its type.
pub fn turn_time_room(big: bool) -> (f32, f32) {
    let k = if big {
        1.
    } else {
        TYPE_TOOL_LINE / TYPE_TURN_TIME
    };
    (TURN_TIME_ROOM * k, TURN_TIME_DROP * k)
}

/// The Progress note on a line of its own; a click on it (`on`) shows the plan.
fn plan_line(
    size: f32,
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
        .hover(|s| s.bg(color(ATTACH_OPEN)))
        .on_click(move |_, w, cx| on(ToolClick::Plan, w, cx));
    div().flex().child(note).into_any_element()
}

/// How long a finished turn took, right-aligned in the room under its reply
/// ([`turn_time_room`], which the row keeps whether the time shows or not: nothing moves when it
/// appears). It shows for a few seconds after the turn ends, then only while the pointer is over
/// the reply, fading in and out; with motion off it is always shown.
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
    // Only a turn that has just ended plays the linger; an older one (a window opened later, a
    // re-render) stays hidden until hovered.
    if crate::chat::live::unix_ms() - t.ended_ms < motion::TURN_LINGER.ms as i64 {
        motion::linger(label, ("turn-time", t.node as usize), |l, o| l.opacity(o))
    } else {
        label.into_any_element()
    }
}

#[cfg(test)]
mod turn_time_tests {
    use super::*;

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
        let row = |time: Option<&str>, state, index| ToolRow {
            verb: "Read".into(),
            target: "a.rs".into(),
            stat: None,
            time: time.map(Into::into),
            state,
            index,
            opens: true,
            also: None,
            background: None,
        };
        let one = |time, state| Item::Tool(row(time, state, 0));
        // One line: its own time and mark.
        assert_eq!(
            tail_of(&[one(Some("1.2s"), T::Done)]),
            ("1.2s".into(), ui::ToolMark::Done)
        );
        // A summary line counts its rows; a time that is not seconds ("not run") counts nothing.
        let group = Item::ToolGroup(ToolGroup {
            lead: "Read 2 files".into(),
            rest: String::new(),
            stat: None,
            state: T::Done,
            rows: vec![row(Some("0.9s"), T::Done, 0), row(Some("2.2s"), T::Done, 1)],
            open: false,
            warn: None,
        });
        assert_eq!(
            tail_of(&[group.clone(), one(Some("not run"), T::Done)]),
            ("3.1s".into(), ui::ToolMark::Done)
        );
        // Any failure shows the cross, wherever it is; no times, no time.
        assert_eq!(
            tail_of(&[one(None, T::Failed), group]),
            ("3.1s".into(), ui::ToolMark::Failed)
        );
        assert_eq!(
            tail_of(&[one(None, T::Done)]),
            (String::new(), ui::ToolMark::Done)
        );
    }

    /// UX page `runGroup`: the time of what runs, then the counts after the words and the time all
    /// of them took; and `runOneEdit`, `runCmd`: an edit ends in its counts, a command in how it
    /// ended and its time.
    #[test]
    fn a_line_says_its_time_while_it_runs_and_its_counts_once_it_is_through() {
        use crate::canvas::scene::ToolState as T;
        let row = |verb: &str, stat: &str, time: &str, state| ToolRow {
            verb: verb.into(),
            target: "a.rs".into(),
            stat: Some(stat.into()),
            time: Some(time.into()),
            state,
            index: 0,
            opens: true,
            also: None,
            background: None,
        };
        let edit = |time, state| row("Edit", "+2 \u{2212}1", time, state);
        assert_eq!(edit("running 3s", T::Running).note(), "running 3s");
        assert_eq!(edit("waiting", T::Waiting).note(), "waiting");
        assert_eq!(edit("not run", T::Stopped).note(), "not run");
        assert_eq!(edit("1.2s", T::Done).note(), "+2 \u{2212}1");
        let command = row("$", "exit 1", "1.2s", T::Failed);
        assert_eq!(command.note(), "exit 1  1.2s");
        let mut group = ToolGroup {
            lead: "Edited 2 files".into(),
            rest: String::new(),
            stat: Some("+4 \u{2212}2".into()),
            state: T::Done,
            rows: vec![edit("1.2s", T::Done), edit("0.5s", T::Done)],
            open: false,
            warn: None,
        };
        assert_eq!(summary_end(&group), ("+4 \u{2212}2", "1.7s".into()));
        group.rows[1] = edit("running 3s", T::Running);
        assert_eq!(summary_end(&group), ("", "running 3s".into()));
    }
}
