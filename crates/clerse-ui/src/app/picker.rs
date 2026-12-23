use std::sync::Arc;

use clerse_protocol::{Account, AccountId, FIRST_ACCOUNT, Model, TurnOptions};
use clerse_theme::components::{PickAt, PickerAccount, PickerRows, PickerView};

use crate::derive::{agent_look, effort_label, model_display, with_account};

const DEFAULT_MODEL: &str = "Default";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    pub account: AccountId,
    pub label: String,
}

impl Own {
    pub fn first(label: &str) -> Self {
        Own {
            account: FIRST_ACCOUNT,
            label: label.into(),
        }
    }
}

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

    fn levels<'a>(&self, accounts: &'a [Account]) -> &'a [String] {
        let Some(a) = account(accounts, self.account) else {
            return &[];
        };
        let own = a.every_model().find(|m| Some(&m.id) == self.model.as_ref());
        own.or(a.models.first())
            .map_or(&[][..], |m| m.efforts.as_slice())
    }
}

pub fn fitted(accounts: &[Account], options: TurnOptions) -> TurnOptions {
    let now = Now::of(accounts, &Own::first(""), Some(&options));
    // Without its models nobody knows the levels: the chat's own is right.
    if account(accounts, now.account).is_none_or(|a| a.models.is_empty()) {
        return options;
    }
    let effort = (options.effort).and_then(|e| fitting(now.levels(accounts), e));
    TurnOptions { effort, ..options }
}

pub fn label(accounts: &[Account], own: Own, choice: Option<&TurnOptions>) -> String {
    let id = choice.and_then(|c| c.account_id).unwrap_or(own.account);
    let a = account(accounts, id);
    match (choice.and_then(|c| c.model.as_deref()), a) {
        (Some(model), _) => with_account(accounts, id, model_display(accounts, id, model)),
        (None, Some(a)) if id != own.account => a.name.clone(),
        (None, _) => own.label,
    }
}

fn fitting(efforts: &[String], effort: String) -> Option<String> {
    match efforts.contains(&effort) {
        true => Some(effort),
        false => efforts.last().cloned(),
    }
}

fn in_place<T: Clone>(old: &[T], new: &[T], same: impl Fn(&T, &T) -> bool) -> Vec<T> {
    let find = |all: &[T], one: &T| all.iter().find(|t| same(t, one)).cloned();
    let stay = old.iter().map(|o| find(new, o).unwrap_or(o.clone()));
    let come = new.iter().filter(|n| find(old, n).is_none()).cloned();
    stay.chain(come).collect()
}

fn accounts_in_place(old: &[Account], new: &[Account], now: &Now) -> Vec<Account> {
    let mut all = in_place(old, new, |a, b| a.id == b.id);
    all.retain(|a| account(new, a.id).is_some());
    for a in &mut all {
        match account(old, a.id).map(|o| o.models.as_slice()) {
            None => {}
            Some([]) => {
                let own = |m: &Model| a.id == now.account && Some(&m.id) == now.model.as_ref();
                a.models.sort_by_key(|m| !own(m));
            }
            Some(models) => a.models = in_place(models, &a.models, |m, n| m.id == n.id),
        }
    }
    all
}

fn with_model(a: &Account, m: usize, old: Option<&TurnOptions>) -> TurnOptions {
    let model = a.models.get(m);
    let efforts = model.map_or(&[][..], |m| m.efforts.as_slice());
    if let Some(old) = old.filter(|c| a.models.is_empty() && c.account_id == Some(a.id)) {
        return old.clone();
    }
    TurnOptions {
        account_id: Some(a.id),
        model: model.map(|m| m.id.clone()),
        effort: (old.and_then(|c| c.effort.clone())).and_then(|e| fitting(efforts, e)),
    }
}

fn only_row(a: &Account, own: &Own, now: &Now) -> String {
    if let Some(picked) = now.model.as_ref().filter(|_| a.id == now.account) {
        return picked.clone();
    }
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
        effort: (now.effort.as_deref())
            .map_or_else(|| "default".into(), |e| effort_label(e).into()),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub own: Own,
    shown: usize,
    at: PickAt,
    /// The level the cursor goes to when it enters the levels.
    sub: usize,
    by_key: bool,
    accounts: Vec<Account>,
    levels: Vec<String>,
    rows: Arc<PickerRows>,
}

impl Picker {
    /// `None` while no account is known.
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

    pub fn point(&mut self, at: PickAt) {
        self.by_key = false;
        match at {
            PickAt::Account(_) => {}
            PickAt::Level(i) => self.enter_level(i),
            PickAt::Model(_) | PickAt::Effort => self.at = at,
        }
    }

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
                let effort = fitting(now.levels(&self.accounts), self.levels.get(i)?.clone());
                Some(TurnOptions {
                    effort,
                    ..old.cloned().unwrap_or_default()
                })
            }
        }
    }

    pub fn enter(&mut self, old: Option<&TurnOptions>) -> Option<TurnOptions> {
        if let PickAt::Account(_) = self.at {
            self.side(1);
            return None;
        }
        self.pick(self.at, old)
    }

    /// `false`: there is nothing to step back from.
    pub fn back(&mut self) -> bool {
        let inside = matches!(self.at, PickAt::Level(_));
        if inside {
            self.at = PickAt::Effort;
        }
        inside
    }

    /// No row that shows moves, so that a press gets what was under the pointer as it was aimed.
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
