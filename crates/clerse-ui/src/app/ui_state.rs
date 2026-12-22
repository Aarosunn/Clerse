//! UI-only control state: the composer's popovers (model picker, attach menu) and the per-thread
//! choices they make. Pure (no gpui): the views keep one `Controls` and change it only through
//! `apply`, from keys and clicks alike.
//!
//! Nothing here is persisted. A thread's choices (model, effort, permission mode) leave through
//! `Controls::options`, which the workbench hands to the model at send time: they ride the
//! turn (`turn.send`), and the daemon keeps them on the user node (ADR 0006).

use std::collections::{HashMap, HashSet};

use clerse_protocol::TurnOptions;

use crate::canvas::scene::WinId;

/// The model picker's rows (owner's list; the daemon has no model list).
pub const MODELS: [&str; 4] = ["Fable 5.2", "Opus 5.5", "Sonnet 5.5", "Haiku 5.5"];
/// What `--model` gets for each row of `MODELS`. UNVERIFIED: that every alias is one the CLI knows
/// ("fable" especially); an unknown one comes back as a typed API error on the turn.
pub const MODEL_ALIASES: [&str; 4] = ["fable", "opus", "sonnet", "haiku"];
/// The effort levels (owner's list), one `--effort` level each (`EFFORT_LEVELS`).
pub const EFFORTS: [&str; 5] = ["Low", "Medium", "High", "Extra high", "Max"];
pub const EFFORT_LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
const DEFAULT_EFFORT: usize = 2;
/// The model picker is one flat list of rows, drawn as two columns: the models then the "Effort"
/// row (the left column, `LEFT` rows), then the levels (the right column). The cursor and `Pick`
/// index that flat list.
pub const LEFT: usize = MODELS.len() + 1;
const EFFORT_ROW: usize = MODELS.len();
/// The `+` menu's rows (artifact `#pop-plus`), in order: the label and its small note.
/// `AttachRow` is what the workbench does for each.
pub const ATTACH: [(&str, &str); 4] = [
    ("Upload a file", "any folder"),
    ("Add an image", "or paste one"),
    ("New note", "in a View"),
    ("btw", "a side question"),
];
/// What picking a `+` row does (the workbench runs it: it needs the model and the window).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachRow {
    /// A file picker; images and text files become chips.
    File,
    /// The same picker; only images become chips.
    Image,
    /// A new empty note View linked to this chat.
    Note,
    /// The btw panel for this chat (a side question).
    SideQuestion,
}
const ATTACH_ROWS: [AttachRow; 4] = [
    AttachRow::File,
    AttachRow::Image,
    AttachRow::Note,
    AttachRow::SideQuestion,
];

/// Which popover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Model,
    Attach,
    /// The context breakdown (the meter's panel); its rows come from the scene.
    Context,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAction {
    /// Open `menu` on thread `win` with the cursor on row `start`; the same one again closes it.
    Toggle(Menu, WinId, usize),
    Close,
    /// Cursor down (+) / up (-), clamped to its column.
    Move(i32),
    /// Model picker: l (+1) from the Effort row steps into the levels, h (-1) back out.
    Side(i32),
    /// Esc: out of the levels back to the Effort row, else close.
    Back,
    /// Enter: choose the cursor row.
    Choose,
    /// A clicked row.
    Pick(usize),
}

/// A click on a composer control (sending is not UI-only: the view handles it as Enter).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Attach,
    Model,
    /// The context meter.
    Context,
    /// A row of the open popover.
    Pick(usize),
    /// A click outside the open popover.
    Dismiss,
}

/// What one thread's full composer shows of this state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComposerView {
    pub model: String,
    /// The effort level this thread sends with, if one was chosen or inherited ("High").
    pub effort: Option<String>,
    /// The popover open on it: which one, its rows, the cursor row.
    pub menu: Option<(Menu, Vec<Row>, usize)>,
    /// Names of the attachments the next message carries (mirrors `Model::attachments`).
    pub chips: Vec<String>,
    /// Cache-reset cue shown after a model/effort change until the next send (M63).
    pub cue: Option<String>,
    /// The `/` list over it (the workbench's `SlashMenu`), if open or showing a message.
    pub suggest: Option<crate::chat::slash::SuggestView>,
    /// `suggest` is the list that just closed, kept drawn while it folds away.
    pub suggest_closing: bool,
}

