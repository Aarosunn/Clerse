//! The command palette: commands and matching.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Cmd {
    /// A canvas key (SPEC §7.3): leave the menu and replay it.
    Canvas(&'static [&'static str]),
    /// A menu key: handled here, or replayed on the canvas when the palette is over it.
    Key(&'static [&'static str]),
    Screen(MenuScreen),
    Settings,
    Model,
    /// Settings with the model dropdown open (UI-only, see `ui`).
    ModelList,
    /// A key of Home's list (f, s, S), from any screen: go Home, then press it.
    List(&'static str),
}

pub(super) struct Command {
    pub(super) group: &'static str,
    pub(super) glyph: Glyph,
    pub(super) label: &'static str,
    /// Keycaps shown at the right.
    pub(super) caps: &'static [&'static str],
    pub(super) cmd: Cmd,
}

pub(super) const fn cmd(
    group: &'static str,
    glyph: Glyph,
    label: &'static str,
    caps: &'static [&'static str],
    cmd: Cmd,
) -> Command {
    Command {
        group,
        glyph,
        label,
        caps,
        cmd,
    }
}

/// Every palette command: the SPEC §7.3 keys that have an action, plus the menu screens and the
/// settings sheet. Nothing here lacks a handler.
pub(super) const COMMANDS: &[Command] = &[
    cmd(
        "Chat",
        Glyph::Branch,
        "Branch from the selected message",
        &["b"],
        Cmd::Canvas(&["b"]),
    ),
    cmd(
        "Chat",
        Glyph::ChevronDown,
        "Park or unpark the selected window",
        &["p"],
        Cmd::Canvas(&["p"]),
    ),
    cmd(
        "Chat",
        Glyph::Diff,
        "Open or close the attachment",
        &["o"],
        Cmd::Canvas(&["o"]),
    ),
    cmd(
        "Chat",
        Glyph::Refresh,
        "Undo on the canvas",
        &["u"],
        Cmd::Canvas(&["u"]),
    ),
    cmd(
        "Chat",
        Glyph::Refresh,
        "Redo on the canvas",
        &["ctrl", "r"],
        Cmd::Canvas(&["ctrl-r"]),
    ),
    cmd(
        "Chat",
        Glyph::X,
        "Cancel the running turn",
        &["ctrl", "c"],
        Cmd::Canvas(&["ctrl-c"]),
    ),
    cmd(
        "Chat",
        Glyph::List,
        "First message",
        &["g", "g"],
        Cmd::Canvas(&["g", "g"]),
    ),
    cmd(
        "Chat",
        Glyph::List,
        "Last message",
        &["G"],
        Cmd::Canvas(&["G"]),
    ),
    cmd(
        "Canvas",
        Glyph::Workflow,
        "Show or hide the minimap",
        &["m"],
        Cmd::Canvas(&["m"]),
    ),
    cmd(
        "Canvas",
        Glyph::PanelTop,
        "Focus stage on or off",
        &["z"],
        Cmd::Canvas(&["z"]),
    ),
    cmd(
        "Canvas",
        Glyph::Plus,
        "Zoom in",
        &["+"],
        Cmd::Canvas(&["+"]),
    ),
    cmd(
        "Canvas",
        Glyph::Search,
        "Zoom out",
        &["-"],
        Cmd::Canvas(&["-"]),
    ),
    cmd(
        "Canvas",
        Glyph::Refresh,
        "Reset zoom",
        &["0"],
        Cmd::Canvas(&["0"]),
    ),
    cmd(
        "Canvas",
        Glyph::Info,
        "Key help",
        &["?"],
        Cmd::Canvas(&["?"]),
    ),
    cmd("Go to", Glyph::Workflow, "Canvas", &["c"], Cmd::Key(&["c"])),
    cmd("Go to", Glyph::List, "Reader", &["r"], Cmd::Key(&["r"])),
    cmd(
        "Go to",
        Glyph::Home,
        "Home",
        &[],
        Cmd::Screen(MenuScreen::Home),
    ),
    cmd(
        "Go to",
        Glyph::Alert,
        "Waiting on you",
        &[],
        Cmd::Screen(MenuScreen::Inbox),
    ),
    cmd(
        "Workspace",
        Glyph::Plus,
        "New workspace (pick a folder)",
        &["ctrl", "o"],
        Cmd::Canvas(&["ctrl-o"]),
    ),
    cmd(
        "Workspace",
        Glyph::Plus,
        "Add a project by path",
        &["ctrl", "n"],
        Cmd::Canvas(&["ctrl-n"]),
    ),
    cmd(
        "List",
        Glyph::Filter,
        "Filter by status",
        &["f"],
        Cmd::List("f"),
    ),
    cmd(
        "List",
        Glyph::List,
        "Sort by the next column",
        &["s"],
        Cmd::List("s"),
    ),
    cmd(
        "List",
        Glyph::List,
        "Reverse the sort",
        &["S"],
        Cmd::List("S"),
    ),
    cmd(
        "Settings",
        Glyph::Clock,
        "Approval timeout",
        &[],
        Cmd::Settings,
    ),
    cmd(
        "Settings",
        Glyph::Gear,
        "Switch model (global)",
        &["ctrl", "m"],
        Cmd::Model,
    ),
    cmd(
        "Settings",
        Glyph::List,
        "Model list (not saved)",
        &["m"],
        Cmd::ModelList,
    ),
];

/// Commands matching the typed text, in table order, with the match's byte range.
pub(super) fn matching(typed: &str) -> Vec<(&'static Command, Option<(usize, usize)>)> {
    let q = typed.to_ascii_lowercase();
    COMMANDS
        .iter()
        .filter_map(|c| {
            if q.is_empty() {
                return Some((c, None));
            }
            c.label
                .to_ascii_lowercase()
                .find(&q)
                .map(|at| (c, Some((at, at + q.len()))))
        })
        .collect()
}

pub(super) fn palette(cx: &Ctx) -> Palette {
    let st = cx.s;
    let found = matching(&st.text);
    let sel = st.row.min(found.len().saturating_sub(1));
    let mut groups: Vec<PaletteGroup> = vec![];
    for (i, (c, matched)) in found.iter().enumerate() {
        let hint = match c.cmd {
            Cmd::Model => Some(
                cx.live
                    .model
                    .clone()
                    .filter(|m| !m.is_empty())
                    .unwrap_or_else(|| s("claude's default")),
            ),
            Cmd::Settings => Some(format!(
                "{} s",
                cx.live.timeout_secs.unwrap_or(TIMEOUT_DEFAULT)
            )),
            Cmd::Screen(MenuScreen::Inbox) => {
                Some(plural(waiting(cx.live, cx.s).count(), "request"))
            }
            _ => None,
        };
        let row = PaletteRow {
            glyph: c.glyph,
            label: s(c.label),
            matched: *matched,
            hint,
            keys: c.caps.iter().map(|k| s(k)).collect(),
            cursor: i == sel,
        };
        match groups.last_mut() {
            Some(g) if g.label == c.group => g.rows.push(row),
            _ => groups.push(PaletteGroup {
                label: s(c.group),
                rows: vec![row],
            }),
        }
    }
    Palette {
        scope: cx.ws().map_or_else(|| s("Hub"), |w| w.p.name.clone()),
        typed: st.text.clone(),
        esc: s("esc"),
        matches: found.len() as u32,
        groups,
        hints: vec![hint("↵", "run"), hint("esc", "close")],
    }
}
