//! The settings sheet: its four sections, the two places the keys can be (the section list and
//! the page), the pages and the `?` keys sheet (menu.js `setKey`).

use super::*;

pub(super) fn timeout_of(live: &Live) -> u64 {
    live.timeout_secs
        .unwrap_or(TIMEOUT_DEFAULT)
        .clamp(1, TIMEOUT_MAX)
}

impl Section {
    fn label(self) -> &'static str {
        match self {
            Section::Daemon => "Daemon",
            Section::Permissions => "Permissions",
            Section::Usage => "Usage",
            Section::Cost => "Cost",
        }
    }

    fn glyph(self) -> Glyph {
        match self {
            Section::Daemon => Glyph::Server,
            Section::Permissions => Glyph::Alert,
            Section::Usage => Glyph::Gauge,
            Section::Cost => Glyph::Coins,
        }
    }

    /// The page has rows the keyboard can sit on (menu.js `hasRows`). Usage joins with its
    /// provider row (H7c); Daemon and Cost are read-only.
    pub(super) fn has_rows(self) -> bool {
        self == Section::Permissions
    }

    /// The section `d` places down the list, stopping at the ends (no wrap).
    fn moved(self, d: isize) -> Section {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0) as isize;
        Self::ALL[(i + d).clamp(0, Self::ALL.len() as isize - 1) as usize]
    }
}

/// Where the settings keys are (menu.js `S.set.zone`): the section list, or the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetZone {
    #[default]
    Nav,
    Page,
}

/// The settings sheet's own state. The section stays when the sheet closes: the top bar's button
/// reopens it there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SheetState {
    pub section: Section,
    pub zone: SheetZone,
    /// The `?` keys sheet is over the page.
    pub keys: bool,
}

/// Open the sheet on `section`, or on the one it was last on. The keys start in the section list.
pub fn open_settings(st: &mut MenuState, section: Option<Section>) {
    st.layer = Layer::Settings;
    st.row = 0;
    st.sheet.zone = SheetZone::Nav;
    st.sheet.keys = false;
    if let Some(s) = section {
        st.sheet.section = s;
    }
}

/// Close the sheet, from any place in it.
pub(super) fn close_settings(st: &mut MenuState) {
    focus_sheet(st, false);
    st.layer = Layer::None;
    st.row = 0;
    st.sheet.keys = false;
}

/// The sheet as the scene draws it.
pub(super) fn settings(cx: &Ctx) -> Settings {
    let (live, st) = (cx.live, cx.s);
    let section = st.sheet.section;
    let (subtitle, page) = match section {
        Section::Daemon => ("", Page::Daemon(daemon_rows(cx))),
        Section::Permissions => (
            "How long Claude waits for you, and which model it uses.",
            Page::Permissions(Box::new(permissions(live, st))),
        ),
        Section::Usage => ("", Page::Usage),
        Section::Cost => ("", Page::Cost),
    };
    Settings {
        nav: Section::ALL
            .iter()
            .map(|&x| {
                let row = NavRow {
                    glyph: x.glyph(),
                    label: s(x.label()),
                    count: None,
                    alert: false,
                    current: x == section,
                };
                (x, row)
            })
            .collect(),
        title: s(section.label()),
        subtitle: s(subtitle),
        page,
        keys: st.sheet.keys.then(keys_sheet),
    }
}

/// The Daemon page's card (menu.js 738-740): what the sidebar's daemon card sums up, in full.
fn daemon_rows(cx: &Ctx) -> Vec<(String, String)> {
    let live = cx.live;
    [
        (
            "Status",
            s(if live.connected { "Running" } else { "Stopped" }),
        ),
        ("Canvases and chats", daemon_counts(cx)),
        ("Socket", live.socket.clone()),
        ("Data", live.data_dir.clone()),
    ]
    .map(|(l, v)| (s(l), v))
    .into()
}

/// The Permissions page: the two live rows only. misc-7's other rows have no backend (SPEC §7.7:
/// never invented). The focus mark shows only while the keys are on the page.
fn permissions(live: &Live, st: &MenuState) -> Permissions {
    let on_page = st.sheet.zone == SheetZone::Page;
    let value = timeout_of(live);
    let editing = st.editing == Editing::Model;
    Permissions {
        timeout: SliderSetting {
            label: s("Approval timeout"),
            description: s("A pending request is denied when time runs out. 1 s to 24 h."),
            min: 1,
            // The track shows the first 10 minutes, longer when the value is past them.
            max: value.max(600) as u32,
            value: value as u32,
            unit: s("s"),
            focused: on_page && st.row == 0,
        },
        // No timeout action, per-tool timeouts, allow rules or toggles yet (H7b): the view skips
        // the empty ones.
        when_passes: DropdownSetting {
            label: String::new(),
            description: String::new(),
            value: String::new(),
        },
        model: Some(TextSetting {
            label: s("Model"),
            description: s("Passed to claude for every new turn. Global, not per branch."),
            value: if editing {
                st.text.clone()
            } else if let Some(i) = st.ui.model {
                // Picked in the dropdown: shown, not saved.
                s(MODELS[i])
            } else {
                live.model
                    .clone()
                    .filter(|m| !m.is_empty())
                    .unwrap_or_else(|| s("claude's default"))
            },
            editing,
            focused: on_page && st.row == 1,
            menu: st.ui.open.map(|cursor| drop_menu(&st.ui, cursor)),
        }),
        tool_timeouts: PairList {
            label: String::new(),
            rows: vec![],
            add: String::new(),
        },
        always_allow: PairList {
            label: String::new(),
            rows: vec![],
            add: String::new(),
        },
        toggles: vec![],
    }
}

