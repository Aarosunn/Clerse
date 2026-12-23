//! The composer's model picker without its drawing (UX page index.html 3700-3773): what a chat runs
//! on, the rows that say so, where the cursor is, and what choosing a row makes of the choice. Pure.
//!
//! Accounts, models and levels come from the daemon (`account.list`) and can change while the picker
//! is open: a choice is kept by id, and no row that shows goes to another place, so that a press gets
//! what was under the pointer when it was aimed ([`Picker::follow`]).

use std::sync::Arc;

use clerse_protocol::{Account, AccountId, FIRST_ACCOUNT, Model, TurnOptions};
use clerse_theme::components::{PickAt, PickerAccount, PickerRows, PickerView};

use crate::derive::{agent_look, effort_label, model_display, with_account};

/// The one row of an account whose models are not known (yet): its CLI picks. The account the chat
/// is on has what it runs on there ([`only_row`]).
const DEFAULT_MODEL: &str = "Default";

/// What a chat runs on while nobody picked: its last message's account, and the label its composer
/// has from the scene (`derive`'s `thread_model_label`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    pub account: AccountId,
    pub label: String,
}

impl Own {
    /// A chat on the first account, as a fixture's and a new one are.
    pub fn first(label: &str) -> Self {
        Own {
            account: FIRST_ACCOUNT,
            label: label.into(),
        }
    }
}

/// What the next turn runs on, picked or not. `model`: `None` when no account lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Now {
    pub account: AccountId,
    pub model: Option<String>,
    pub effort: Option<String>,
}

fn account(accounts: &[Account], id: AccountId) -> Option<&Account> {
    accounts.iter().find(|a| a.id == id)
}

impl Now {
    pub fn of(accounts: &[Account], own: &Own, choice: Option<&TurnOptions>) -> Now {
        let id = choice.and_then(|c| c.account_id).unwrap_or(own.account);
        // The label names account and model, so it finds the model of a chat nobody picked for.
        let shown = || {
            let a = account(accounts, id).filter(|_| id == own.account)?;
            let is_it = |name: &str| with_account(accounts, id, name.into()) == own.label;
            a.every_model()
                .find(|m| is_it(&m.name))
                .map(|m| m.id.clone())
        };
        Now {
            account: id,
            model: choice.and_then(|c| c.model.clone()).or_else(shown),
            effort: choice.and_then(|c| c.effort.clone()),
        }
    }

    /// The levels it can have. A model no account lists has those of its account's first one.
    fn levels<'a>(&self, accounts: &'a [Account]) -> &'a [String] {
        let Some(a) = account(accounts, self.account) else {
            return &[];
        };
        let own = a.every_model().find(|m| Some(&m.id) == self.model.as_ref());
        own.or(a.models.first())
            .map_or(&[][..], |m| m.efforts.as_slice())
    }
}

/// `options` with an effort that their model has, if the account is known.
pub fn fitted(accounts: &[Account], options: TurnOptions) -> TurnOptions {
    let now = Now::of(accounts, &Own::first(""), Some(&options));
    if account(accounts, now.account).is_none() {
        return options;
    }
    let effort = (options.effort).and_then(|e| fitting(now.levels(accounts), e));
    TurnOptions { effort, ..options }
}

/// The composer's model label: what was picked, else what the scene says.
pub fn label(accounts: &[Account], own: Own, choice: Option<&TurnOptions>) -> String {
    let id = choice.and_then(|c| c.account_id).unwrap_or(own.account);
    let a = account(accounts, id);
    match (choice.and_then(|c| c.model.as_deref()), a) {
        (Some(model), _) => with_account(accounts, id, model_display(accounts, id, model)),
        (None, Some(a)) if id != own.account => a.name.clone(),
        (None, _) => own.label,
    }
}

/// `effort`, or the highest of a model's `efforts` if it does not have that.
fn fitting(efforts: &[String], effort: String) -> Option<String> {
    match efforts.contains(&effort) {
        true => Some(effort),
        false => efforts.last().cloned(),
    }
}

