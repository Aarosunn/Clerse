//! UI-only control state: the composer's popovers (model picker: `picker`; attach menu) and the
//! per-thread choices they make. Pure (no gpui): the views keep one `Controls` and change it only through
//! `apply`, from keys and clicks alike.
//!
//! Nothing here is persisted. A thread's choices (account, model, effort) leave through
//! `Controls::options`, which the workbench hands to the model at send time: they ride the
//! turn (`turn.send`), and the daemon keeps them on the user node (ADR 0006).

use std::collections::{HashMap, HashSet};

use clerse_protocol::{Account, TurnOptions};
use clerse_theme::components::{FileChip, PickAt, PickerView};

use super::picker::{self, Now, Own, Picker};
use crate::canvas::scene::WinId;
use crate::derive::{Lack, effort_label, lacks, not_with};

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiAction {
    /// Open `menu` (a list, not the model picker) on thread `win`; the same one again closes it.
    Toggle(Menu, WinId),
    /// Open the model picker on thread `win`, which runs on `own` while nothing was picked; again
    /// closes it. `levels`: with the cursor in the levels.
    TogglePicker {
        win: WinId,
        own: Own,
        levels: bool,
    },
    Close,
    /// Cursor down (+) / up (-) in its list or column.
    Move(i32),
    /// Model picker: a column right (+1) or left (-1).
    Side(i32),
    /// Esc: out of the levels back to the Effort row, else close.
    Back,
    /// Enter: choose the cursor row.
    Choose,
    /// A clicked row of a list.
    Pick(usize),
    /// A clicked row of the model picker.
    PickRow(PickAt),
    /// The pointer came onto a row of the model picker.
    Point(PickAt),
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
    /// A row of the open model picker: clicked, or under the pointer.
    PickRow(PickAt),
    Point(PickAt),
    /// A click outside the open popover.
    Dismiss,
}

/// What one thread's full composer shows of this state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComposerView {
    pub model: String,
    /// The effort level this thread sends with, if one was chosen or inherited ("High").
    pub effort: Option<String>,
    /// The list open on it: which one, its rows, the cursor row.
    pub menu: Option<(Menu, Vec<Row>, Option<usize>)>,
    /// The model picker open on it.
    pub picker: Option<PickerView>,
    /// The attachments the next message carries (mirrors `Model::attachments`).
    pub chips: Vec<FileChip>,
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

/// What was picked in the windows of a workspace that is not open, and what their boxes say of it.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Picks {
    choice: HashMap<WinId, TurnOptions>,
    cache_reset: HashSet<WinId>,
    bypass_off: HashSet<WinId>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Controls {
    /// The open popover and the thread whose composer it belongs to.
    pub open: Option<(Menu, WinId)>,
    /// The row the keys are on: none in a list the pointer opened, until an arrow key.
    pub cursor: Option<usize>,
    /// While `open` is the model picker.
    picker: Option<Picker>,
    /// Every account with its models, as the daemon lists them ([`Controls::set_accounts`]).
    accounts: Vec<Account>,
    /// What was picked (or inherited) per thread, by id: a list can change under it.
    choice: HashMap<WinId, TurnOptions>,
    /// Windows showing the cache-reset cue until their next send (M63).
    cache_reset: HashSet<WinId>,
    /// Threads whose Bypass ended with the pick of another CLI: said until their next send, or
    /// until the user picks a mode.
    bypass_off: HashSet<WinId>,
    /// The attachment chips, set by the workbench from the model before it draws.
    pub chips: Vec<FileChip>,
}

fn len(m: Menu) -> usize {
    match m {
        Menu::Attach => ATTACH.len(),
        Menu::Model | Menu::Context => 1,
    }
}