/// One popover row, as the view draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: &'static str,
    pub hint: Option<&'static str>,
    pub selected: bool,
    pub disabled: bool,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Controls {
    /// The open popover and the thread whose composer it belongs to.
    pub open: Option<(Menu, WinId)>,
    pub cursor: usize,
    /// Index into `MODELS` chosen per thread.
    model: HashMap<WinId, usize>,
    /// Index into `EFFORTS` chosen per thread (default High).
    effort: HashMap<WinId, usize>,
    /// Windows showing the cache-reset cue until their next send (M63).
    cache_reset: HashSet<WinId>,
    /// Attachment chip names, set by the workbench from the model before it draws.
    pub chips: Vec<String>,
}

fn len(m: Menu) -> usize {
    match m {
        Menu::Model => LEFT + EFFORTS.len(),
        Menu::Attach => ATTACH.len(),
        Menu::Context => 1,
    }
}

impl Controls {
    pub fn apply(&mut self, a: UiAction) {
        match a {
            UiAction::Toggle(m, w, _) if self.open == Some((m, w)) => self.open = None,
            UiAction::Toggle(m, w, start) => {
                self.open = Some((m, w));
                self.cursor = start.min(len(m) - 1);
            }
            UiAction::Close => self.open = None,
            UiAction::Move(d) => {
                if let Some((m, _)) = self.open {
                    // The picker's two columns are separate lists for j / k.
                    let (first, end) = match m {
                        Menu::Model if self.cursor >= LEFT => (LEFT, len(m)),
                        Menu::Model => (0, LEFT),
                        Menu::Attach | Menu::Context => (0, len(m)),
                    };
                    self.cursor =
                        (self.cursor as i32 + d).clamp(first as i32, end as i32 - 1) as usize;
                }
            }
            UiAction::Side(d) => {
                if let Some((Menu::Model, w)) = self.open {
                    if d > 0 && self.cursor == EFFORT_ROW {
                        self.cursor = LEFT + self.effort_row(w);
                    } else if d < 0 && self.cursor >= LEFT {
                        self.cursor = EFFORT_ROW;
                    }
                }
            }
            UiAction::Back => match self.open {
                Some((Menu::Model, _)) if self.cursor >= LEFT => self.cursor = EFFORT_ROW,
                _ => self.open = None,
            },
            UiAction::Choose => self.apply(UiAction::Pick(self.cursor)),
            UiAction::Pick(i) => match self.open {
                Some((Menu::Model, w)) if i < MODELS.len() => {
                    self.model.insert(w, i);
                    self.open = None;
                }
                // The Effort row opens its levels; a level is chosen.
                Some((Menu::Model, w)) if i == EFFORT_ROW => {
                    self.cursor = LEFT + self.effort_row(w)
                }
                Some((Menu::Model, w)) if i < LEFT + EFFORTS.len() => {
                    self.effort.insert(w, i - LEFT);
                    self.open = None;
                }
                // Attach rows are run by the workbench (`attach_pick`), not here.
                _ => {}
            },
        }
    }

    /// The attach row action `a` picks, if the attach menu is open and `a` picks a row. The caller
    /// closes the menu and runs the row.
    pub fn attach_pick(&self, a: UiAction) -> Option<AttachRow> {
        let (Menu::Attach, _) = self.open? else {
            return None;
        };
        let i = match a {
            UiAction::Pick(i) => i,
            UiAction::Choose => self.cursor,
            _ => return None,
        };
        ATTACH_ROWS.get(i).copied()
    }

    /// Drop per-window choices for windows that no longer exist.
    pub fn retain(&mut self, mut keep: impl FnMut(WinId) -> bool) {
        self.model.retain(|&w, _| keep(w));
        self.effort.retain(|&w, _| keep(w));
        self.cache_reset.retain(|&w| keep(w));
    }

