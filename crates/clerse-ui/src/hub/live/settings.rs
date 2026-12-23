//! The settings sheet: its four sections, the two places the keys can be (the section list and
//! the page), the pages and the `?` keys sheet (menu.js `setKey`).

use std::ops::RangeInclusive;

use super::*;
use crate::derive::{is_old, relative_time};
use crate::state::sentence;
use clerse_protocol::{AllowRule, Driver, FolderChoice, UsageWindow};
use std::path::Path;

/// The timeout as the daemon applies it (it takes 1 s to 24 h).
pub(super) fn timeout_of(live: &Live) -> u64 {
    live.timeout_secs
        .unwrap_or(TIMEOUT_DEFAULT)
        .clamp(1, TIMEOUT_MAX)
}

/// The timeout slider's track (menu.js: 10 to 120 s, steps of [`TIMEOUT_STEP`]). A stored value
/// outside it shows as it is, with the thumb at that end; a key or a drag brings it inside.
pub const SLIDER: RangeInclusive<u64> = 10..=120;

/// The Permissions page's rows: the card's two, then one per always-allowed tool.
pub(super) const ROW_TIMEOUT: usize = 0;
pub(super) const ROW_WHEN: usize = 1;
pub(super) const FIRST_RULE: usize = 2;

/// "When the timeout passes" (menu.js `WHEN`): `(name, what it does, the setting's value)`. The
/// daemon reads `global/permission_on_timeout`; anything but "stop" keeps going.
pub const WHEN: [(&str, &str, &str); 2] = [
    (
        "Deny and keep going",
        "The agent carries on without it.",
        "continue",
    ),
    (
        "Deny and stop",
        "The turn stops until you're back; if agents work, only the request is denied.",
        "stop",
    ),
];
const ON_TIMEOUT: &str = "permission_on_timeout";

/// "Questions": `(name, what it does, the setting's value)`; the daemon reads
/// `global/questions_wait`, missing as true.
pub const QUESTIONS: [(&str, &str, bool); 2] = [
    (
        "Wait until I answer",
        "A question stays open however long it takes. Those of agents a chat started still time out.",
        true,
    ),
    (
        "Don't wait",
        "When the timeout passes, the agent decides and says what it assumed.",
        false,
    ),
];

/// A click on one of [`QUESTIONS`].
pub(super) fn set_questions_wait(live: &Live, waits: bool) -> Option<Action> {
    (live.questions_wait.unwrap_or(true) != waits).then(|| {
        Action::Send(Call::SettingsSet {
            scope: s("global"),
            key: s("questions_wait"),
            value: json!(waits),
        })
    })
}

/// The stored choice's index in [`WHEN`].
pub(super) fn when_index(live: &Live) -> usize {
    usize::from(live.on_timeout.as_deref() == Some(WHEN[1].2))
}

pub(super) fn on_permissions(st: &MenuState) -> bool {
    st.layer == Layer::Settings && st.sheet.section == Section::Permissions
}

/// The page's last row: the last rule's, else "When the timeout passes".
pub(super) fn last_row(live: &Live) -> usize {
    (FIRST_RULE + live.allow_rules.len())
        .saturating_sub(1)
        .max(ROW_WHEN)
}

pub(super) fn timeout_set(v: u64) -> Action {
    Action::Send(Call::SettingsSet {
        scope: s("global"),
        key: s("permission_timeout_secs"),
        value: json!(v),
    })
}

/// Pick option `i` of the open choice: it closes, and the setting is sent only when it changes.
pub(super) fn pick_when(st: &mut MenuState, live: &Live, i: usize) -> Option<Action> {
    st.sheet.when = None;
    let (_, _, value) = WHEN.get(i)?;
    (i != when_index(live)).then(|| {
        Action::Send(Call::SettingsSet {
            scope: s("global"),
            key: s(ON_TIMEOUT),
            value: json!(value),
        })
    })
}

/// Remove the always-allowed tool at `i` of the daemon's list (menu.js `remove`): an undoable
/// Hub action (`u` restores the same rule, by id), the toast, and the row collapsing where it
/// was once the daemon's list drops it.
pub(super) fn remove_rule(st: &mut MenuState, live: &Live, i: usize) -> Option<Action> {
    let rule = live.allow_rules.get(i)?;
    let what = format!("{} in {}", rule.tool, project_name(live, rule.project_id));
    st.say(format!("{what} asks again. u undoes"));
    st.sheet.leaving = Some((rule.clone(), i));
    Some(Action::Do {
        label: what,
        undo: vec![Call::AllowRuleRestore { rule_id: rule.id }],
        redo: vec![Call::AllowRuleDelete { rule_id: rule.id }],
    })
}