impl Controls {
    pub fn apply(&mut self, a: UiAction) {
        match a {
            UiAction::Toggle(m, w) if self.open == Some((m, w)) => self.close(),
            UiAction::Toggle(m, w) => {
                self.close();
                self.open = Some((m, w));
                self.cursor = None;
            }
            UiAction::TogglePicker { win, own, levels } => {
                let again = self.open == Some((Menu::Model, win));
                self.close();
                if !again {
                    let choice = self.choice.get(&win);
                    self.picker = Picker::open(&self.accounts, own, choice, levels);
                    self.open = self.picker.is_some().then_some((Menu::Model, win));
                }
            }
            UiAction::Close => self.close(),
            _ => match self.open {
                Some((Menu::Model, w)) => self.picker_step(w, a),
                Some((m, _)) => match a {
                    UiAction::Move(d) => {
                        let last = len(m) as i32 - 1;
                        // From outside the list a step down is onto its first row.
                        let at = match self.cursor {
                            Some(i) => i as i32 + d,
                            None if d < 0 => last,
                            None => d - 1,
                        };
                        self.cursor = Some(at.clamp(0, last) as usize);
                    }
                    UiAction::Back => self.close(),
                    // Attach rows are run by the workbench (`attach_pick`), not here.
                    _ => {}
                },
                None => {}
            },
        }
    }

    fn close(&mut self) {
        self.open = None;
        self.picker = None;
    }

    /// `a` in the picker open on thread `win`.
    fn picker_step(&mut self, win: WinId, a: UiAction) {
        let Some(p) = &mut self.picker else {
            return;
        };
        let old = self.choice.get(&win);
        let chosen = match a {
            UiAction::PickRow(at) => p.pick(at, &self.accounts, old),
            UiAction::Choose => p.enter(&self.accounts, old),
            UiAction::Point(at) => return p.point(at),
            UiAction::Move(d) => return p.step(d),
            UiAction::Side(d) => return p.side(d),
            UiAction::Back => {
                if !p.back() {
                    self.close();
                }
                return;
            }
            _ => return,
        };
        if let Some(options) = chosen {
            self.choice.insert(win, options);
            self.close();
        }
    }

    /// The accounts as the daemon has them now. An open picker follows them.
    pub fn set_accounts(&mut self, accounts: &[Account]) {
        if self.accounts == accounts {
            return;
        }
        let old = std::mem::replace(&mut self.accounts, accounts.to_vec());
        if accounts.is_empty() && self.picker.is_some() {
            self.close();
        }
        if let (Some(p), Some((_, w))) = (&mut self.picker, self.open) {
            p.follow(&old, accounts, self.choice.get(&w));
        }
    }

    /// The attach row action `a` picks, if the attach menu is open and `a` picks a row. The caller
    /// closes the menu and runs the row.
    pub fn attach_pick(&self, a: &UiAction) -> Option<AttachRow> {
        let (Menu::Attach, _) = self.open? else {
            return None;
        };
        let i = match a {
            UiAction::Pick(i) => *i,
            UiAction::Choose => self.cursor?,
            _ => return None,
        };
        ATTACH_ROWS.get(i).copied()
    }

    /// Another workspace opens, in which `there` was picked: the picks of the one that is left.
    pub fn change_picks(&mut self, there: Picks) -> Picks {
        Picks {
            choice: std::mem::replace(&mut self.choice, there.choice),
            cache_reset: std::mem::replace(&mut self.cache_reset, there.cache_reset),
            bypass_off: std::mem::replace(&mut self.bypass_off, there.bypass_off),
        }
    }

    /// Drop per-window choices for windows that no longer exist.
    pub fn retain(&mut self, mut keep: impl FnMut(WinId) -> bool) {
        self.choice.retain(|&w, _| keep(w));
        self.cache_reset.retain(|&w| keep(w));
        self.bypass_off.retain(|&w| keep(w));
    }

    pub fn set_bypass_off(&mut self, win: WinId, on: bool) {
        if on {
            self.bypass_off.insert(win);
        } else {
            self.bypass_off.remove(&win);
        }
    }