    /// Mark or clear the cache-reset cue for `win` (M63).
    pub fn set_cache_reset(&mut self, win: WinId, on: bool) {
        if on {
            self.cache_reset.insert(win);
        } else {
            self.cache_reset.remove(&win);
        }
    }

    /// What thread `win` sends with its next turn: only what the user (or `seed`) chose, so an
    /// untouched thread sends nothing and the daemon's defaults apply.
    pub fn options(&self, win: WinId) -> TurnOptions {
        TurnOptions {
            account_id: None,
            model: self.model.get(&win).map(|&i| MODEL_ALIASES[i].to_string()),
            effort: self.effort.get(&win).map(|&i| EFFORT_LEVELS[i].to_string()),
            // The mode is the daemon's per window (`chat.set_mode`), never a per-turn override.
            permission_mode: None,
        }
    }

    /// First sight of thread `win`: show (and so resend) the choice its nearest ancestor turn
    /// carried (ADR 0006: a fork inherits). A thread that already has a choice is left alone.
    pub fn seed(&mut self, win: WinId, inherited: &TurnOptions) {
        if self.model.contains_key(&win) || self.effort.contains_key(&win) {
            return;
        }
        if let Some(i) = inherited
            .model
            .as_deref()
            .and_then(|m| MODEL_ALIASES.iter().position(|a| *a == m))
        {
            self.model.insert(win, i);
        }
        if let Some(i) = inherited
            .effort
            .as_deref()
            .and_then(|e| EFFORT_LEVELS.iter().position(|l| *l == e))
        {
            self.effort.insert(win, i);
        }
    }

    /// The model label of thread `win`: its own choice, else `default` (the global setting).
    pub fn model_label(&self, win: WinId, default: &str) -> String {
        self.model
            .get(&win)
            .map_or_else(|| default.to_string(), |&i| MODELS[i].to_string())
    }

    /// Index into `EFFORTS` that thread `win` shows as chosen.
    pub fn effort_row(&self, win: WinId) -> usize {
        self.effort.get(&win).copied().unwrap_or(DEFAULT_EFFORT)
    }

    /// Row of `MODELS` that thread `win` shows as chosen, if its label is one of them.
    pub fn model_row(&self, win: WinId, default: &str) -> Option<usize> {
        let label = self.model_label(win, default);
        MODELS.iter().position(|m| *m == label)
    }

    /// Open the model picker on `win` (cursor on its current model), or close it.
    pub fn toggle_model(&self, win: WinId, default: &str) -> UiAction {
        UiAction::Toggle(Menu::Model, win, self.model_row(win, default).unwrap_or(0))
    }

    /// The action a composer click on thread `win` asks for.
    pub fn hit(&self, h: Hit, win: WinId, default_model: &str) -> UiAction {
        match h {
            Hit::Attach => UiAction::Toggle(Menu::Attach, win, 0),
            Hit::Model => self.toggle_model(win, default_model),
            Hit::Context => UiAction::Toggle(Menu::Context, win, 0),
            Hit::Pick(i) => UiAction::Pick(i),
            Hit::Dismiss => UiAction::Close,
        }
    }

    /// Thread `win`'s composer: `default_model` is what the scene says.
    pub fn composer(&self, win: WinId, default_model: &str) -> ComposerView {
        ComposerView {
            model: self.model_label(win, default_model),
            effort: self.effort.get(&win).map(|&i| EFFORTS[i].to_string()),
            menu: self.menu(win, default_model),
            chips: self.chips.clone(),
            cue: self
                .cache_reset
                .contains(&win)
                .then(|| crate::chat::CACHE_RESET_CUE.to_string()),
            suggest: None,
            suggest_closing: false,
        }
    }