/// The daemon's list of rules is `new` now, no more `old`: the cursor stays on its rule, and a first
/// `d` counts no more. A rule that is gone leaves it on the row that takes its place.
pub fn rules_changed(st: &mut MenuState, old: &[AllowRule], new: &[AllowRule]) {
    if !on_permissions(st) || old == new {
        return;
    }
    st.armed = None;
    let on = (st.row.checked_sub(FIRST_RULE)).and_then(|i| old.get(i));
    if let Some(i) = on.and_then(|on| new.iter().position(|r| r.id == on.id)) {
        st.row = FIRST_RULE + i;
    }
}

/// The answers that can be turned round here: Claude's. The one there is about Antigravity, a yes, could
/// not be taken back: it reads the files anyway.
fn folders(live: &Live) -> impl Iterator<Item = &clerse_protocol::FolderAnswered> {
    (live.folders.iter()).filter(|f| f.driver == Driver::Claude)
}

/// A click on a folder's answer: the other one, from its next turn on.
pub(super) fn turn_folder(live: &Live, project_id: ProjectId) -> Option<Action> {
    let now = folders(live).find(|f| f.project_id == project_id)?;
    let claude = match now.claude {
        FolderChoice::Yes => FolderChoice::No,
        FolderChoice::No => FolderChoice::Yes,
    };
    // No file shows here: a yes counts for those the user saw last, and else the next start asks.
    let seen = None;
    Some(Action::Send(Call::FolderAnswer {
        project_id,
        driver: Driver::Claude,
        claude,
        seen,
    }))
}

fn project_name(live: &Live, id: ProjectId) -> String {
    live.projects
        .iter()
        .find(|p| p.id == id)
        .map_or_else(|| format!("workspace {id}"), |p| p.name.clone())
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

    /// The page has rows the keyboard can sit on (menu.js `hasRows`): Permissions and Usage;
    /// Daemon and Cost are read-only.
    pub(super) fn has_rows(self) -> bool {
        matches!(self, Section::Permissions | Section::Usage)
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
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SheetState {
    pub section: Section,
    pub zone: SheetZone,
    /// The `?` keys sheet is over the page.
    pub keys: bool,
    /// "When the timeout passes" is open: the option under the cursor. It has every key.
    pub when: Option<usize>,
    /// The always-allowed tool `d d` (or `x`) just removed, and its index then: drawn
    /// collapsing in its place once the daemon's list no longer has it, until the next key or
    /// click (menu.js `.rule.out`).
    pub leaving: Option<(AllowRule, usize)>,
    /// Usage page: the accounts whose card is folded (menu.js `S.set.ushut`). By id: an account
    /// can appear while the page is open.
    pub usage_shut: HashSet<AccountId>,
    /// Usage page: "Add a Claude account" is open, with what was typed.
    pub adding: Option<NewAccount>,
    /// Cost page: "Where it went" grouping (`Canvas`, `Section`, `Model`; menu.js `S.set.cby`).
    pub cost_by: CostBy,
}

/// The account being added (Settings > Usage).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewAccount {
    name: String,
    folder: String,
    /// The daemon has this and has not answered. (The fields can have changed since.)
    sent: Option<Call>,
    /// Why the daemon did not add it, until the next change.
    refused: Option<String>,
    /// The folder that was last looked for, and that it was not there.
    looked_for: String,
    is_new: bool,
}

impl NewAccount {
    /// The text of `field`, to change.
    pub(super) fn typing(&mut self, field: AccountField) -> &mut String {
        self.refused = None;
        match field {
            AccountField::Name => &mut self.name,
            AccountField::Folder => &mut self.folder,
        }
    }
}

/// The folder in the form may have changed: `is_there` looks for it, once per change. One that is not
/// there is said in the form, not refused: the CLI makes it at the sign-in.
pub fn look_for_folder(st: &mut MenuState, is_there: impl Fn(&Path) -> bool) {
    if let Some(new) = &mut st.sheet.adding
        && new.folder.trim() != new.looked_for
    {
        new.looked_for = new.folder.trim().to_owned();
        let folder = Path::new(&new.looked_for);
        new.is_new = folder.is_absolute() && !is_there(folder);
    }
}

impl SheetState {
    /// Fold the account's card, or open it if it is folded.
    pub(super) fn fold_usage(&mut self, id: AccountId) {
        if !self.usage_shut.remove(&id) {
            self.usage_shut.insert(id);
        }
    }
}

/// Open the sheet on `section`, or on the one it was last on. The keys start in the section list;
/// nothing of the list's keeps them (its `?` sheet, a text field: [`MenuState::cover_list`]).
pub fn open_settings(st: &mut MenuState, section: Option<Section>) {
    st.cover_list();
    st.layer = Layer::Settings;
    st.row = 0;
    st.sheet.zone = SheetZone::Nav;
    st.sheet.keys = false;
    st.sheet.when = None;
    st.sheet.leaving = None;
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
        Section::Daemon => (String::new(), Page::Daemon(daemon_page(cx))),
        Section::Permissions => (
            s("How long an agent waits, and what it can do without asking."),
            Page::Permissions(Box::new(permissions(live, st))),
        ),
        Section::Usage => (
            s("Your plan limits, as each provider's CLI reports them."),
            Page::Usage(UsagePage {
                accounts: usage(live, st),
                add: AddAccount {
                    focused: st.sheet.zone == SheetZone::Page && st.row >= live.accounts.len(),
                    form: st.sheet.adding.as_ref().map(|n| AccountForm {
                        name: n.name.clone(),
                        folder: n.folder.clone(),
                        on: match st.editing {
                            Editing::NewAccount(f) => Some(f),
                            _ => None,
                        },
                        refused: n.refused.clone(),
                        is_new: n.is_new,
                    }),
                },
            }),
        ),
        Section::Cost => {
            let (range, c) = cost_section(live, st);
            (range, Page::Cost(Box::new(c)))
        }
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
        subtitle,
        page,
    }
}

