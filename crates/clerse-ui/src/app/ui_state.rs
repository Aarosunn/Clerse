//! What a chat's composer has open and picked (ADR 0006 section 1; a pick without a text: ADR
//! 0036).

use std::collections::{HashMap, HashSet};

use clerse_protocol::{Account, AccountId, Driver, FIRST_ACCOUNT, NodeId, TurnOptions};
use clerse_theme::components::{FileChip, PickAt, PickerView};

use super::picker::{self, Now, Own, Picker};
use crate::canvas::scene::WinId;
use crate::derive::{Lack, claude_version, effort_label, is_other_model, lacks, not_with};
use crate::state::Answered;

/// The first Claude version whose cache outlives a change of the effort.
const EFFORT_KEEPS_CACHE_FROM: (u8, u8) = (5, 1);

pub const CACHE_RESET_CUE: &str = "Next message re-reads the chat (cache reset)";
pub const BYPASS_OFF_CUE: &str = "Bypass off here: pick it again if you want it";
pub const NO_BYPASS_CUE: &str = "Bypass off: this account has none";

pub const ATTACH: [(&str, &str); 4] = [
    ("Upload a file", "any folder"),
    ("Add an image", "or paste one"),
    ("New note", "in a View"),
    ("btw", "a side question"),
];
const FROM_CHATS: &str = "Messages from other chats";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachRow {
    File,
    Image,
    Note,
    SideQuestion,
    FromChats,
}
const ATTACH_ROWS: [AttachRow; 4] = [
    AttachRow::File,
    AttachRow::Image,
    AttachRow::Note,
    AttachRow::SideQuestion,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Model,
    Attach,
    Context,
    Folders,
    Later,
    Copies,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiAction {
    Toggle(Menu, WinId),
    TogglePicker { win: WinId, own: Own, levels: bool },
    Close,
    Move(i32),
    Side(i32),
    Back,
    Choose,
    Pick(usize),
    PickRow(PickAt),
    Point(PickAt),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Attach,
    Model,
    Context,
    Pick(usize),
    PickRow(PickAt),
    Point(PickAt),
    Dismiss,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComposerView {
    pub model: String,
    pub effort: Option<String>,
    pub menu: Option<(Menu, Vec<Row>, Option<usize>)>,
    pub picker: Option<PickerView>,
    pub chips: Vec<FileChip>,
    pub cue: Option<String>,
    pub suggest: Option<crate::chat::slash::SuggestView>,
    pub suggest_closing: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: &'static str,
    pub hint: Option<&'static str>,
    pub selected: bool,
    pub disabled: bool,
    pub apart: bool,
    pub switched: Option<bool>,
}

pub type Receives = Option<bool>;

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

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Picks {
    choice: HashMap<WinId, TurnOptions>,
    unsent: HashMap<WinId, Option<NodeId>>,
    chat: HashMap<WinId, (NodeId, TurnOptions)>,
    cache_reset: HashSet<WinId>,
    bypass_off: HashSet<WinId>,
}

impl Picks {
    pub fn options(&self, win: WinId) -> TurnOptions {
        self.choice.get(&win).cloned().unwrap_or_default()
    }

    pub fn unsent(&self) -> impl Iterator<Item = Pick> {
        unsent(&self.unsent, &self.choice)
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Controls {
    pub open: Option<(Menu, WinId)>,
    pub cursor: Option<usize>,
    picker: Option<Picker>,
    accounts: Vec<Account>,
    choice: HashMap<WinId, TurnOptions>,
    unsent: HashMap<WinId, Option<NodeId>>,
    chat: HashMap<WinId, (NodeId, TurnOptions)>,
    cache_reset: HashSet<WinId>,
    bypass_off: HashSet<WinId>,
    pub chips: Vec<FileChip>,
    pub receives: Option<Receives>,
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
                        let last = self.len(m) as i32 - 1;
                        let at = match self.cursor {
                            Some(i) => i as i32 + d,
                            None if d < 0 => last,
                            None => d - 1,
                        };
                        self.cursor = Some(at.clamp(0, last) as usize);
                    }
                    UiAction::Back => self.close(),
                    _ => {}
                },
                None => {}
            },
        }
    }

    fn len(&self, m: Menu) -> usize {
        match m {
            Menu::Attach => ATTACH.len() + usize::from(self.receives.is_some()),
            Menu::Model | Menu::Context | Menu::Folders | Menu::Later | Menu::Copies => 1,
        }
    }

    fn close(&mut self) {
        self.open = None;
        self.receives = None;
        self.picker = None;
    }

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

    pub fn attach_pick(&self, a: &UiAction) -> Option<AttachRow> {
        let (Menu::Attach, _) = self.open? else {
            return None;
        };
        let i = match a {
            UiAction::Pick(i) => *i,
            UiAction::Choose => self.cursor?,
            _ => return None,
        };
        let from_chats = self.receives.flatten().map(|_| AttachRow::FromChats);
        (ATTACH_ROWS.iter().copied().chain(from_chats)).nth(i)
    }

    pub fn change_picks(&mut self, there: Picks) -> Picks {
        Picks {
            choice: std::mem::replace(&mut self.choice, there.choice),
            unsent: std::mem::replace(&mut self.unsent, there.unsent),
            chat: std::mem::replace(&mut self.chat, there.chat),
            cache_reset: std::mem::replace(&mut self.cache_reset, there.cache_reset),
            bypass_off: std::mem::replace(&mut self.bypass_off, there.bypass_off),
        }
    }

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

    pub fn sent(&mut self, win: WinId) {
        self.set_cache_reset(win, false);
        self.set_bypass_off(win, false);
        self.unsent.remove(&win);
        let on = self.options(win);
        if let Some((_, chat)) = self.chat.get_mut(&win) {
            *chat = on;
        }
    }

    pub fn renumber(&mut self, from: WinId, to: WinId) {
        let pick = self.unsent.remove(&from).zip(self.choice.remove(&from));
        if let Some((newest, options)) = pick {
            self.choice.insert(to, options);
            self.unsent.insert(to, newest);
        }
    }

    pub fn picked(&mut self, win: WinId, newest: Option<NodeId>) {
        self.unsent.insert(win, newest);
    }

    pub fn unsent(&self) -> impl Iterator<Item = Pick> {
        unsent(&self.unsent, &self.choice)
    }

    pub fn has_unsent_pick(&self, win: WinId) -> bool {
        self.unsent.contains_key(&win)
    }

    pub fn says_bypass_off(&self, win: WinId) -> bool {
        self.bypass_off.contains(&win)
    }

    pub fn has_cue(&self, win: WinId) -> bool {
        self.bypass_off.contains(&win) || self.cache_reset.contains(&win)
    }

    fn cue(&self, win: WinId, own: &Own) -> Option<String> {
        let bypass = self.bypass_off.contains(&win).then(|| {
            match crate::chat::mode::Modes::of(&self.accounts, self.now(win, own).account).bypass {
                true => BYPASS_OFF_CUE,
                false => NO_BYPASS_CUE,
            }
        });
        let reset = (self.cache_reset.contains(&win)).then_some(CACHE_RESET_CUE);
        let cues: Vec<&str> = bypass.into_iter().chain(reset).collect();
        (!cues.is_empty()).then(|| cues.join(" \u{b7} "))
    }

    pub(crate) fn weigh_cache(&mut self, win: WinId, last: Option<&Answered>) {
        let lost = last.is_none_or(|l| self.loses_cache(win, l));
        self.set_cache_reset(win, lost);
    }

    fn loses_cache(&self, win: WinId, last: &Answered) -> bool {
        let pick = self.options(win);
        let account = pick.account_id.unwrap_or(last.account);
        let asked = last.asked.model.as_deref();
        let other_model = (pick.model.as_deref())
            .is_some_and(|m| is_other_model(&self.accounts, account, m, asked, &last.model));
        let claude = (self.accounts.iter()).any(|a| a.id == account && a.driver == Driver::Claude);
        let effort_is_free =
            claude && claude_version(&last.model).is_some_and(|v| v >= EFFORT_KEEPS_CACHE_FROM);
        account != last.account
            || other_model
            || (pick.effort != last.asked.effort && !effort_is_free)
    }

    pub fn set_cache_reset(&mut self, win: WinId, on: bool) {
        if on {
            self.cache_reset.insert(win);
        } else {
            self.cache_reset.remove(&win);
        }
    }

    pub fn options(&self, win: WinId) -> TurnOptions {
        self.choice.get(&win).cloned().unwrap_or_default()
    }

    pub fn pick_again(&mut self, win: WinId, options: TurnOptions) {
        if options != TurnOptions::default() {
            self.choice.insert(win, options);
        }
    }

    pub fn chosen(&self, win: WinId) -> bool {
        self.choice.contains_key(&win)
    }

    pub fn seed(&mut self, win: WinId, inherited: TurnOptions) {
        if !self.chosen(win) && inherited != TurnOptions::default() {
            self.choice.insert(win, inherited);
        }
    }

    pub fn follows(&self, win: WinId) -> bool {
        self.chat.contains_key(&win)
    }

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

    pub fn now(&self, win: WinId, own: &Own) -> Now {
        Now::of(&self.accounts, own, self.choice.get(&win))
    }

    pub fn picking(&self) -> Option<(WinId, &Own)> {
        let (_, w) = self.open?;
        Some((w, &self.picker.as_ref()?.own))
    }

    pub fn picker(&self) -> Option<PickerView> {
        self.picker.as_ref().map(Picker::view)
    }

    pub fn model_label(&self, win: WinId, own: Own) -> String {
        picker::label(&self.accounts, own, self.choice.get(&win))
    }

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

    pub fn menu(&self, win: WinId, own: &Own) -> Option<(Menu, Vec<Row>, Option<usize>)> {
        let (m, w) = self.open?;
        if w != win {
            return None;
        }
        let rows = match m {
            Menu::Model => return None,
            Menu::Context | Menu::Folders | Menu::Later | Menu::Copies => vec![],
            Menu::Attach => (ATTACH.iter().zip(ATTACH_ROWS))
                .map(|(&(label, note), row)| {
                    let lack = match row {
                        AttachRow::File | AttachRow::Note | AttachRow::FromChats => None,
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
                        apart: false,
                        switched: None,
                    }
                })
                .chain(self.receives.map(|receives| Row {
                    label: FROM_CHATS,
                    hint: receives.map(|on| if on { "on" } else { "off" }),
                    selected: false,
                    disabled: receives.is_none(),
                    apart: true,
                    switched: receives,
                }))
                .collect(),
        };
        Some((m, rows, self.cursor))
    }
}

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