    /// The next message of `win` went out: what the box said about it is over.
    pub fn sent(&mut self, win: WinId) {
        self.set_cache_reset(win, false);
        self.set_bypass_off(win, false);
    }

    /// What the box of `win` says about its next message.
    fn cue(&self, win: WinId, own: &Own) -> Option<String> {
        let bypass = self.bypass_off.contains(&win).then(|| {
            match crate::chat::mode::Modes::of(&self.accounts, self.now(win, own).account).bypass {
                true => crate::chat::BYPASS_OFF_CUE,
                false => crate::chat::NO_BYPASS_CUE,
            }
        });
        let reset = (self.cache_reset.contains(&win)).then_some(crate::chat::CACHE_RESET_CUE);
        let cues: Vec<&str> = bypass.into_iter().chain(reset).collect();
        (!cues.is_empty()).then(|| cues.join(" \u{b7} "))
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
        self.choice.get(&win).cloned().unwrap_or_default()
    }

    /// Something was picked or inherited for thread `win`.
    pub fn chosen(&self, win: WinId) -> bool {
        self.choice.contains_key(&win)
    }

    /// First sight of thread `win`: show (and so resend) the choice its nearest ancestor turn
    /// carried (ADR 0006: a fork inherits). A thread that already has a choice is left alone.
    pub fn seed(&mut self, win: WinId, inherited: TurnOptions) {
        if !self.chosen(win) && inherited != TurnOptions::default() {
            self.choice.insert(win, inherited);
        }
    }

    /// What thread `win`'s next turn runs on; `own`: what it runs on unless something was picked.
    pub fn now(&self, win: WinId, own: &Own) -> Now {
        Now::of(&self.accounts, own, self.choice.get(&win))
    }

    /// The thread the picker is open on, and what that runs on unless something was picked.
    pub fn picking(&self) -> Option<(WinId, &Own)> {
        let (_, w) = self.open?;
        Some((w, &self.picker.as_ref()?.own))
    }

    /// The open model picker, as it is drawn.
    pub fn picker(&self) -> Option<PickerView> {
        self.picker.as_ref().map(Picker::view)
    }

    /// The model label of thread `win`.
    pub fn model_label(&self, win: WinId, own: Own) -> String {
        picker::label(&self.accounts, own, self.choice.get(&win))
    }

    /// The action a composer click on thread `win` asks for.
    pub fn hit(&self, h: Hit, win: WinId, own: Own) -> UiAction {
        match h {
            Hit::Attach => UiAction::Toggle(Menu::Attach, win),
            Hit::Model => UiAction::TogglePicker {
                win,
                own,
                levels: false,
            },
            Hit::Context => UiAction::Toggle(Menu::Context, win),
            Hit::Pick(i) => UiAction::Pick(i),
            Hit::PickRow(at) => UiAction::PickRow(at),
            Hit::Point(at) => UiAction::Point(at),
            Hit::Dismiss => UiAction::Close,
        }
    }

    /// Thread `win`'s composer.
    pub fn composer(&self, win: WinId, own: Own) -> ComposerView {
        let menu = self.menu(win, &own);
        let effort = self.choice.get(&win).and_then(|c| c.effort.as_deref());
        let cue = self.cue(win, &own);
        ComposerView {
            model: self.model_label(win, own),
            effort: effort.map(effort_label),
            menu,
            picker: self
                .picker()
                .filter(|_| self.open == Some((Menu::Model, win))),
            chips: self.chips.clone(),
            cue,
            suggest: None,
            suggest_closing: false,
        }
    }