/// The Daemon page: what the sidebar's daemon card sums up, in full (menu.js 738-740), and every
/// command that runs in the background.
fn daemon_page(cx: &Ctx) -> Daemon {
    let live = cx.live;
    let shells = (live.shells.iter())
        .map(|s| RunningShell {
            id: s.id,
            command: crate::derive::command_line(s),
            place: shell_place(live, s),
            time: crate::derive::run_time((live.now_ms - s.started_at) / 1000),
        })
        .collect();
    let rows = [
        ("Status", s(daemon_state(live).1)),
        ("Canvases and chats", daemon_counts(cx)),
        ("Socket", live.socket.clone()),
        ("Data", live.data_dir.clone()),
    ]
    .map(|(l, v)| (s(l), v))
    .into();
    Daemon { rows, shells }
}

/// The canvas and chat of a running shell; a chat or branch can be gone while it runs on.
fn shell_place(live: &Live, shell: &clerse_protocol::Shell) -> String {
    let project = live.projects.iter().find(|p| p.id == shell.project_id);
    let canvas = project.map_or("a deleted canvas", |p| p.name.as_str());
    let Some(nodes) = live.nodes.get(&shell.project_id) else {
        return canvas.into();
    };
    let has = |id| nodes.iter().find(|n| n.id == id);
    let chat = match (has(shell.chat_id), has(shell.parent_node_id)) {
        (Some(chat), Some(_)) => (chat.content.title.clone())
            .unwrap_or_else(|| crate::derive::title_of(&chat.content.text)),
        (Some(_), None) => "its branch was deleted".into(),
        (None, _) => "its chat was deleted".into(),
    };
    format!("{canvas} \u{b7} {chat}")
}

/// The Permissions page (menu.js `makePerms`): the timeout and what a timeout does,
/// then the always-allowed tools the daemon keeps. misc-7's toggles and per-tool timeouts have no
/// backend and are gone (never invented). The focus mark shows only while the keys are
/// on the page.
fn permissions(live: &Live, st: &MenuState) -> Permissions {
    let row = (st.sheet.zone == SheetZone::Page).then(|| st.row.min(last_row(live)));
    let value = timeout_of(live);
    Permissions {
        timeout: SliderSetting {
            label: s("Approval timeout"),
            description: s("10 to 120 s"),
            min: *SLIDER.start() as u32,
            max: *SLIDER.end() as u32,
            step: TIMEOUT_STEP as u32,
            value: value.clamp(*SLIDER.start(), *SLIDER.end()) as u32,
            shown: value as u32,
            unit: s("s"),
            focused: row == Some(ROW_TIMEOUT),
        },
        questions_wait: live.questions_wait.unwrap_or(true),
        when_passes: DropdownSetting {
            label: s("When the timeout passes"),
            options: WHEN.iter().map(|(n, d, _)| (s(n), s(d))).collect(),
            selected: when_index(live),
            focused: row == Some(ROW_WHEN),
            open: st.sheet.when,
        },
        rules: rule_rows(live, st, row),
        folders: folders(live)
            .map(|f| FolderRow {
                project_id: f.project_id,
                project: project_name(live, f.project_id),
                used: f.claude == FolderChoice::Yes,
            })
            .collect(),
    }
}