    /// The open popover on `win`, if any: which one, its rows and the cursor row.
    pub fn menu(&self, win: WinId, default_model: &str) -> Option<(Menu, Vec<Row>, usize)> {
        let (m, w) = self.open?;
        if w != win {
            return None;
        }
        let rows = match m {
            Menu::Model => {
                let chosen = self.model_row(win, default_model);
                let row = |label, hint, selected| Row {
                    label,
                    hint,
                    selected,
                    disabled: false,
                };
                let mut rows: Vec<Row> = MODELS
                    .iter()
                    .enumerate()
                    .map(|(i, &label)| row(label, None, chosen == Some(i)))
                    .collect();
                // Only what was chosen (or inherited) is shown as set: an untouched thread sends no
                // `--effort`, so the CLI's own default runs.
                let set = self.effort.get(&win).copied();
                rows.push(row(
                    "Effort",
                    Some(set.map_or("default", |i| EFFORTS[i])),
                    false,
                ));
                rows.extend(
                    EFFORTS
                        .iter()
                        .enumerate()
                        .map(|(i, &label)| row(label, None, set == Some(i))),
                );
                rows
            }
            // Display-only: the view fills the rows from the scene's breakdown.
            Menu::Context => vec![],
            Menu::Attach => ATTACH
                .iter()
                .map(|&(label, note)| Row {
                    label,
                    hint: Some(note),
                    selected: false,
                    disabled: false,
                })
                .collect(),
        };
        Some((m, rows, self.cursor))
    }
}

