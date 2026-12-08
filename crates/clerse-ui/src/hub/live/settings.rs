//! The settings sheet and its keys.

use super::*;

pub(super) fn timeout_of(live: &Live) -> u64 {
    live.timeout_secs
        .unwrap_or(TIMEOUT_DEFAULT)
        .clamp(1, TIMEOUT_MAX)
}

/// The settings sheet: the two live rows only. misc-7's other rows have no backend (SPEC §7.7:
/// never invented).
pub(super) fn settings(live: &Live, st: &MenuState) -> Settings {
    live_sheet(bare_settings(), live, st)
}

/// `base` with the live timeout and model rows.
pub(super) fn live_sheet(mut sheet: Settings, live: &Live, st: &MenuState) -> Settings {
    let value = timeout_of(live);
    sheet.subtitle = s("How long Claude waits for you, and which model it uses.");
    sheet.timeout = SliderSetting {
        label: s("Approval timeout"),
        description: s("A pending request is denied when time runs out. 1 s to 24 h."),
        min: 1,
        // The track shows the first 10 minutes, longer when the value is past them.
        max: value.max(600) as u32,
        value: value as u32,
        unit: s("s"),
        focused: st.row == 0,
    };
    let editing = st.editing == Editing::Model;
    sheet.model = Some(TextSetting {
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
        focused: st.row == 1,
        menu: match st.ui.open {
            Some((MenuKind::Model, cursor)) => Some(drop_menu(&st.ui, MenuKind::Model, cursor)),
            _ => None,
        },
    });
    sheet.saved_to = s("the daemon, global scope");
    sheet.hints = vec![
        hint("j k", "move"),
        hint("h l", "change"),
        hint("↵", "edit model"),
        hint("m", "model list"),
        hint("esc", "close"),
    ];
    sheet
}

/// The rows of the open dropdown `kind`.
pub(super) fn drop_menu(ui: &MenuUi, kind: MenuKind, cursor: usize) -> DropMenu {
    DropMenu {
        rows: options(kind)
            .iter()
            .enumerate()
            .map(|(i, o)| (s(o), ui.chosen(kind) == Some(i)))
            .collect(),
        cursor,
    }
}

/// The sheet without misc-7's sample rows: a Permissions page the two live rows fill in
/// ([`live_sheet`]). The view skips the empty dropdown, lists and toggles.
pub(super) fn bare_settings() -> Settings {
    let empty = |label: &str| PairList {
        label: String::new(),
        rows: vec![],
        add: s(label),
    };
    Settings {
        search_placeholder: s("Search settings"),
        nav: vec![NavRow {
            glyph: Glyph::Alert,
            label: s("Permissions"),
            count: None,
            alert: false,
            current: true,
        }],
        title: s("Permissions"),
        subtitle: String::new(),
        empty: false,
        timeout: SliderSetting {
            label: String::new(),
            description: String::new(),
            min: 1,
            max: 600,
            value: 60,
            unit: s("s"),
            focused: false,
        },
        when_passes: DropdownSetting {
            label: String::new(),
            description: String::new(),
            value: String::new(),
        },
        model: None,
        tool_timeouts: empty(""),
        always_allow: empty(""),
        toggles: vec![],
        saved_to: String::new(),
        hints: vec![],
    }
}

pub(super) fn settings_key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    match key {
        "escape" => {
            st.layer = Layer::None;
            st.row = 0;
            None
        }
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
            st.ui.apply(UiAction::Open(MenuKind::Model));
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