/// The always-allowed tools, newest first, with the one just removed collapsing where it was.
fn rule_rows(live: &Live, st: &MenuState, row: Option<usize>) -> Vec<AllowedRow> {
    let tz = &live.tz.0;
    let local = |ms: i64| {
        tz.to_datetime(jiff::Timestamp::from_millisecond(ms).unwrap_or(jiff::Timestamp::UNIX_EPOCH))
    };
    let now = local(live.now_ms);
    let row_of = |r: &AllowRule, i: usize, leaving: bool| {
        let at = local(r.created_at);
        let since = if at.date() == now.date() {
            at.strftime("%-H:%M")
        } else if at.year() == now.year() {
            at.strftime("%b %-d")
        } else {
            at.strftime("%b %-d %Y")
        };
        AllowedRow {
            id: r.id,
            glyph: match r.kind {
                ToolKind::Command => Glyph::Terminal,
                ToolKind::Edit => Glyph::FileDiff,
                ToolKind::Web => Glyph::BookOpen,
                ToolKind::Search => Glyph::Search,
                _ => Glyph::Wrench,
            },
            tool: r.tool.clone(),
            project: project_name(live, r.project_id),
            since: since.to_string(),
            focused: !leaving && row == Some(FIRST_RULE + i),
            leaving,
        }
    };
    let mut rows: Vec<AllowedRow> = live
        .allow_rules
        .iter()
        .enumerate()
        .map(|(i, r)| row_of(r, i, false))
        .collect();
    if let Some((r, i)) = &st.sheet.leaving
        && !live.allow_rules.iter().any(|x| x.id == r.id)
    {
        rows.insert((*i).min(rows.len()), row_of(r, 0, true));
    }
    rows
}

/// Shown on a Usage row once its `resets_at` has passed with no newer CLI report.
const RESET_STALE: &str = "Reset, no report since";

/// The Usage page (menu.js 739-746): a block per account, in `account.list` order. Focus and folds
/// are the sheet's.
fn usage(live: &Live, st: &MenuState) -> Vec<Usage> {
    let focused = (st.sheet.zone == SheetZone::Page).then_some(st.row);
    live.accounts
        .iter()
        .enumerate()
        .map(|(i, a)| {
            // A report without a window says no more than none.
            let report = live
                .usage
                .iter()
                .find(|u| u.account_id == a.id && !u.windows.is_empty());
            let rows = report.map_or_else(Vec::new, |u| {
                u.windows.iter().map(|w| usage_row(w, live)).collect()
            });
            let old =
                report.is_some_and(|u| u.refresh_failed || is_old(u.received_at, live.now_ms));
            let shut = st.sheet.usage_shut.contains(&a.id);
            Usage {
                account: a.id,
                driver: a.driver,
                name: a.name.clone(),
                updated: report.map_or_else(String::new, |u| {
                    let word = if old { "last known" } else { "updated" };
                    format!("{word} {}", relative_time(u.received_at, live.now_ms))
                }),
                old,
                summary: if shut { percents(&rows) } else { String::new() },
                shut,
                focused: focused == Some(i),
                renaming: (st.editing == Editing::Account(a.id)).then(|| st.text.clone()),
                rows,
            }
        })
        .collect()
}

/// A double click on account `id`'s name: it is edited in its place in the header.
pub(super) fn open_account_name(st: &mut MenuState, live: &Live, id: AccountId) {
    if let Some(row) = live.accounts.iter().position(|a| a.id == id) {
        st.sheet.zone = SheetZone::Page;
        st.row = row;
        st.text = live.accounts[row].name.clone();
        st.editing = Editing::Account(id);
    }
}

/// The daemon did not take `name` for account `id` (the toast says why): it is edited again, unless
/// something else has the keys by now.
pub fn rename_refused(st: &mut MenuState, accounts: &[Account], id: AccountId, name: &str) {
    let shows = st.layer == Layer::Settings && st.sheet.section == Section::Usage;
    if let Some(row) = accounts.iter().position(|a| a.id == id)
        && shows
        && st.editing == Editing::None
    {
        st.sheet.zone = SheetZone::Page;
        st.row = row;
        st.text = name.to_owned();
        st.editing = Editing::Account(id);
    }
}

/// The name field closes with what was typed: an empty or unchanged name keeps the old one. The
/// header shows the new name once the daemon says it (`accounts_updated`).
pub(super) fn rename_account(st: &mut MenuState, live: &Live, id: AccountId) -> Option<Action> {
    let name = std::mem::take(&mut st.text).trim().to_string();
    let old = live.accounts.iter().find(|a| a.id == id)?;
    (!name.is_empty() && name != old.name).then_some(Action::Send(Call::AccountUpdate {
        account_id: id,
        name: Some(name),
        bin: None,
        config_dir: None,
    }))
}

/// "Add a Claude account": its fields open, or `field` of the open ones takes the keys.
pub(super) fn open_new_account(st: &mut MenuState, live: &Live, field: AccountField) {
    st.sheet.zone = SheetZone::Page;
    st.row = live.accounts.len();
    st.sheet.adding.get_or_insert_default();
    st.editing = Editing::NewAccount(field);
}

/// Enter in the folder's field: ask the daemon for the account. It checks both fields; a second
/// Enter before its answer sends nothing.
pub(super) fn add_account(st: &mut MenuState) -> Option<Action> {
    let new = st.sheet.adding.as_mut().filter(|n| n.sent.is_none())?;
    new.refused = None;
    let folder = new.folder.trim();
    let call = Call::AccountAdd {
        driver: Driver::Claude,
        name: new.name.trim().to_string(),
        bin: None,
        config_dir: (!folder.is_empty()).then(|| folder.to_string()),
    };
    new.sent = Some(call.clone());
    Some(Action::Send(call))
}