/// `new` in the places of `old`: what was there stays where it is (as it was, if `new` does not have it
/// any more), what was not comes after it.
fn in_place<T: Clone>(old: &[T], new: &[T], same: impl Fn(&T, &T) -> bool) -> Vec<T> {
    let find = |all: &[T], one: &T| all.iter().find(|t| same(t, one)).cloned();
    let stay = old.iter().map(|o| find(new, o).unwrap_or(o.clone()));
    let come = new.iter().filter(|n| find(old, n).is_none()).cloned();
    stay.chain(come).collect()
}

/// The accounts of an open picker that shows `old`, now that they are `new`. An account that is gone
/// leaves; a model that is gone stays until the picker closes.
fn accounts_in_place(old: &[Account], new: &[Account], now: &Now) -> Vec<Account> {
    let mut all = in_place(old, new, |a, b| a.id == b.id);
    all.retain(|a| account(new, a.id).is_some());
    for a in &mut all {
        match account(old, a.id).map(|o| o.models.as_slice()) {
            None => {}
            // The one row there was until its list came said the chat's model, if one was known.
            Some([]) => {
                let own = |m: &Model| a.id == now.account && Some(&m.id) == now.model.as_ref();
                a.models.sort_by_key(|m| !own(m));
            }
            Some(models) => a.models = in_place(models, &a.models, |m, n| m.id == n.id),
        }
    }
    all
}

/// `old` after model `m` of account `a` was picked. An effort the model does not have becomes its
/// highest; with a model without levels none is sent.
fn with_model(a: &Account, m: usize, old: Option<&TurnOptions>) -> TurnOptions {
    let model = a.models.get(m);
    let efforts = model.map_or(&[][..], |m| m.efforts.as_slice());
    let effort = (old.and_then(|c| c.effort.clone())).and_then(|e| fitting(efforts, e));
    // The one row of an account without a list is what was picked there before.
    let kept = || {
        old.filter(|c| a.models.is_empty() && c.account_id == Some(a.id))
            .and_then(|c| c.model.clone())
    };
    TurnOptions {
        account_id: Some(a.id),
        model: model.map(|m| m.id.clone()).or_else(kept),
        effort,
    }
}

/// The row of account `a` while its models are not known.
fn only_row(a: &Account, own: &Own, now: &Now) -> String {
    if let Some(picked) = now.model.as_ref().filter(|_| a.id == now.account) {
        return picked.clone();
    }
    // A chat whose model is not known either has the name of its account as its label.
    if a.id != own.account || own.label == a.name {
        return DEFAULT_MODEL.into();
    }
    let of_it = format!(" \u{b7} {}", a.name);
    own.label.strip_suffix(&of_it).unwrap_or(&own.label).into()
}

fn rows(accounts: &[Account], levels: &[String], own: &Own, now: &Now) -> PickerRows {
    let at = accounts.iter().position(|a| a.id == now.account);
    let model = at.and_then(|i| match accounts[i].models.as_slice() {
        [] => Some(0),
        models => models
            .iter()
            .position(|m| Some(&m.id) == now.model.as_ref()),
    });
    PickerRows {
        accounts: (accounts.iter())
            .map(|a| PickerAccount {
                look: agent_look(a.driver),
                name: a.name.clone().into(),
                models: match a.models.as_slice() {
                    [] => vec![only_row(a, own, now).into()],
                    models => models.iter().map(|m| m.name.clone().into()).collect(),
                },
            })
            .collect(),
        model_rows: (accounts.iter().map(|a| a.models.len().max(1)).max()).unwrap_or(0),
        levels: levels.iter().map(|l| effort_label(l).into()).collect(),
        level_rows: (accounts.iter().flat_map(Account::every_model))
            .map(|m| m.efforts.len())
            .max()
            .unwrap_or(0),
        account: at,
        model,
        level: levels.iter().position(|l| Some(l) == now.effort.as_ref()),
        // Only what was picked (or inherited) shows as set: a chat nobody picked for sends no
        // effort, so the CLI's own default runs.
        effort: (now.effort.as_deref())
            .map_or_else(|| "default".into(), |e| effort_label(e).into()),
    }
}

