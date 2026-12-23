//! UI-only control state: the composer's popovers (model picker: `picker`; attach menu) and the
//! per-thread choices they make. Pure (no gpui): the views keep one `Controls` and change it only through
//! `apply`, from keys and clicks alike.
//!
//! A thread's choices (account, model, effort) are kept over the end of the app only beside a text
//! that waits there (`workbench::unsent`). They leave through
//! `Controls::options`, which the workbench hands to the model at send time: they ride the
//! turn (`turn.send`), and the daemon keeps them on the user node (ADR 0006).

use std::collections::{HashMap, HashSet};

use clerse_protocol::{Account, AccountId, FIRST_ACCOUNT, NodeId, TurnOptions};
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

/// What the user picked for the next message of a thread, and the newest message there was then.
pub type Pick = (WinId, TurnOptions, Option<NodeId>);

fn unsent(
    of: &HashMap<WinId, Option<NodeId>>,
    choice: &HashMap<WinId, TurnOptions>,
) -> impl Iterator<Item = Pick> {
    of.iter()
        .filter_map(|(win, newest)| Some((*win, choice.get(win)?.clone(), *newest)))
}

fn account_of(o: &TurnOptions) -> AccountId {
    o.account_id.unwrap_or(FIRST_ACCOUNT)
}

/// What was picked in the windows of a workspace that is not open, and what their boxes say of it.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Picks {
    choice: HashMap<WinId, TurnOptions>,
    unsent: HashMap<WinId, Option<NodeId>>,
    chat: HashMap<WinId, (NodeId, TurnOptions)>,
    cache_reset: HashSet<WinId>,
    bypass_off: HashSet<WinId>,
}

impl Picks {
    /// As [`Controls::options`].
    pub fn options(&self, win: WinId) -> TurnOptions {
        self.choice.get(&win).cloned().unwrap_or_default()
    }

    /// As [`Controls::unsent`].
    pub fn unsent(&self) -> impl Iterator<Item = Pick> {
        unsent(&self.unsent, &self.choice)
    }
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
    /// The threads whose choice the user made, and no message went out on it yet ([`Pick`]).
    unsent: HashMap<WinId, Option<NodeId>>,
    /// Per thread its newest message, and what the thread runs on by that ([`Controls::follow`]).
    chat: HashMap<WinId, (NodeId, TurnOptions)>,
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
            UiAction::PickRow(at) => p.pick(at, old),
            UiAction::Choose => p.enter(old),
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
        self.accounts = accounts.to_vec();
        if accounts.is_empty() && self.picker.is_some() {
            self.close();
        }
        if let (Some(p), Some((_, w))) = (&mut self.picker, self.open) {
            p.follow(accounts, self.choice.get(&w));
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
            unsent: std::mem::replace(&mut self.unsent, there.unsent),
            chat: std::mem::replace(&mut self.chat, there.chat),
            cache_reset: std::mem::replace(&mut self.cache_reset, there.cache_reset),
            bypass_off: std::mem::replace(&mut self.bypass_off, there.bypass_off),
        }
    }

    /// Drop per-window choices for windows that no longer exist.
    pub fn retain(&mut self, mut keep: impl FnMut(WinId) -> bool) {
        self.choice.retain(|&w, _| keep(w));
        self.unsent.retain(|&w, _| keep(w));
        self.chat.retain(|&w, _| keep(w));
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
        self.unsent.remove(&win);
        let on = self.options(win);
        if let Some((_, chat)) = self.chat.get_mut(&win) {
            *chat = on;
        }
    }

    /// The user picked what the next message of `win` runs on, after message `newest`.
    pub fn picked(&mut self, win: WinId, newest: Option<NodeId>) {
        self.unsent.insert(win, newest);
    }

    /// Every such pick that no message went out on.
    pub fn unsent(&self) -> impl Iterator<Item = Pick> {
        unsent(&self.unsent, &self.choice)
    }

    /// The box of `win` says that its Bypass is off, so that the next message goes in Auto.
    pub fn says_bypass_off(&self, win: WinId) -> bool {
        self.bypass_off.contains(&win)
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

    /// What was picked for thread `win` before the app ended.
    pub fn pick_again(&mut self, win: WinId, options: TurnOptions) {
        if options != TurnOptions::default() {
            self.choice.insert(win, options);
        }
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

    /// [`Self::follow`] was asked for thread `win` before.
    pub fn follows(&self, win: WinId) -> bool {
        self.chat.contains_key(&win)
    }

    /// The newest message of thread `win` is `tip`, by which it runs on what `inherited` gives. What
    /// the user did not pick follows that. A pick stays, unless the thread left the account it was
    /// made on for another than the picked one.
    pub fn follow(&mut self, win: WinId, tip: NodeId, inherited: impl FnOnce() -> TurnOptions) {
        let known = self.chat.get(&win).is_some_and(|(at, _)| *at == tip);
        if known && self.chosen(win) {
            return;
        }
        let now = inherited();
        let Some((_, was)) = self.chat.insert(win, (tip, now.clone())) else {
            return self.seed(win, now);
        };
        if now == was {
            return;
        }
        let account = account_of(&now);
        let moved = account != account_of(&was);
        let pick = self.options(win);
        let next = if !self.unsent.contains_key(&win) || (moved && account != account_of(&pick)) {
            if self.unsent.remove(&win).is_some() {
                self.set_cache_reset(win, false);
            }
            now
        } else if moved || account != account_of(&pick) {
            pick
        } else {
            let mut next = pick;
            let mut chat = now;
            // A picked value stays apart from the chat's, also when both are the same for a while.
            for (next, chat, was) in [
                (&mut next.model, &mut chat.model, was.model),
                (&mut next.effort, &mut chat.effort, was.effort),
            ] {
                match *next == was {
                    true => next.clone_from(chat),
                    false => *chat = was,
                }
            }
            self.chat.insert(win, (tip, chat));
            next
        };
        let next = picker::fitted(&self.accounts, next);
        if next == TurnOptions::default() {
            self.choice.remove(&win);
        } else {
            self.choice.insert(win, next);
        }
        if let Some((_, w)) = self.open
            && w == win
            && let Some(p) = &mut self.picker
        {
            p.moved(account, self.choice.get(&win));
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

    /// The model and the effort of thread `win`'s next message, as its box names them.
    pub fn names(&self, win: WinId, own: Own) -> (String, String) {
        let effort = self.choice.get(&win).and_then(|c| c.effort.as_deref());
        (
            self.model_label(win, own),
            effort.map(effort_label).unwrap_or_default(),
        )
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
mod tests;