/// The daemon's answer to `call`, the account a form sent. Added: the form closes (the block comes
/// with `accounts_updated`). Refused: it says why and keeps what was typed. False: the form that sent
/// it is closed, so the reason is not shown here.
pub fn account_answered(st: &mut MenuState, call: &Call, refused: Option<String>) -> bool {
    let sent_it = |n: &&mut NewAccount| n.sent.as_ref() == Some(call);
    let Some(new) = st.sheet.adding.as_mut().filter(sent_it) else {
        return false;
    };
    new.sent = None;
    if let Some(why) = refused {
        new.refused = Some(sentence(&why));
        return true;
    }
    st.sheet.adding = None;
    if matches!(st.editing, Editing::NewAccount(_)) {
        st.editing = Editing::None;
    }
    true
}

/// A folded account's percentages, after its name (`34% · 21%`).
fn percents(rows: &[UsageRow]) -> String {
    let all: Vec<String> = rows.iter().map(|r| format!("{}%", r.percent)).collect();
    all.join(" \u{00b7} ")
}

/// A window in its CLI's words, after the models it counts if those are not all. Past its reset
/// the last report is stale: nothing is used of the new window until the CLI says so.
fn usage_row(w: &UsageWindow, live: &Live) -> UsageRow {
    let expired = w.resets_at.is_some_and(|at| at <= live.now_ms);
    UsageRow {
        label: match &w.group {
            Some(models) => format!("{models} \u{00b7} {}", w.label),
            None => w.label.clone(),
        },
        resets: match w.resets_at {
            Some(_) if expired => s(RESET_STALE),
            Some(at) => resets(at, live.now_ms, &live.tz.0),
            None => String::new(),
        },
        percent: if expired { 0 } else { pct_of(w.used) },
    }
}

fn pct_of(u: f64) -> u8 {
    if u.is_finite() {
        (u.clamp(0.0, 1.0) * 100.0).round() as u8
    } else {
        0
    }
}

/// When a window that has not reset yet will (menu.js 557): how long until then under a day
/// (`Resets in 3 h 12 min`), else the day and time in the user's zone (`Resets Mon 9:00`).
fn resets(at: i64, now_ms: i64, tz: &jiff::tz::TimeZone) -> String {
    const DAY_MIN: i64 = 24 * 60;
    let mins = ((at - now_ms) / 60_000).max(1);
    match (mins / 60, mins % 60) {
        _ if mins >= DAY_MIN => {
            let at = tz.to_datetime(
                jiff::Timestamp::from_millisecond(at).unwrap_or(jiff::Timestamp::UNIX_EPOCH),
            );
            format!("Resets {}", at.strftime("%a %-H:%M"))
        }
        (0, m) => format!("Resets in {m} min"),
        (h, 0) => format!("Resets in {h} h"),
        (h, m) => format!("Resets in {h} h {m:02} min"),
    }
}

const EM_DASH: &str = "\u{2014}";
const COST_TOP_ROWS: usize = 5;

/// Exact USD with thousands commas for table cells and tooltips (menu.js `cents` 585).
pub(super) fn format_cents(v: f64) -> String {
    let v = if v.is_finite() && v > 0.0 { v } else { 0.0 };
    let total_cents = (v * 100.0).round() as u64;
    let dollars = total_cents / 100;
    let cents = total_cents % 100;
    format!("${}.{cents:02}", with_commas(dollars))
}