/// The open picker.
#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub own: Own,
    shown: usize,
    at: PickAt,
    /// The level the cursor goes to when it enters the levels.
    sub: usize,
    /// The last move was a key's: the cursor's row is brought into view.
    by_key: bool,
    /// What its rows stand for, in their order: the daemon's when it opened ([`accounts_in_place`]).
    accounts: Vec<Account>,
    levels: Vec<String>,
    /// Made when it opens and when the accounts change: moving in it makes nothing.
    rows: Arc<PickerRows>,
}

impl Picker {
    /// Its first look: the chat's own account shown, the cursor on the chat's model, or with
    /// `levels` on its level. `None` while no account is known.
    pub fn open(
        accounts: &[Account],
        own: Own,
        choice: Option<&TurnOptions>,
        levels: bool,
    ) -> Option<Picker> {
        if accounts.is_empty() {
            return None;
        }
        let now = Now::of(accounts, &own, choice);
        let of_model = now.levels(accounts).to_vec();
        let rows = rows(accounts, &of_model, &own, &now);
        // Nothing picked: on High, the usual level.
        let usual = || rows.levels.iter().position(|l| l.as_ref() == "High");
        let mut p = Picker {
            own,
            shown: rows.account.unwrap_or(0),
            at: PickAt::Model(rows.model.unwrap_or(0)),
            sub: rows.level.or_else(usual).unwrap_or(0),
            by_key: true,
            accounts: accounts.to_vec(),
            levels: of_model,
            rows: Arc::new(rows),
        };
        if levels {
            p.at = PickAt::Effort;
            p.side(1);
        }
        Some(p)
    }

    /// The chat went on to account `id`, and its next message runs on `choice`.
    pub fn moved(&mut self, id: AccountId, choice: Option<&TurnOptions>) {
        self.own.account = id;
        let accounts = self.accounts.clone();
        self.follow(&accounts, choice);
    }

    pub fn view(&self) -> PickerView {
        PickerView {
            rows: self.rows.clone(),
            shown: self.shown,
            cursor: self.at,
            by_key: self.by_key,
        }
    }

    fn models(&self) -> usize {
        self.rows.accounts[self.shown].models.len()
    }

    /// Up (-1) or down (1) in the cursor's column, round its ends.
    pub fn step(&mut self, d: i32) {
        self.by_key = true;
        let round = |i: usize, n: usize| (i as i32 + d).rem_euclid(n as i32) as usize;
        match self.at {
            PickAt::Account(_) => self.show(round(self.shown, self.rows.accounts.len())),
            PickAt::Model(_) | PickAt::Effort => {
                let effort = self.models();
                let from = match self.at {
                    PickAt::Model(i) => i,
                    _ => effort,
                };
                let to = round(from, effort + 1);
                self.at = if to == effort {
                    PickAt::Effort
                } else {
                    PickAt::Model(to)
                };
            }
            PickAt::Level(i) => self.enter_level(round(i, self.rows.levels.len())),
        }
    }

    /// A column right (1): from the accounts into the models, from Effort into the levels. A column
    /// left (-1).
    pub fn side(&mut self, d: i32) {
        self.by_key = true;
        match self.at {
            PickAt::Account(_) if d > 0 => self.at = PickAt::Model(0),
            PickAt::Effort if d > 0 && !self.rows.levels.is_empty() => self.enter_level(self.sub),
            PickAt::Level(_) if d < 0 => self.at = PickAt::Effort,
            PickAt::Model(_) | PickAt::Effort if d < 0 => self.at = PickAt::Account(self.shown),
            _ => {}
        }
    }