/// menu.js `SETTINGS_KEYS`.
fn keys_sheet() -> KeysSheet {
    let group = |title: &str, rows: &[(&str, &str)]| KeyGroup {
        title: s(title),
        rows: rows.iter().map(|(k, d)| (s(k), s(d))).collect(),
    };
    KeysSheet {
        title: s("Keys: Settings"),
        groups: vec![
            group(
                "Sections",
                &[
                    ("j k", "Pick a section"),
                    ("l", "Into the page (Permissions)"),
                    ("c", "Cost: by canvas, section or model"),
                    ("esc", "Close settings"),
                ],
            ),
            group(
                "On a page",
                &[
                    ("j k", "Pick a setting"),
                    ("h l", "Shorter or longer timeout"),
                    ("\u{21b5}", "Open the choice; in Usage, fold or open"),
                    ("d d", "Remove an always-allowed tool"),
                    ("u", "Put it back"),
                    ("h l", "Usage: fold or open a provider"),
                    ("esc", "Back to the sections"),
                ],
            ),
            group(
                "Everywhere",
                &[
                    ("ctrl h", "Focus the sections"),
                    ("ctrl l", "Focus the page"),
                    ("?", "Show or hide these keys"),
                ],
            ),
        ],
    }
}

/// The rows of the open model dropdown.
pub(super) fn drop_menu(ui: &MenuUi, cursor: usize) -> DropMenu {
    DropMenu {
        rows: MODELS
            .iter()
            .enumerate()
            .map(|(i, o)| (s(o), ui.model == Some(i)))
            .collect(),
        cursor,
    }
}

/// ctrl-h and ctrl-l, caught before every other key while the sheet shows (menu.js `onKey`): the
/// keys go to the section list or the page. A page that has no rows stays where it is, and
/// ctrl-l on the page does nothing. Leaving the page drops what it had open (see
/// [`drop_open_controls`]).
pub(super) fn focus_sheet(st: &mut MenuState, page: bool) {
    if page {
        if st.sheet.section.has_rows() && st.sheet.zone != SheetZone::Page {
            st.sheet.zone = SheetZone::Page;
            st.row = 0;
        }
    } else {
        st.sheet.zone = SheetZone::Nav;
        drop_open_controls(st);
    }
}

/// Close the model dropdown and drop a half-typed model: what a key could still be going to
/// while the keys have moved elsewhere (to the section list, under the keys sheet).
pub(super) fn drop_open_controls(st: &mut MenuState) {
    st.ui.apply(UiAction::Close);
    if st.editing == Editing::Model {
        st.editing = Editing::None;
        st.text.clear();
    }
}

/// A key on the sheet (after an open dropdown or the model field took theirs).
pub(super) fn settings_key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    if key == "?" {
        st.sheet.keys = !st.sheet.keys;
        return None;
    }
    // The keys sheet takes every key; Esc closes it, not the sheet.
    if st.sheet.keys {
        if key == "escape" {
            st.sheet.keys = false;
        }
        return None;
    }
    match st.sheet.zone {
        SheetZone::Nav => {
            match key {
                "j" | "down" => st.sheet.section = st.sheet.section.moved(1),
                "k" | "up" => st.sheet.section = st.sheet.section.moved(-1),
                "l" | "right" | "enter" => focus_sheet(st, true),
                "escape" => close_settings(st),
                _ => {}
            }
            None
        }
        SheetZone::Page if key == "escape" => {
            focus_sheet(st, false);
            None
        }
        SheetZone::Page => permissions_key(st, live, key),
    }
}

/// A key on the Permissions page, the only one with rows.
fn permissions_key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    match key {
        "j" | "down" => {
            st.row = 1;
            None
        }
        "k" | "up" => {
            st.row = 0;
            None
        }
        "h" | "l" | "left" | "right" if st.row == 0 => {
            let v = timeout_of(live);
            let v = if matches!(key, "h" | "left") {
                v.saturating_sub(TIMEOUT_STEP).max(1)
            } else {
                (v + TIMEOUT_STEP).min(TIMEOUT_MAX)
            };
            Some(Action::Send(Call::SettingsSet {
                scope: s("global"),
                key: s("permission_timeout_secs"),
                value: json!(v),
            }))
        }
        "m" => {
            st.ui.apply(UiAction::Open);
            None
        }
        "enter" if st.row == 1 => {
            st.editing = Editing::Model;
            st.text = live.model.clone().unwrap_or_default();
            None
        }
        _ => None,
    }
}