fn with_commas(n: u64) -> String {
    let digits = n.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Headline USD: `$1.2k` at >= 1000, rounded whole dollars at >= 1, exact cents for small real
/// spend under $1 so a first cheap turn does not read `$0` (menu.js `money` 586).
pub(super) fn format_money(v: f64) -> String {
    if !v.is_finite() || v <= 0.0 {
        return s("$0");
    }
    if v >= 1_000.0 {
        format!("${:.1}k", v / 1_000.0)
    } else if v >= 1.0 {
        format!("${}", v.round() as u64)
    } else {
        format_cents(v)
    }
}

/// Compact token count in whole thousands, "12k" (menu.js `ctok` 587); a chat's own says "11.8k"
/// (`derive::format_tokens`).
pub(super) fn whole_tokens(v: u64) -> String {
    if v >= 1_000_000_000 {
        format!("{:.1}B", v as f64 / 1e9)
    } else if v >= 1_000_000 {
        format!("{:.1}M", v as f64 / 1e6)
    } else if v >= 1_000 {
        format!("{}k", (v as f64 / 1e3).round() as u64)
    } else {
        v.to_string()
    }
}

fn format_range(first: jiff::civil::Date, last: jiff::civil::Date) -> String {
    format!(
        "{} \u{2013} {}, {}",
        first.strftime("%b %-d"),
        last.strftime("%b %-d"),
        last.year()
    )
}

fn default_date_range(now_ms: i64, tz: &jiff::tz::TimeZone) -> String {
    let last = tz
        .to_datetime(
            jiff::Timestamp::from_millisecond(now_ms).unwrap_or(jiff::Timestamp::UNIX_EPOCH),
        )
        .date();
    let first = last.checked_sub(jiff::Span::new().days(29)).unwrap_or(last);
    format_range(first, last)
}

/// The three token cells when nothing is known.
fn no_tokens() -> [CostTokenCell; 3] {
    ["Input \u{00b7} uncached", "Input \u{00b7} cached", "Output"].map(|label| CostTokenCell {
        label: s(label),
        value: s(EM_DASH),
        sub: String::new(),
    })
}

/// The Cost page and its date-range subtitle (menu.js `costHtml` 589-626, Claude only).
fn cost_section(live: &Live, st: &MenuState) -> (String, Cost) {
    let by = st.sheet.cost_by;
    let empty_cost = || Cost {
        empty: true,
        priced: false,
        total: s("$0"),
        note: None,
        provider_sub: s("100%"),
        token_cells: no_tokens(),
        y_max: s("$0"),
        max_day_usd: 0.0,
        avg_cents: s("$0.00"),
        days: vec![],
        by,
        rows: vec![],
    };

    let Some(rep) = &live.cost_report else {
        return (default_date_range(live.now_ms, &live.tz.0), empty_cost());
    };
    let parsed_dates: Vec<Option<jiff::civil::Date>> = rep
        .days
        .iter()
        .map(|d| d.day.parse::<jiff::civil::Date>().ok())
        .collect();
    let range = match (
        parsed_dates.first().copied().flatten(),
        parsed_dates.last().copied().flatten(),
    ) {
        (Some(first), Some(last)) => format_range(first, last),
        _ => default_date_range(live.now_ms, &live.tz.0),
    };
    let priced = rep.total_usd.is_finite() && rep.total_usd > 0.0;
    let told = rep.tokens.as_ref().map_or(0, |t| t.total());
    if !(priced || told > 0) || rep.days.is_empty() {
        return (range, empty_cost());
    }

    let tot = if priced { rep.total_usd } else { 0.0 };
    let (total, note) = if priced {
        let without = rep.turns_without_cost as usize;
        let note = format!(
            "without {}, whose price is unknown",
            plural(without, "reply", "replies")
        );
        (format_money(tot), (without > 0).then_some(note))
    } else {
        let total = format!("{} tokens", whole_tokens(told));
        (total, Some(s("no price reported")))
    };
    // The tile is Claude's alone, and only Claude tells a price.
    let others: u64 = (rep.by_model.iter())
        .filter(|m| m.usd <= 0.0)
        .filter_map(|m| m.tokens)
        .sum();
    let n = rep.days.len();
    let avg = tot / n as f64;
    let max_day_usd = rep
        .days
        .iter()
        .map(|d| d.usd)
        .fold(0.0_f64, |a, b| if b.is_finite() { a.max(b) } else { a });

    let (provider_sub, token_cells) = match &rep.tokens {
        Some(t) => {
            let inp = t.input_uncached.saturating_add(t.input_cached);
            let uncached_sub = if inp > 0 {
                format!(
                    "{}% of input",
                    (t.input_uncached as f64 / inp as f64 * 100.0).round() as u64
                )
            } else {
                String::new()
            };
            let cached_sub = if inp > 0 {
                let pct = (t.input_cached as f64 / inp as f64 * 100.0).round() as u64;
                match t.cache_saved_usd.filter(|&s| s.is_finite() && s >= 0.5) {
                    Some(saved) => {
                        format!("{pct}% of input \u{00b7} saved {}", format_money(saved))
                    }
                    None => format!("{pct}% of input"),
                }
            } else {
                String::new()
            };
            (
                format!(
                    "100% \u{00b7} {} tokens",
                    whole_tokens(told.saturating_sub(others))
                ),
                [
                    CostTokenCell {
                        label: s("Input \u{00b7} uncached"),
                        value: whole_tokens(t.input_uncached),
                        sub: uncached_sub,
                    },
                    CostTokenCell {
                        label: s("Input \u{00b7} cached"),
                        value: whole_tokens(t.input_cached),
                        sub: cached_sub,
                    },
                    CostTokenCell {
                        label: s("Output"),
                        value: whole_tokens(t.output),
                        sub: String::new(),
                    },
                ],
            )
        }
        None => (s("100%"), no_tokens()),
    };

    let days: Vec<CostDayBar> = rep
        .days
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let usd = if d.usd.is_finite() && d.usd > 0.0 {
                d.usd
            } else {
                0.0
            };
            let date = parsed_dates[i];
            let axis = if (n - 1 - i).is_multiple_of(7) {
                date.map_or_else(|| d.day.clone(), |dt| dt.strftime("%b %-d").to_string())
            } else {
                String::new()
            };
            let tip_date =
                date.map_or_else(|| d.day.clone(), |dt| dt.strftime("%a, %b %-d").to_string());
            let vs_avg_pct = if avg > 0.0 {
                ((usd / avg - 1.0) * 100.0).round() as i64
            } else {
                0
            };
            CostDayBar {
                usd,
                cents: format_cents(usd),
                axis,
                tip_date,
                vs_avg_pct,
            }
        })
        .collect();

    let rows = cost_rows(rep, tot, by);

    (
        range,
        Cost {
            empty: false,
            priced,
            total,
            note,
            provider_sub,
            token_cells,
            y_max: format_money(max_day_usd),
            max_day_usd,
            avg_cents: format_cents(avg),
            days,
            by,
            rows,
        },
    )
}

