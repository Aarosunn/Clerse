use std::ops::RangeInclusive;

mod agents;

use super::*;
use crate::derive::{is_old, plain_line, relative_time};
use crate::state::sentence;
use clerse_protocol::{AllowRule, Driver, FolderAnswered, FolderChoice, RulesGo, UsageWindow};
use std::path::Path;

use agents::agents_page;
pub use agents::{
    AgentSetting, AgentSettings, agent_setting_answered, agent_setting_changed,
    agent_setting_refused,
};
pub(super) use agents::{
    AgentsState, LIMIT_LETTERS, enter_limit, finish_limit, on_agents, set_for_agents, type_limit,
    usual_limit,
};

pub(super) fn timeout_of(live: &Live) -> u64 {
    live.timeout_secs
        .unwrap_or(clerse_protocol::PERMISSION_TIMEOUT_DEFAULT_SECS.into())
        .clamp(1, clerse_protocol::PERMISSION_TIMEOUT_MAX_SECS.into())
}

pub(super) const SLIDER: RangeInclusive<u64> = 10..=120;

pub(super) const ROW_TIMEOUT: usize = 0;
pub(super) const ROW_WHEN: usize = 1;
pub(super) const FIRST_RULE: usize = 2;

pub(super) const WHEN: [(&str, &str, &str); 2] = [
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

pub(super) fn set_questions_wait(waits: bool) -> Action {
    Action::Send(Box::new(Call::SettingsSet {
        scope: s("global"),
        key: s("questions_wait"),
        value: json!(waits),
    }))
}

pub const FIGURES: [(&str, &str, bool); 2] = [
    (
        "Draw them",
        "Agents may draw a figure where it explains better than text. They learn it at the start of a chat.",
        true,
    ),
    (
        "Show the text",
        "New chats are not told about figures, and every figure shows as its text.",
        false,
    ),
];

pub(super) fn set_figures(draws: bool) -> Action {
    Action::Send(Box::new(Call::SettingsSet {
        scope: s("global"),
        key: s("figures"),
        value: json!(draws),
    }))
}

pub(super) fn set_agent_talk(how: crate::chat::agents::AgentTalk) -> Action {
    Action::Send(Box::new(Call::SettingsSet {
        scope: s("global"),
        key: s(crate::state::AGENT_TALK),
        value: json!(how.key()),
    }))
}

pub const RULES_GO: [(&str, &str, RulesGo); 3] = [
    ("In Clerse", "The repo stays clean.", RulesGo::Clerse),
    (
        "In Clerse, linked into the repo",
        "Plain claude in the repo reads them too. Git does not show the link.",
        RulesGo::Linked,
    ),
    (
        "In the repo",
        "Agents write them there, as without Clerse.",
        RulesGo::Repo,
    ),
];

pub(super) fn on_rules(st: &MenuState) -> bool {
    st.layer == Layer::Settings && st.sheet.section == Section::Rules
}

pub(super) fn pick_rules(
    st: &mut MenuState,
    live: &Live,
    project_id: ProjectId,
    rules_go: RulesGo,
) -> Option<Action> {
    st.sheet.rules_open = None;
    let project = live.projects.iter().find(|p| p.id == project_id)?;
    if st.sheet.rules_sent.contains_key(&project_id) {
        return None;
    }
    let refused = st.sheet.rules_refused.remove(&project_id).is_some();
    if project.rules_go == rules_go && !refused {
        return None;
    }
    st.sheet.rules_sent.insert(project_id, rules_go);
    Some(Action::Send(Box::new(Call::ProjectUpdate {
        project_id,
        collection_id: None,
        state: None,
        rules_go: Some(rules_go),
    })))
}

pub fn rules_answered(st: &mut MenuState, project_id: ProjectId) {
    st.sheet.rules_sent.remove(&project_id);
}

pub fn rules_refused(st: &mut MenuState, project_id: ProjectId, why: &str) -> bool {
    rules_answered(st, project_id);
    let shows = on_rules(st);
    if shows {
        st.sheet.rules_refused.insert(project_id, sentence(why));
    }
    shows
}

fn rules_page(cx: &Ctx) -> RulesPage {
    let on_canvas = cx.live.nodes.on_canvas.as_ref().map(|(id, _)| *id);
    let cursor = cx.ws().map(|w| w.p.id);
    let from = cx.s.alone.then_some(on_canvas).flatten().or(cursor);
    let others = (cx.all.iter()).filter(|w| w.p.state.is_active() && Some(w.p.id) != from);
    RulesPage {
        from: (cx.all.iter())
            .find(|w| Some(w.p.id) == from)
            .map(|w| rules_row(cx, w.p)),
        others: others.map(|w| rules_row(cx, w.p)).collect(),
    }
}

fn rules_row(cx: &Ctx, p: &clerse_protocol::Project) -> RulesRow {
    let sheet = &cx.s.sheet;
    let sent = sheet.rules_sent.get(&p.id);
    let shown = sent.copied().unwrap_or(p.rules_go);
    let refused = sheet.rules_refused.get(&p.id);
    let lines = match refused {
        Some(why) => vec![why.clone()],
        None if sent.is_none() && p.rules_go == RulesGo::Linked => not_linked(cx.live, p.id),
        None => vec![],
    };
    RulesRow {
        project_id: p.id,
        name: p.name.clone(),
        choice: RULES_GO.iter().position(|(_, _, go)| *go == shown),
        busy: sent.is_some(),
        open: sheet.rules_open == Some(p.id),
        lines,
        refused: refused.is_some(),
    }
}

fn not_linked(live: &Live, project_id: ProjectId) -> Vec<String> {
    let Some(repos) = live.not_linked.get(&project_id) else {
        return vec![];
    };
    let paths: Vec<&str> = repos.iter().map(|(path, _)| path.as_str()).collect();
    let names = clerse_protocol::folder_names(&paths);
    (names.iter().zip(repos))
        .map(|(name, (_, why))| format!("No link in {name}: {why}."))
        .collect()
}

pub(super) fn when_index(live: &Live) -> usize {
    usize::from(live.on_timeout.as_deref() == Some(WHEN[1].2))
}

pub(super) fn on_permissions(st: &MenuState) -> bool {
    st.layer == Layer::Settings && st.sheet.section == Section::Permissions
}

pub(super) fn last_row(live: &Live) -> usize {
    (FIRST_RULE + live.allow_rules.len())
        .saturating_sub(1)
        .max(ROW_WHEN)
}

pub(super) fn timeout_set(v: u64) -> Action {
    Action::Send(Box::new(Call::SettingsSet {
        scope: s("global"),
        key: s("permission_timeout_secs"),
        value: json!(v),
    }))
}

pub(super) fn pick_when(st: &mut MenuState, i: usize) -> Option<Action> {
    st.sheet.when = None;
    let (_, _, value) = WHEN.get(i)?;
    Some(Action::Send(Box::new(Call::SettingsSet {
        scope: s("global"),
        key: s(ON_TIMEOUT),
        value: json!(value),
    })))
}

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

fn folders<'a>(live: &'a Live<'_>) -> impl Iterator<Item = &'a FolderAnswered> {
    (live.folders.iter()).filter(|f| f.driver == Driver::Claude)
}

pub(super) fn turn_folder(live: &Live, shown: &FolderAnswered) -> Option<Action> {
    let now = folders(live).find(|f| *f == shown)?;
    let project_id = match now.project_id {
        0 => live.projects.first()?.id,
        its => its,
    };
    let claude = match now.answer {
        FolderChoice::Yes => FolderChoice::No,
        FolderChoice::No => FolderChoice::Yes,
    };
    let seen = None;
    Some(Action::Send(Box::new(Call::FolderAnswer {
        project_id,
        path: now.path.clone(),
        driver: Driver::Claude,
        answer: claude,
        seen,
    })))
}

fn folder_row(live: &Live, f: &FolderAnswered) -> FolderRow {
    let of_no_workspace = f.path.as_deref().filter(|_| f.project_id == 0);
    FolderRow {
        name: match of_no_workspace {
            Some(path) => {
                let name = Path::new(path).file_name().and_then(|n| n.to_str());
                plain_line(name.unwrap_or(path))
            }
            None => project_name(live, f.project_id),
        },
        path: of_no_workspace.map(|p| plain_line(&crate::state::tildify(p, live.home.as_deref()))),
        answered: f.clone(),
    }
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
            Section::Agents => "Agents",
            Section::Usage => "Usage",
            Section::Cost => "Cost",
            Section::Replies => "Replies",
            Section::Rules => "Rules",
            Section::Debug => "Debug",
        }
    }

    fn glyph(self) -> Glyph {
        match self {
            Section::Daemon => Glyph::Server,
            Section::Permissions => Glyph::Alert,
            Section::Agents => Glyph::Bot,
            Section::Usage => Glyph::Gauge,
            Section::Cost => Glyph::Coins,
            Section::Replies => Glyph::Message,
            Section::Rules => Glyph::BookOpen,
            Section::Debug => Glyph::Bug,
        }
    }

    pub(super) fn has_rows(self) -> bool {
        matches!(self, Section::Permissions | Section::Usage)
    }

    fn moved(self, d: isize) -> Section {
        let i = Self::ALL.iter().position(|&x| x == self).unwrap_or(0) as isize;
        Self::ALL[(i + d).clamp(0, Self::ALL.len() as isize - 1) as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SheetZone {
    #[default]
    Nav,
    Page,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SheetState {
    pub section: Section,
    pub zone: SheetZone,
    pub keys: bool,
    pub when: Option<usize>,
    pub rules_open: Option<ProjectId>,
    pub rules_sent: HashMap<ProjectId, RulesGo>,
    pub rules_refused: HashMap<ProjectId, String>,
    pub leaving: Option<(AllowRule, usize)>,
    pub usage_shut: HashSet<AccountId>,
    pub agents: AgentsState,
    pub adding: Option<NewAccount>,
    pub cost_by: CostBy,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewAccount {
    name: String,
    folder: String,
    sent: Option<Call>,
    refused: Option<String>,
    looked_for: String,
    is_new: bool,
}

impl NewAccount {
    pub(super) fn typing(&mut self, field: AccountField) -> &mut String {
        self.refused = None;
        match field {
            AccountField::Name => &mut self.name,
            AccountField::Folder => &mut self.folder,
        }
    }
}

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
    pub(super) fn fold_usage(&mut self, id: AccountId) {
        if !self.usage_shut.remove(&id) {
            self.usage_shut.insert(id);
        }
    }
}

pub fn open_settings(st: &mut MenuState, section: Option<Section>) {
    st.cover_list();
    st.layer = Layer::Settings;
    st.row = 0;
    st.sheet.zone = SheetZone::Nav;
    st.sheet.keys = false;
    st.sheet.when = None;
    st.sheet.leaving = None;
    st.sheet.rules_refused.clear();
    st.sheet.agents.start_over();
    if let Some(s) = section {
        st.sheet.section = s;
    }
}

pub(super) fn close_settings(st: &mut MenuState) {
    focus_sheet(st, false);
    st.layer = Layer::None;
    st.row = 0;
    st.sheet.keys = false;
}

pub(super) fn settings(cx: &Ctx) -> Settings {
    let (live, st) = (cx.live, cx.s);
    let section = st.sheet.section;
    let (subtitle, page) = match section {
        Section::Daemon => (String::new(), Page::Daemon(daemon_page(cx))),
        Section::Permissions => (
            s("How long an agent waits, and what it can do without asking."),
            Page::Permissions(Box::new(permissions(live, st))),
        ),
        Section::Agents => (
            s("What agents may do with your chats, and how much of it."),
            Page::Agents(agents_page(live, st)),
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
        Section::Replies => (
            s("What agents may put into their answers."),
            Page::Replies(live.figures.unwrap_or(true)),
        ),
        Section::Rules => (
            s("Where each project keeps the rules its agents write."),
            Page::Rules(rules_page(cx)),
        ),
        Section::Debug => (
            s("Looks to try, until one of them stays."),
            Page::Debug(live.agent_talk.unwrap_or_default()),
        ),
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
        ("Socket", live.socket.to_string()),
        ("Data", live.data_dir.to_string()),
    ]
    .map(|(l, v)| (s(l), v))
    .into();
    Daemon { rows, shells }
}

fn shell_place(live: &Live, shell: &clerse_protocol::Shell) -> String {
    let project = live.projects.iter().find(|p| p.id == shell.project_id);
    let canvas = project.map_or("a deleted canvas", |p| p.name.as_str());
    let Some(nodes) = live.nodes.of(shell.project_id) else {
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
        folders: folders(live).map(|f| folder_row(live, f)).collect(),
    }
}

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

const RESET_STALE: &str = "Reset, no report since";

fn usage(live: &Live, st: &MenuState) -> Vec<Usage> {
    let focused = (st.sheet.zone == SheetZone::Page).then_some(st.row);
    live.accounts
        .iter()
        .enumerate()
        .map(|(i, a)| {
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

pub(super) fn open_account_name(st: &mut MenuState, live: &Live, id: AccountId) {
    if let Some(row) = live.accounts.iter().position(|a| a.id == id) {
        st.sheet.zone = SheetZone::Page;
        st.row = row;
        st.text = live.accounts[row].name.clone();
        st.editing = Editing::Account(id);
    }
}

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

pub(super) fn rename_account(st: &mut MenuState, live: &Live, id: AccountId) -> Option<Action> {
    let name = std::mem::take(&mut st.text).trim().to_string();
    let old = live.accounts.iter().find(|a| a.id == id)?;
    (!name.is_empty() && name != old.name).then_some(Action::Send(Box::new(Call::AccountUpdate {
        account_id: id,
        name: Some(name),
        bin: None,
        config_dir: None,
    })))
}

pub(super) fn open_new_account(st: &mut MenuState, live: &Live, field: AccountField) {
    st.sheet.zone = SheetZone::Page;
    st.row = live.accounts.len();
    st.sheet.adding.get_or_insert_default();
    st.editing = Editing::NewAccount(field);
}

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
    Some(Action::Send(Box::new(call)))
}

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

fn percents(rows: &[UsageRow]) -> String {
    let all: Vec<String> = rows.iter().map(|r| format!("{}%", r.percent)).collect();
    all.join(" \u{00b7} ")
}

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

fn no_tokens() -> [CostTokenCell; 3] {
    ["Input \u{00b7} uncached", "Input \u{00b7} cached", "Output"].map(|label| CostTokenCell {
        label: s(label),
        value: s(EM_DASH),
        sub: String::new(),
    })
}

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

    let Some(rep) = live.cost_report.as_deref() else {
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
    let told = rep
        .tokens
        .as_ref()
        .map_or(0, clerse_protocol::CostTokens::total);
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

fn cost_rows(rep: &clerse_protocol::CostReport, tot: f64, by: CostBy) -> Vec<CostRow> {
    let make = |name: String,
                detail: String,
                usd: f64,
                tokens: Option<u64>,
                show_icon: bool,
                other: bool| CostRow {
        name,
        detail,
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

pub(super) fn settings_key(st: &mut MenuState, live: &Live, key: &str) -> Option<Action> {
    let armed = st.armed.take();
    st.sheet.leaving = None;
    if let Some(cur) = st.sheet.when {
        match key {
            "j" | "down" => st.sheet.when = Some((cur + 1).min(WHEN.len() - 1)),
            "k" | "up" => st.sheet.when = Some(cur.saturating_sub(1)),
            "enter" => return pick_when(st, cur),
            "escape" => st.sheet.when = None,
            _ => {}
        }
        return None;
    }
    if st.sheet.rules_open.is_some() {
        if key == "escape" {
            st.sheet.rules_open = None;
        }
        return None;
    }
    if key == "?" {
        st.sheet.keys = !st.sheet.keys;
        return None;
    }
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
            Section::Daemon
            | Section::Agents
            | Section::Cost
            | Section::Replies
            | Section::Rules
            | Section::Debug => None,
        },
    }
}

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

fn permissions_key(
    st: &mut MenuState,
    live: &Live,
    key: &str,
    armed: Option<char>,
) -> Option<Action> {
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
        "u" => Some(Action::Undo),
        "ctrl-r" => Some(Action::Redo),
        _ => None,
    }
}