    fn enter_level(&mut self, i: usize) {
        self.sub = i;
        self.at = PickAt::Level(i);
    }

    fn show(&mut self, account: usize) {
        self.shown = account;
        self.at = PickAt::Account(account);
    }

    /// The pointer came onto `at`: the cursor goes there, except onto an account (its models would
    /// show, under a pointer that only passes).
    pub fn point(&mut self, at: PickAt) {
        self.by_key = false;
        match at {
            PickAt::Account(_) => {}
            PickAt::Level(i) => self.enter_level(i),
            PickAt::Model(_) | PickAt::Effort => self.at = at,
        }
    }

    /// Row `at` was clicked. An account shows its models and Effort leads into the levels; a model
    /// or a level is chosen: the chat's new choice, from `old`.
    pub fn pick(&mut self, at: PickAt, old: Option<&TurnOptions>) -> Option<TurnOptions> {
        match at {
            PickAt::Account(i) => {
                self.show(i);
                None
            }
            PickAt::Effort => {
                self.at = PickAt::Effort;
                self.side(1);
                None
            }
            PickAt::Model(i) => Some(with_model(self.accounts.get(self.shown)?, i, old)),
            PickAt::Level(i) => {
                let now = Now::of(&self.accounts, &self.own, old);
                // The model may have come without this level while its row stayed.
                let effort = fitting(now.levels(&self.accounts), self.levels.get(i)?.clone());
                Some(TurnOptions {
                    effort,
                    ..old.cloned().unwrap_or_default()
                })
            }
        }
    }

    /// Enter: on an account it goes to its models, else as a click on the cursor's row.
    pub fn enter(&mut self, old: Option<&TurnOptions>) -> Option<TurnOptions> {
        if let PickAt::Account(_) = self.at {
            self.side(1);
            return None;
        }
        self.pick(self.at, old)
    }

    /// Esc: out of the levels back to Effort. `false`: nothing to step back from, it closes.
    pub fn back(&mut self) -> bool {
        let inside = matches!(self.at, PickAt::Level(_));
        if inside {
            self.at = PickAt::Effort;
        }
        inside
    }

    /// The accounts are `new` (at least one). Every row that shows stays in its place, new ones come
    /// after them, and the box stays as big; what is shown and the cursor stay on the same account,
    /// model and level.
    pub fn follow(&mut self, new: &[Account], choice: Option<&TurnOptions>) {
        let now = Now::of(new, &self.own, choice);
        let accounts = accounts_in_place(&self.accounts, new, &now);
        let old = std::mem::replace(&mut self.accounts, accounts);
        let mut levels = now.levels(&self.accounts).to_vec();
        if self.rows.account.map(|i| old[i].id) == Some(now.account) {
            levels = in_place(&self.levels, &levels, |a, b| a == b);
        }
        let was = std::mem::replace(&mut self.levels, levels);
        let mut made = rows(&self.accounts, &self.levels, &self.own, &now);
        (made.model_rows, made.level_rows) = (self.rows.model_rows, self.rows.level_rows);

        let (shown, all) = (&old[self.shown], &self.accounts);
        self.shown = (all.iter().position(|a| a.id == shown.id))
            .or(made.account)
            .unwrap_or(0);
        let level = |i: usize| {
            let word = was.get(i)?;
            self.levels.iter().position(|l| l == word)
        };
        self.sub = level(self.sub).unwrap_or(0);
        self.at = match self.at {
            PickAt::Account(_) => PickAt::Account(self.shown),
            PickAt::Model(i) => {
                let id = shown.models.get(i).map(|m| &m.id);
                let same = |m: &Model| Some(&m.id) == id;
                PickAt::Model(all[self.shown].models.iter().position(same).unwrap_or(0))
            }
            PickAt::Effort => PickAt::Effort,
            PickAt::Level(i) => level(i).map_or(PickAt::Effort, PickAt::Level),
        };
        self.rows = Arc::new(made);
    }
}