/// Top 5 rows plus an optional folded "Other" tail (menu.js 600-609).
fn cost_rows(rep: &clerse_protocol::CostReport, tot: f64, by: CostBy) -> Vec<CostRow> {
    let make = |name: String,
                detail: String,
                usd: f64,
                tokens: Option<u64>,
                show_icon: bool,
                other: bool| CostRow {
        name,
        detail,
        // No money told is unknown, not free.
        cost: match usd > 0.0 {
            true => format_cents(usd),
            false => s(EM_DASH),
        },
        share: match usd > 0.0 && tot > 0.0 {
            true => format!("{:.1}%", usd / tot * 100.0),
            false => s(EM_DASH),
        },
        tokens: tokens.map_or_else(|| s(EM_DASH), whole_tokens),
        show_icon,
        other,
    };
    let tail_tokens = |iter: &[Option<u64>]| -> Option<u64> {
        let mut any = false;
        let mut sum = 0_u64;
        for &t in iter {
            if let Some(v) = t {
                any = true;
                sum = sum.saturating_add(v);
            }
        }
        any.then_some(sum)
    };
    match by {
        CostBy::Canvas => {
            let mut rows: Vec<CostRow> = rep
                .by_canvas
                .iter()
                .take(COST_TOP_ROWS)
                .map(|c| {
                    let chats = plural(c.chats as usize, "chat", "chats");
                    let detail = if c.branches > 0 {
                        format!(
                            "{chats} \u{00b7} {}",
                            plural(c.branches as usize, "branch", "branches")
                        )
                    } else {
                        chats
                    };
                    make(c.name.clone(), detail, c.usd, c.tokens, false, false)
                })
                .collect();
            if rep.by_canvas.len() > COST_TOP_ROWS {
                let rest = &rep.by_canvas[COST_TOP_ROWS..];
                let usd: f64 = rest.iter().map(|c| c.usd).sum();
                let toks: Vec<Option<u64>> = rest.iter().map(|c| c.tokens).collect();
                rows.push(make(
                    s("Other"),
                    format!(
                        "{} more {}",
                        rest.len(),
                        if rest.len() == 1 {
                            "canvas"
                        } else {
                            "canvases"
                        }
                    ),
                    usd,
                    tail_tokens(&toks),
                    false,
                    true,
                ));
            }
            rows
        }
        CostBy::Section => {
            let mut rows: Vec<CostRow> = rep
                .by_chat
                .iter()
                .take(COST_TOP_ROWS)
                .map(|c| {
                    let detail = if c.branches > 0 {
                        format!(
                            "{} \u{00b7} {}",
                            c.project_name,
                            plural(c.branches as usize, "branch", "branches")
                        )
                    } else {
                        c.project_name.clone()
                    };
                    make(c.name.clone(), detail, c.usd, c.tokens, false, false)
                })
                .collect();
            if rep.by_chat.len() > COST_TOP_ROWS {
                let rest = &rep.by_chat[COST_TOP_ROWS..];
                let usd: f64 = rest.iter().map(|c| c.usd).sum();
                let toks: Vec<Option<u64>> = rest.iter().map(|c| c.tokens).collect();
                rows.push(make(
                    s("Other"),
                    format!(
                        "{} more {}",
                        rest.len(),
                        if rest.len() == 1 { "chat" } else { "chats" }
                    ),
                    usd,
                    tail_tokens(&toks),
                    false,
                    true,
                ));
            }
            rows
        }
        CostBy::Model => {
            let mut rows: Vec<CostRow> = rep
                .by_model
                .iter()
                .take(COST_TOP_ROWS)
                .map(|m| {
                    let claude = m.usd > 0.0;
                    let detail = s(if claude { AGENT } else { "No price reported" });
                    make(m.model.clone(), detail, m.usd, m.tokens, claude, false)
                })
                .collect();
            if rep.by_model.len() > COST_TOP_ROWS {
                let rest = &rep.by_model[COST_TOP_ROWS..];
                let usd: f64 = rest.iter().map(|m| m.usd).sum();
                let toks: Vec<Option<u64>> = rest.iter().map(|m| m.tokens).collect();
                rows.push(make(
                    s("Other"),
                    format!(
                        "{} more {}",
                        rest.len(),
                        if rest.len() == 1 { "model" } else { "models" }
                    ),
                    usd,
                    tail_tokens(&toks),
                    false,
                    true,
                ));
            }
            rows
        }
    }
}