    /// The list open on `win`, if any: which one, its rows and the cursor row. What the chat's CLI
    /// does not have is dim and says so: a side question is about what was said, on `own`'s account,
    /// an image goes with the next message.
    pub fn menu(&self, win: WinId, own: &Own) -> Option<(Menu, Vec<Row>, Option<usize>)> {
        let (m, w) = self.open?;
        if w != win {
            return None;
        }
        let rows = match m {
            Menu::Model => return None,
            // Display-only: the view fills the rows from the scene's breakdown.
            Menu::Context => vec![],
            Menu::Attach => (ATTACH.iter().zip(ATTACH_ROWS))
                .map(|(&(label, note), row)| {
                    let lack = match row {
                        AttachRow::File | AttachRow::Note => None,
                        AttachRow::Image => Some((self.now(win, own).account, Lack::Images)),
                        AttachRow::SideQuestion => Some((own.account, Lack::Asides)),
                    };
                    let lack = lack.filter(|(a, what)| lacks(&self.accounts, *a, *what).is_some());
                    let driver = |id| self.accounts.iter().find(|a| a.id == id).map(|a| a.driver);
                    Row {
                        label,
                        hint: Some(lack.and_then(|(a, _)| driver(a)).map_or(note, not_with)),
                        selected: false,
                        disabled: lack.is_some(),
                    }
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
    use crate::fixtures::accounts;

    /// Controls that know the page's four accounts.
    fn controls() -> Controls {
        let mut c = Controls::default();
        c.set_accounts(&accounts());
        c
    }

    fn own(label: &str) -> Own {
        Own::first(label)
    }

    /// Open the picker on `win`, which runs on `label` of account 1 until something is picked.
    fn open(c: &mut Controls, win: WinId, label: &str) {
        c.apply(c.hit(Hit::Model, win, own(label)));
        assert_eq!(c.open, Some((Menu::Model, win)));
    }

    fn key(c: &mut Controls, k: &str) {
        c.apply(popover_key(k).unwrap());
    }

    fn keys(c: &mut Controls, ks: &str) {
        ks.split(' ').for_each(|k| key(c, k));
    }

    /// The open picker: (the account shown, the cursor).
    fn at(c: &Controls) -> (usize, PickAt) {
        let v = c.picker().expect("the picker is open");
        (v.shown, v.cursor)
    }

    fn picked(account: i64, model: &str, effort: Option<&str>) -> TurnOptions {
        TurnOptions {
            account_id: Some(account),
            model: Some(model.into()),
            effort: effort.map(Into::into),
        }
    }

    use PickAt::{Account as Acct, Effort, Level, Model as Mod};

    #[test]
    fn the_picker_opens_on_the_chats_model_and_a_pick_is_that_chats_alone() {
        let mut c = controls();
        assert_eq!(c.model_label(1, own("Opus 5.5")), "Opus 5.5");
        open(&mut c, 1, "Opus 5.5");
        assert_eq!(at(&c), (0, Mod(1)));
        let v = c.composer(1, own("Opus 5.5")).picker.unwrap();
        assert_eq!((v.rows.account, v.rows.model), (Some(0), Some(1)));
        assert_eq!(c.composer(2, own("Opus 5.5")).picker, None);
        keys(&mut c, "j j enter");
        assert_eq!(c.open, None);
        assert_eq!(c.options(1), picked(1, "haiku", None));
        assert_eq!(c.model_label(1, own("Opus 5.5")), "Haiku 5.5");
        assert_eq!(
            c.options(2),
            TurnOptions::default(),
            "untouched sends nothing"
        );
        // A click picks too; a model no account lists starts at the top.
        open(&mut c, 2, "Model");
        assert_eq!(at(&c), (0, Mod(0)));
        c.apply(UiAction::PickRow(Mod(2)));
        assert_eq!(c.model_label(2, own("Model")), "Sonnet 5.5");
        // The label again closes it.
        open(&mut c, 2, "Model");
        c.apply(c.hit(Hit::Model, 2, own("Model")));
        assert_eq!((c.open, c.composer(2, own("")).picker), (None, None));
    }

    #[test]
    fn a_click_on_an_account_shows_its_models_and_chooses_nothing() {
        let mut c = controls();
        open(&mut c, 1, "Opus 5.5");
        c.apply(UiAction::Point(Acct(1)));
        assert_eq!(
            at(&c),
            (0, Mod(1)),
            "the pointer over an account does nothing"
        );
        c.apply(UiAction::PickRow(Acct(1)));
        assert_eq!(at(&c), (1, Acct(1)));
        assert_eq!(c.options(1), TurnOptions::default());
        // Both Claude accounts have an "opus": the check stays with the chat's own account.
        let rows = c.picker().unwrap().rows;
        assert_eq!((rows.account, rows.model), (Some(0), Some(1)));
        c.apply(UiAction::PickRow(Mod(1)));
        assert_eq!(c.options(1), picked(2, "opus", None));
        let label = "Opus 5.5 \u{b7} Claude 2";
        assert_eq!(c.model_label(1, own("Opus 5.5")), label);
        open(&mut c, 1, "Opus 5.5");
        assert_eq!(at(&c), (1, Mod(1)), "opens on its own account");
    }

    #[test]
    fn an_untouched_chat_of_a_later_account_finds_its_row_by_its_label() {
        let mut c = controls();
        let own = Own {
            account: 2,
            label: "Opus 5.5 \u{b7} Claude 2".into(),
        };
        c.apply(c.hit(Hit::Model, 1, own.clone()));
        assert_eq!(at(&c), (1, Mod(1)));
        // Only its account was inherited: the scene's label stays.
        let inherited = TurnOptions {
            account_id: Some(2),
            ..Default::default()
        };
        c.seed(1, inherited);
        assert_eq!(c.model_label(1, own.clone()), own.label);
        // A rename shows.
        c.seed(3, picked(2, "opus", None));
        let mut renamed = accounts();
        renamed[1].name = "Work".into();
        c.set_accounts(&renamed);
        assert_eq!(c.model_label(3, own), "Opus 5.5 \u{b7} Work");
    }

    #[test]
    fn the_rows_are_the_same_for_every_account_shown_and_the_levels_the_own_models() {
        let mut c = controls();
        open(&mut c, 1, "Opus 5.5");
        let rows = c.picker().unwrap().rows;
        let five = ["Low", "Medium", "High", "Extra high", "Max"];
        for i in 0..4 {
            c.apply(UiAction::PickRow(Acct(i)));
            let v = c.picker().unwrap();
            assert!(
                std::sync::Arc::ptr_eq(&v.rows, &rows),
                "nothing is made again"
            );
            assert_eq!(v.rows.levels, five.map(gpui::SharedString::from));
        }
        assert_eq!((rows.level_rows, rows.effort.as_ref()), (5, "default"));
        // Codex has four levels, and the box keeps five rows for them.
        c.apply(UiAction::PickRow(Mod(0)));
        open(&mut c, 1, "Opus 5.5");
        let rows = c.picker().unwrap().rows;
        assert_eq!((rows.levels.len(), rows.level_rows), (4, 5));
    }

    #[test]
    fn an_effort_the_new_model_lacks_becomes_its_highest() {
        let mut c = controls();
        open(&mut c, 1, "Opus 5.5");
        c.apply(UiAction::PickRow(Level(4)));
        assert_eq!(c.open, None);
        let max = TurnOptions {
            effort: Some("max".into()),
            ..Default::default()
        };
        assert_eq!(c.options(1), max, "the model is untouched");
        assert_eq!(c.model_label(1, own("Opus 5.5")), "Opus 5.5");
        open(&mut c, 1, "Opus 5.5");
        c.apply(UiAction::PickRow(Acct(3)));
        c.apply(UiAction::PickRow(Mod(0)));
        assert_eq!(c.options(1), picked(4, "gpt-5.6-sol", Some("xhigh")));
        assert_eq!(c.composer(1, own("")).effort.as_deref(), Some("Extra high"));
    }

    #[test]
    fn a_model_without_levels_sends_none_and_effort_cannot_be_entered() {
        let mut list = accounts();
        list[3].models[0].efforts.clear();
        let mut c = Controls::default();
        c.set_accounts(&list);
        c.seed(1, picked(1, "opus", Some("high")));
        open(&mut c, 1, "x");
        c.apply(UiAction::PickRow(Acct(3)));
        c.apply(UiAction::PickRow(Mod(0)));
        assert_eq!(c.options(1), picked(4, "gpt-5.6-sol", None));
        open(&mut c, 1, "x");
        c.apply(UiAction::PickRow(Effort));
        assert_eq!(at(&c), (3, Effort));
        key(&mut c, "l");
        assert_eq!(at(&c), (3, Effort));
    }

    #[test]
    fn a_chat_on_an_older_model_keeps_it_and_no_row_offers_it() {
        let mut list = accounts();
        list[0].older_models = vec![clerse_protocol::Model {
            id: "claude-opus-4-6".into(),
            name: "Opus 4.6".into(),
            efforts: vec!["low".into(), "max".into()],
        }];
        let mut c = Controls::default();
        c.set_accounts(&list);
        // As its reply names it, and as the choice of a chat.
        for choice in [None, Some(picked(1, "claude-opus-4-6", None))] {
            if let Some(choice) = choice {
                c.seed(1, choice);
            }
            assert_eq!(c.model_label(1, own("Opus 4.6")), "Opus 4.6");
            open(&mut c, 1, "Opus 4.6");
            let rows = c.picker().unwrap().rows;
            assert_eq!(rows.accounts[0].models.len(), 4);
            assert_eq!((rows.account, rows.model), (Some(0), None));
            assert_eq!(rows.levels, ["Low", "Max"], "its own levels");
            key(&mut c, "escape");
        }
        open(&mut c, 1, "Opus 4.6");
        c.apply(UiAction::PickRow(Effort));
        c.apply(UiAction::PickRow(Level(1)));
        assert_eq!(c.options(1), picked(1, "claude-opus-4-6", Some("max")));
    }

    #[test]
    fn an_account_whose_models_are_not_known_can_be_picked() {
        // Codex says its models once one of its chats ran.
        let mut list = accounts();
        list[3].models.clear();
        let mut c = Controls::default();
        c.set_accounts(&list);
        open(&mut c, 1, "Opus 5.5");
        let rows = c.picker().unwrap().rows;
        assert_eq!(rows.accounts[3].models, ["Default"]);
        c.apply(UiAction::PickRow(Acct(3)));
        c.apply(UiAction::PickRow(Mod(0)));
        let codex = TurnOptions {
            account_id: Some(4),
            ..Default::default()
        };
        assert_eq!(c.options(1), codex);
        assert_eq!(c.model_label(1, own("Opus 5.5")), "Codex");
    }

    #[test]
    fn the_keys_go_round_a_column_and_step_between_the_three() {
        let mut c = controls();
        open(&mut c, 1, "Fable 5.2");
        let mut go = |ks: &str, want| {
            keys(&mut c, ks);
            assert_eq!(at(&c), want, "after {ks}");
        };
        go("k", (0, Effort));
        go("j", (0, Mod(0)));
        go("l", (0, Mod(0)));
        // The accounts: each shows its models at once.
        go("h", (0, Acct(0)));
        go("h", (0, Acct(0)));
        go("k", (3, Acct(3)));
        go("j", (0, Acct(0)));
        go("j j", (2, Acct(2)));
        go("enter", (2, Mod(0)));
        go("up", (2, Effort));
        go("left", (2, Acct(2)));
        go("right", (2, Mod(0)));
        // Effort leads into the levels, on High while none was picked.
        go("j j", (2, Effort));
        go("enter", (2, Level(2)));
        go("j j j", (2, Level(0)));
        go("k", (2, Level(4)));
        go("h", (2, Effort));
        go("l", (2, Level(4)));
        go("escape", (2, Effort));
        key(&mut c, "escape");
        assert_eq!(c.open, None);
        assert_eq!(c.options(1), TurnOptions::default());
        assert_eq!(popover_key("x"), None, "other keys are swallowed");
    }

    #[test]
    fn the_pointer_moves_the_cursor_over_models_effort_and_levels() {
        let mut c = controls();
        open(&mut c, 1, "Fable 5.2");
        for to in [Mod(2), Effort, Level(3)] {
            c.apply(UiAction::Point(to));
            assert_eq!(at(&c), (0, to));
        }
        assert_eq!(c.options(1), TurnOptions::default());
    }

    #[test]
    fn an_open_picker_follows_its_rows_when_the_accounts_change() {
        let mut c = controls();
        open(&mut c, 1, "Opus 5.5");
        c.apply(UiAction::PickRow(Acct(1)));
        c.apply(UiAction::Point(Mod(2)));
        // An account comes before it, and a model before the cursor's.
        let mut list = accounts();
        let mut first = list[1].models[0].clone();
        first.id = "new".into();
        list[1].models.insert(0, first);
        list.insert(0, crate::fixtures::account(9, "Other"));
        c.set_accounts(&list);
        assert_eq!(at(&c), (2, Mod(3)));
        // The account shown is gone: the chat's own, on the same model.
        list.remove(2);
        c.set_accounts(&list);
        assert_eq!(at(&c), (1, Mod(2)));
        c.set_accounts(&[]);
        assert_eq!(c.open, None);
        // With no account there is nothing to pick from.
        c.apply(c.hit(Hit::Model, 1, own("Opus 5.5")));
        assert_eq!(c.open, None);
    }

    #[test]
    fn picking_what_a_chat_runs_on_already_changes_nothing_for_its_cache() {
        let mut c = controls();
        let own = own("Opus 5.5");
        let before = c.now(1, &own);
        open(&mut c, 1, "Opus 5.5");
        assert_eq!(c.picking(), Some((1, &own)));
        c.apply(UiAction::PickRow(Mod(1)));
        assert_eq!(c.now(1, &own), before);
        // The same model of another account is another cache.
        open(&mut c, 1, "Opus 5.5");
        c.apply(UiAction::PickRow(Acct(1)));
        c.apply(UiAction::PickRow(Mod(1)));
        assert_ne!(c.now(1, &own), before);
    }

    #[test]
    fn a_fork_is_seeded_once_and_a_model_that_is_gone_shows_as_its_id() {
        let mut c = controls();
        let inherited = picked(1, "opus", Some("low"));
        c.seed(2, inherited.clone());
        assert_eq!(c.options(2), inherited);
        assert_eq!(c.model_label(2, own("x")), "Opus 5.5");
        c.seed(2, picked(1, "haiku", None));
        assert_eq!(c.options(2), inherited, "it has a choice");
        c.seed(3, TurnOptions::default());
        assert!(!c.chosen(3));
        c.seed(4, picked(4, "gpt-4", None));
        assert_eq!(c.model_label(4, own("x")), "gpt-4");
        assert_eq!(c.options(4), picked(4, "gpt-4", None), "and is still sent");
    }

    #[test]
    fn a_plus_row_the_cli_does_not_have_is_dim_and_says_so() {
        let mut c = controls();
        c.apply(UiAction::Toggle(Menu::Attach, 1));
        let off = |c: &Controls, own: &Own| -> Vec<_> {
            let (_, rows, _) = c.menu(1, own).unwrap();
            let off = rows.iter().filter(|r| r.disabled);
            off.map(|r| (r.label, r.hint.unwrap())).collect()
        };
        let agy = Own {
            account: 3,
            label: "Gemini 4 Neon".into(),
        };
        let no = "not with Antigravity";
        assert_eq!(off(&c, &agy), [("Add an image", no), ("btw", no)]);
        // Picked for the next message of a Claude chat: what was said can still be asked about.
        assert_eq!(off(&c, &own("Opus 5.5")), []);
        c.choice.insert(
            1,
            TurnOptions {
                account_id: Some(3),
                ..Default::default()
            },
        );
        assert_eq!(off(&c, &own("Opus 5.5")), [("Add an image", no)]);
    }

    #[test]
    fn the_context_panel_is_one_display_row_popover() {
        let mut c = Controls::default();
        c.apply(c.hit(Hit::Context, 1, own("x")));
        assert_eq!(c.open, Some((Menu::Context, 1)));
        let (m, rows, _) = c.menu(1, &own("x")).unwrap();
        assert!(m == Menu::Context && rows.is_empty());
        key(&mut c, "escape");
        assert_eq!(c.open, None);
    }

    #[test]
    fn plus_rows_are_the_artifacts_four_with_their_notes_and_picking_one_names_its_action() {
        let mut c = controls();
        c.apply(UiAction::Toggle(Menu::Attach, 1));
        let (m, rows, _) = c.menu(1, &own("x")).unwrap();
        assert_eq!(m, Menu::Attach);
        // Opened by a click: no row is lit, and Enter picks none, until an arrow key.
        assert_eq!((c.cursor, c.attach_pick(&UiAction::Choose)), (None, None));
        let mut up = c.clone();
        up.apply(UiAction::Move(-1));
        assert_eq!(up.cursor, Some(3));
        c.apply(UiAction::Move(1));
        assert_eq!(c.cursor, Some(0));
        assert_eq!(c.attach_pick(&UiAction::Choose), Some(AttachRow::File));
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
        assert_eq!(c.attach_pick(&UiAction::Pick(1)), Some(AttachRow::Image));
        assert_eq!(c.attach_pick(&UiAction::Pick(2)), Some(AttachRow::Note));
        assert_eq!(c.attach_pick(&UiAction::Pick(9)), None);
        c.apply(UiAction::Move(3));
        assert_eq!(
            c.attach_pick(&UiAction::Choose),
            Some(AttachRow::SideQuestion)
        );
        assert_eq!(c.attach_pick(&UiAction::Move(1)), None);
        // Not while another popover is open.
        open(&mut c, 1, "Opus 5.5");
        assert_eq!(c.attach_pick(&UiAction::Pick(0)), None);
        key(&mut c, "escape");
        assert_eq!(c.open, None);
    }

    #[test]
    fn toggling_the_open_popover_closes_it_and_another_replaces_it() {
        let mut c = controls();
        c.apply(UiAction::Toggle(Menu::Attach, 1));
        c.apply(UiAction::Toggle(Menu::Attach, 1));
        assert_eq!(c.open, None);
        c.apply(UiAction::Toggle(Menu::Attach, 1));
        open(&mut c, 1, "Haiku 5.5");
        assert_eq!(at(&c), (0, Mod(3)));
        c.apply(c.hit(Hit::Attach, 4, own("")));
        let shown = |win| c.composer(win, own("x"));
        assert_eq!(shown(4).menu.map(|m| m.0), Some(Menu::Attach));
        assert_eq!((shown(1).picker, shown(5).menu), (None, None));
        c.apply(c.hit(Hit::Dismiss, 4, own("")));
        assert_eq!(c.open, None);
    }

    #[test]
    fn retain_drops_closed_or_deleted_windows() {
        let mut c = controls();
        for w in [1, 2] {
            c.seed(w, picked(1, "opus", None));
            c.set_cache_reset(w, true);
        }
        c.retain(|w| w == 2);
        assert_eq!(c.options(1).model, None);
        assert_eq!(c.options(2).model.as_deref(), Some("opus"));
        assert_eq!(c.composer(1, own("")).cue, None);
        assert!(c.composer(2, own("")).cue.is_some());
    }
}
