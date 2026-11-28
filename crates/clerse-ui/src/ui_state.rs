//! UI-only control state: the composer's popovers (model picker, attach menu) and the per-thread
//! choices they make. Pure (no gpui): the views keep one `Controls` and change it only through
//! `apply`, from keys and clicks alike.
//!
//! Nothing here reaches the daemon or is persisted. The model a thread "uses" is a label until
//! the picker is wired to `settings.set` (SPEC §7.7: today the model is one global setting).

use std::collections::HashMap;

use crate::scene::WinId;

/// The model picker's rows (owner's list; the daemon has no model list, SPEC §7.7).
pub const MODELS: [&str; 4] = ["Fable 5.2", "Opus 5.5", "Sonnet 5.5", "Haiku 5.5"];
/// The attach menu's rows: none has a backend yet (SPEC §7.7), so all are disabled.
pub const ATTACH: [&str; 3] = ["Attach a file", "Add a note", "Side question"];
pub const NOT_YET: &str = "not available yet";

/// Which popover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Model,
    Attach,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiAction {
    /// Open `menu` on thread `win` with the cursor on row `start`; the same one again closes it.
    Toggle(Menu, WinId, usize),
    Close,
    /// Cursor down (+) / up (-), clamped.
    Move(i32),
    /// Enter: choose the cursor row.
    Choose,
    /// A clicked row.
    Pick(usize),
    /// The composer's Continue (false) / Branch (true) for thread `win`.
    Branch(WinId, bool),
}

/// A click on a composer control (sending is not UI-only: the view handles it as Enter).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Attach,
    Model,
    /// Continue (0) / Branch (1).
    Segment(usize),
    /// A row of the open popover.
    Pick(usize),
    /// A click outside the open popover.
    Dismiss,
}

/// What one thread's full composer shows of this state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComposerView {
    pub model: String,
    pub branch: bool,
    /// The popover open on it: which one, its rows, the cursor row.
    pub menu: Option<(Menu, Vec<Row>, usize)>,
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
    /// Continue / Branch chosen per thread.
    branch: HashMap<WinId, bool>,
}

fn len(m: Menu) -> usize {
    match m {
        Menu::Model => MODELS.len(),
        Menu::Attach => ATTACH.len(),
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
                    let last = len(m) as i32 - 1;
                    self.cursor = (self.cursor as i32 + d).clamp(0, last) as usize;
                }
            }
            UiAction::Choose => self.apply(UiAction::Pick(self.cursor)),
            UiAction::Pick(i) => match self.open {
                Some((Menu::Model, w)) if i < MODELS.len() => {
                    self.model.insert(w, i);
                    self.open = None;
                }
                // Attach rows have no backend: choosing one does nothing (it stays open).
                _ => {}
            },
            UiAction::Branch(w, on) => {
                self.branch.insert(w, on);
            }
        }
    }

    /// The model label of thread `win`: its own choice, else `default` (the global setting).
    pub fn model_label(&self, win: WinId, default: &str) -> String {
        self.model
            .get(&win)
            .map_or_else(|| default.to_string(), |&i| MODELS[i].to_string())
    }

    /// Row of `MODELS` that thread `win` shows as chosen, if its label is one of them.
    pub fn model_row(&self, win: WinId, default: &str) -> Option<usize> {
        let label = self.model_label(win, default);
        MODELS.iter().position(|m| *m == label)
    }

    /// Continue / Branch for thread `win`; `default` is what the scene says.
    pub fn branch(&self, win: WinId, default: bool) -> bool {
        self.branch.get(&win).copied().unwrap_or(default)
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
            Hit::Segment(i) => UiAction::Branch(win, i == 1),
            Hit::Pick(i) => UiAction::Pick(i),
            Hit::Dismiss => UiAction::Close,
        }
    }

    /// Thread `win`'s composer: `default_model` / `default_branch` are what the scene says.
    pub fn composer(&self, win: WinId, default_model: &str, default_branch: bool) -> ComposerView {
        ComposerView {
            model: self.model_label(win, default_model),
            branch: self.branch(win, default_branch),
            menu: self.menu(win, default_model),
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
                MODELS
                    .iter()
                    .enumerate()
                    .map(|(i, &label)| Row {
                        label,
                        hint: None,
                        selected: chosen == Some(i),
                        disabled: false,
                    })
                    .collect()
            }
            Menu::Attach => ATTACH
                .iter()
                .map(|&label| Row {
                    label,
                    hint: Some(NOT_YET),
                    selected: false,
                    disabled: true,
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
        "enter" => Some(UiAction::Choose),
        "escape" => Some(UiAction::Close),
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
        for k in ["j", "j", "j", "enter"] {
            c.apply(popover_key(k).unwrap());
        }
        assert_eq!(c.open, None);
        assert_eq!(
            c.model_label(1, "Opus 5.5"),
            "Haiku 5.5",
            "clamped at the last row"
        );
        assert_eq!(c.model_label(2, "Opus 5.5"), "Opus 5.5");
        // A click picks too.
        c.apply(c.toggle_model(2, "default"));
        assert_eq!(c.cursor, 0, "an unknown default starts at the top");
        c.apply(UiAction::Pick(2));
        assert_eq!(c.model_label(2, "default"), "Sonnet 5.5");
    }

    #[test]
    fn attach_rows_are_disabled_and_choosing_one_does_nothing() {
        let mut c = Controls::default();
        c.apply(UiAction::Toggle(Menu::Attach, 1, 0));
        let (m, rows, _) = c.menu(1, "").unwrap();
        assert_eq!(m, Menu::Attach);
        assert!(rows.iter().all(|r| r.disabled && r.hint == Some(NOT_YET)));
        c.apply(UiAction::Move(1));
        c.apply(UiAction::Choose);
        assert_eq!(c.open, Some((Menu::Attach, 1)), "still open");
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
        assert_eq!(popover_key("h"), None, "other keys are swallowed");
    }

    #[test]
    fn continue_or_branch_is_per_thread() {
        let mut c = Controls::default();
        assert!(!c.branch(1, false));
        c.apply(c.hit(Hit::Segment(1), 1, ""));
        assert!(c.branch(1, false));
        assert!(!c.branch(2, false));
        assert!(c.composer(1, "", false).branch);
    }

    #[test]
    fn clicks_map_to_the_same_actions_as_keys() {
        let mut c = Controls::default();
        assert_eq!(
            c.hit(Hit::Model, 4, "Sonnet 5.5"),
            UiAction::Toggle(Menu::Model, 4, 2)
        );
        c.apply(c.hit(Hit::Attach, 4, ""));
        assert_eq!(
            c.composer(4, "x", false).menu.map(|m| m.0),
            Some(Menu::Attach)
        );
        assert_eq!(c.composer(5, "x", false).menu, None);
        c.apply(c.hit(Hit::Dismiss, 4, ""));
        assert_eq!(c.open, None);
    }
}