/// menu.js `SETTINGS_KEYS`.
pub(super) fn settings_keys() -> KeysSheet {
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

/// ctrl-h and ctrl-l, caught before every other key while the sheet shows (menu.js `onKey`): the
/// keys go to the section list or the page. A page that has no rows stays where it is, and
/// ctrl-l on the page does nothing. Leaving the page drops what it had open (see
/// [`MenuState::drop_open_choice`]).
pub(super) fn focus_sheet(st: &mut MenuState, page: bool) {
    if page {
        if st.sheet.section.has_rows() && st.sheet.zone != SheetZone::Page {
            st.sheet.zone = SheetZone::Page;
            st.row = 0;
        }
    } else {
        st.sheet.zone = SheetZone::Nav;
        st.drop_open_choice();
    }
}

/// A key on the sheet (after an open field took its own).
pub(super) fn settings_key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    // `d d` needs its two presses in a row; a removed rule's collapse ends with any key.
    let armed = st.armed.take();
    st.sheet.leaving = None;
    // An open "When the timeout passes" has every key (menu.js `key`: `if (open)`).
    if let Some(cur) = st.sheet.when {
        match key {
            "j" | "down" => st.sheet.when = Some((cur + 1).min(WHEN.len() - 1)),
            "k" | "up" => st.sheet.when = Some(cur.saturating_sub(1)),
            "enter" => return pick_when(st, live, cur),
            "escape" => st.sheet.when = None,
            _ => {}
        }
        return None;
    }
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
                // menu.js 1130: `c` on Cost cycles Canvas -> Section -> Model.
                "c" if st.sheet.section == Section::Cost => {
                    st.sheet.cost_by = st.sheet.cost_by.next();
                }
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
        SheetZone::Page => match st.sheet.section {
            Section::Usage => usage_key(st, live, key),
            Section::Permissions => permissions_key(st, live, key, armed),
            // Pages without rows never take the keys (`has_rows`).
            Section::Daemon | Section::Cost => None,
        },
    }
}

/// A key on the Usage page (menu.js `setKey` 1136-1144): j / k pick an account, or the row that
/// adds one after them, and stop at the ends; Enter or Space folds or opens it, h folds, l opens.
fn usage_key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    let last = live.accounts.len();
    st.row = st.row.min(last);
    let Some(id) = live.accounts.get(st.row).map(|a| a.id) else {
        match key {
            "k" | "up" => st.row = st.row.saturating_sub(1),
            "enter" | " " | "space" => open_new_account(st, live, AccountField::Name),
            _ => {}
        }
        return None;
    };
    match key {
        "j" | "down" => st.row = (st.row + 1).min(last),
        "k" | "up" => st.row = st.row.saturating_sub(1),
        "enter" | " " | "space" => st.sheet.fold_usage(id),
        "h" | "left" => {
            st.sheet.usage_shut.insert(id);
        }
        "l" | "right" => {
            st.sheet.usage_shut.remove(&id);
        }
        _ => {}
    }
    None
}

/// A key on the Permissions page (menu.js `makePerms` `key`).
fn permissions_key(
    st: &mut MenuState,
    live: &Live,
    key: &str,
    armed: Option<char>,
) -> Option<Action> {
    // A rule removed under the cursor leaves it on the row that took its place.
    let last = last_row(live);
    st.row = st.row.min(last);
    match key {
        "j" | "down" => {
            st.row = (st.row + 1).min(last);
            None
        }
        "k" | "up" => {
            st.row = st.row.saturating_sub(1);
            None
        }
        "h" | "l" | "left" | "right" if st.row == ROW_TIMEOUT => {
            let v = timeout_of(live);
            let v = if matches!(key, "h" | "left") {
                v.saturating_sub(TIMEOUT_STEP)
            } else {
                v + TIMEOUT_STEP
            };
            Some(timeout_set(v.clamp(*SLIDER.start(), *SLIDER.end())))
        }
        "enter" if st.row == ROW_WHEN => {
            st.sheet.when = Some(when_index(live));
            None
        }
        "d" if st.row >= FIRST_RULE && armed == Some('d') => {
            remove_rule(st, live, st.row - FIRST_RULE)
        }
        "d" if st.row >= FIRST_RULE => {
            st.armed = Some('d');
            None
        }
        // menu.js `setKey`: `u` on the page takes back the Hub's newest action (a removed rule
        // comes back), ctrl-r does it again.
        "u" => Some(Action::Undo),
        "ctrl-r" => Some(Action::Redo),
        _ => None,
    }
}