/// While a popover is open it owns the keys: what `key` does there. Every other key is swallowed
/// (`None`), so no canvas key fires under an open popover.
pub fn popover_key(key: &str) -> Option<UiAction> {
    match key {
        "j" | "down" => Some(UiAction::Move(1)),
        "k" | "up" => Some(UiAction::Move(-1)),
        "l" | "right" => Some(UiAction::Side(1)),
        "h" | "left" => Some(UiAction::Side(-1)),
        "enter" => Some(UiAction::Choose),
        "escape" => Some(UiAction::Back),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_picker_changes_one_threads_label() {
        let mut c = Controls::default();
        assert_eq!(c.model_label(1, "Opus 5.5"), "Opus 5.5");
        // Opens on the current model.
        c.apply(c.toggle_model(1, "Opus 5.5"));
        assert_eq!(c.open, Some((Menu::Model, 1)));
        assert_eq!(c.cursor, 1);
        let (_, rows, _) = c.menu(1, "Opus 5.5").unwrap();
        assert!(rows[1].selected && !rows[0].selected);
        assert_eq!(c.menu(2, "Opus 5.5"), None, "only on its own thread");
        // j j Enter: Haiku for thread 1 only; the popover closes.
        for k in ["j", "j", "enter"] {
            c.apply(popover_key(k).unwrap());
        }
        assert_eq!(c.open, None);
        assert_eq!(c.model_label(1, "Opus 5.5"), "Haiku 5.5");
        assert_eq!(c.model_label(2, "Opus 5.5"), "Opus 5.5");
        // A click picks too.
        c.apply(c.toggle_model(2, "default"));
        assert_eq!(c.cursor, 0, "an unknown default starts at the top");
        c.apply(UiAction::Pick(2));
        assert_eq!(c.model_label(2, "default"), "Sonnet 5.5");
    }

    #[test]
    fn the_effort_levels_are_a_second_column_h_and_l_move_between() {
        let mut c = Controls::default();
        c.apply(c.toggle_model(1, "Opus 5.5"));
        let (_, rows, _) = c.menu(1, "Opus 5.5").unwrap();
        assert_eq!(rows.len(), LEFT + EFFORTS.len());
        assert_eq!(
            (rows[EFFORT_ROW].label, rows[EFFORT_ROW].hint),
            ("Effort", Some("default"))
        );
        // The cursor still lands on High when stepping in (the usual level), but none is lit.
        assert!(!rows[LEFT + 2].selected);
        let key = |c: &mut Controls, k| c.apply(popover_key(k).unwrap());
        // j stops at the Effort row; l there steps in on the chosen level, and j / k stay in it.
        for _ in 0..9 {
            key(&mut c, "j");
        }
        assert_eq!(c.cursor, EFFORT_ROW);
        key(&mut c, "h");
        assert_eq!(c.cursor, EFFORT_ROW, "h in the left column does nothing");
        key(&mut c, "l");
        assert_eq!(c.cursor, LEFT + 2);
        for _ in 0..9 {
            key(&mut c, "k");
        }
        assert_eq!(c.cursor, LEFT, "k stays in the levels");
        // Esc steps back out first, then closes.
        key(&mut c, "escape");
        assert_eq!((c.open.is_some(), c.cursor), (true, EFFORT_ROW));
        // Enter on Effort steps in too; Enter on a level picks it for this thread only.
        key(&mut c, "enter");
        key(&mut c, "j");
        key(&mut c, "j");
        key(&mut c, "enter");
        assert_eq!((c.open, c.effort_row(1), c.effort_row(2)), (None, 4, 2));
        assert_eq!(
            c.model_label(1, "Opus 5.5"),
            "Opus 5.5",
            "the model is untouched"
        );
        // A click on a level picks it; Esc with the picker on its models closes it.
        c.apply(c.toggle_model(1, "Opus 5.5"));
        c.apply(UiAction::Pick(LEFT));
        assert_eq!((c.open, c.effort_row(1)), (None, 0));
        c.apply(c.toggle_model(1, "Opus 5.5"));
        key(&mut c, "escape");
        assert_eq!(c.open, None);
    }

    #[test]
    fn choices_leave_as_turn_options_only_once_made_and_forks_are_seeded_and_never_carry_a_mode() {
        let mut c = Controls::default();
        assert_eq!(
            c.options(1),
            TurnOptions::default(),
            "untouched sends nothing"
        );
        // Haiku (row 3), Max (level 4).
        c.apply(c.toggle_model(1, "x"));
        c.apply(UiAction::Pick(3));
        c.apply(c.toggle_model(1, "x"));
        c.apply(UiAction::Pick(LEFT + 4));
        assert_eq!(
            c.options(1),
            TurnOptions {
                account_id: None,
                model: Some("haiku".into()),
                effort: Some("max".into()),
                permission_mode: None,
            }
        );
        // Another thread is untouched, then seeded from an ancestor's turn; a chosen one is not.
        assert_eq!(c.options(2), TurnOptions::default());
        let inherited = TurnOptions {
            account_id: None,
            model: Some("opus".into()),
            effort: Some("low".into()),
            permission_mode: None,
        };
        c.seed(2, &inherited);
        assert_eq!(c.options(2), inherited);
        assert_eq!(c.model_label(2, "x"), "Opus 5.5");
        assert_eq!(c.effort_row(2), 0);
        c.seed(1, &inherited);
        assert_eq!(c.options(1).model.as_deref(), Some("haiku"));
        // A model the picker has no row for seeds nothing.
        c.seed(
            3,
            &TurnOptions {
                account_id: None,
                model: Some("claude-x".into()),
                ..Default::default()
            },
        );
        assert_eq!(c.options(3), TurnOptions::default());
        // An old turn's per-turn mode is not resent: the window's stored mode is the daemon's.
        c.seed(
            4,
            &TurnOptions {
                account_id: None,
                model: Some("opus".into()),
                permission_mode: Some(clerse_protocol::PermissionMode::Bypass),
                ..Default::default()
            },
        );
        assert_eq!(c.options(4).permission_mode, None);
    }

    #[test]
    fn the_context_panel_is_one_display_row_popover() {
        let mut c = Controls::default();
        c.apply(c.hit(Hit::Context, 1, "x"));
        assert_eq!(c.open, Some((Menu::Context, 1)));
        let (m, rows, _) = c.menu(1, "x").unwrap();
        assert!(m == Menu::Context && rows.is_empty());
        c.apply(popover_key("escape").unwrap());
        assert_eq!(c.open, None);
    }

    #[test]
    fn effort_says_default_until_one_is_chosen() {
        // An untouched thread sends no --effort, so it must not show "High".
        let mut c = Controls::default();
        c.apply(UiAction::Toggle(Menu::Model, 1, 0));
        let (_, rows, _) = c.menu(1, "").unwrap();
        assert_eq!(rows[EFFORT_ROW].hint, Some("default"));
        assert!(rows[LEFT..].iter().all(|r| !r.selected), "no level lit");
        assert_eq!(c.options(1).effort, None);
        // Choosing a level shows it and sends it.
        c.apply(UiAction::Pick(LEFT + 3));
        c.apply(UiAction::Toggle(Menu::Model, 1, 0));
        let (_, rows, _) = c.menu(1, "").unwrap();
        assert_eq!(rows[EFFORT_ROW].hint, Some("Extra high"));
        assert!(rows[LEFT + 3].selected);
        assert_eq!(c.options(1).effort.as_deref(), Some("xhigh"));
    }

    #[test]
    fn plus_rows_are_the_artifacts_four_with_their_notes_and_picking_one_names_its_action() {
        let mut c = Controls::default();
        c.apply(UiAction::Toggle(Menu::Attach, 1, 0));
        let (m, rows, _) = c.menu(1, "").unwrap();
        assert_eq!(m, Menu::Attach);
        let shown: Vec<_> = rows.iter().map(|r| (r.label, r.hint.unwrap())).collect();
        assert_eq!(
            shown,
            [
                ("Upload a file", "any folder"),
                ("Add an image", "or paste one"),
                ("New note", "in a View"),
                ("btw", "a side question"),
            ]
        );
        assert!(rows.iter().all(|r| !r.disabled));
        assert_eq!(c.attach_pick(UiAction::Pick(1)), Some(AttachRow::Image));
        assert_eq!(c.attach_pick(UiAction::Pick(2)), Some(AttachRow::Note));
        assert_eq!(c.attach_pick(UiAction::Pick(9)), None);
        c.apply(UiAction::Move(3));
        assert_eq!(
            c.attach_pick(UiAction::Choose),
            Some(AttachRow::SideQuestion)
        );
        assert_eq!(c.attach_pick(UiAction::Move(1)), None);
        // Not while another popover is open.
        c.apply(UiAction::Toggle(Menu::Model, 1, 0));
        assert_eq!(c.attach_pick(UiAction::Pick(0)), None);
        c.apply(popover_key("escape").unwrap());
        assert_eq!(c.open, None);
    }

    #[test]
    fn toggling_the_open_popover_closes_it_and_another_replaces_it() {
        let mut c = Controls::default();
        c.apply(UiAction::Toggle(Menu::Attach, 1, 0));
        c.apply(UiAction::Toggle(Menu::Attach, 1, 0));
        assert_eq!(c.open, None);
        c.apply(UiAction::Toggle(Menu::Attach, 1, 0));
        c.apply(UiAction::Toggle(Menu::Model, 1, 3));
        assert_eq!((c.open, c.cursor), (Some((Menu::Model, 1)), 3));
        assert_eq!(popover_key("x"), None, "other keys are swallowed");
    }

    #[test]
    fn clicks_map_to_the_same_actions_as_keys() {
        let mut c = Controls::default();
        assert_eq!(
            c.hit(Hit::Model, 4, "Sonnet 5.5"),
            UiAction::Toggle(Menu::Model, 4, 2)
        );
        c.apply(c.hit(Hit::Attach, 4, ""));
        assert_eq!(c.composer(4, "x").menu.map(|m| m.0), Some(Menu::Attach));
        assert_eq!(c.composer(5, "x").menu, None);
        c.apply(c.hit(Hit::Dismiss, 4, ""));
        assert_eq!(c.open, None);
    }

    #[test]
    fn retain_drops_closed_or_deleted_windows() {
        let mut c = Controls::default();
        c.apply(UiAction::Toggle(Menu::Model, 1, 0));
        c.apply(UiAction::Pick(0));
        c.apply(UiAction::Toggle(Menu::Model, 2, 0));
        c.apply(UiAction::Pick(1));
        c.set_cache_reset(1, true);
        c.set_cache_reset(2, true);
        c.retain(|w| w == 2);
        assert_eq!(c.options(1).model, None);
        assert_eq!(c.options(2).model.as_deref(), Some(MODEL_ALIASES[1]));
        assert_eq!(c.composer(1, "default").cue, None);
        assert!(c.composer(2, "default").cue.is_some());
    }
}
