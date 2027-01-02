use super::*;
use clerse_theme::components::Typing;

impl May {
    pub const ALL: [May; 6] = [
        May::List,
        May::Read,
        May::Open,
        May::Branch,
        May::Write,
        May::Start,
    ];

    pub fn key(self) -> &'static str {
        match self {
            May::List => "agents_may_list",
            May::Read => "agents_may_read",
            May::Open => "agents_may_open",
            May::Branch => "agents_may_branch",
            May::Write => "agents_may_write",
            May::Start => "agents_may_start",
        }
    }

    fn words(self) -> (&'static str, &'static str) {
        match self {
            May::List => (
                "See your chats",
                "The list of chats, not what is said in them.",
            ),
            May::Read => ("Read a chat", "What was said in another chat."),
            May::Open => (
                "Open a chat",
                "A new chat with a first message. You are asked each time.",
            ),
            May::Branch => (
                "Branch a chat",
                "A branch of their own chat with a first message. You are asked each time.",
            ),
            May::Write => ("Write to a chat", "A message that another chat answers."),
            May::Start => (
                "Start helpers",
                "Agents that do a part of the work and report back.",
            ),
        }
    }
}

impl Limit {
    pub const ALL: [Limit; 3] = [Limit::InRow, Limit::PerChat, Limit::InAll];

    pub fn key(self) -> &'static str {
        match self {
            Limit::InRow => "agent_messages_in_row",
            Limit::PerChat => "max_agents_per_chat",
            Limit::InAll => "max_agents",
        }
    }

    fn words(self) -> (&'static str, &'static str) {
        match self {
            Limit::InRow => ("Messages in a row", "In one chat, without a word from you."),
            Limit::PerChat => ("Helpers per chat", "At the same time."),
            Limit::InAll => ("Helpers in all", "At the same time, in all chats together."),
        }
    }

    fn range(self) -> RangeInclusive<u64> {
        match self {
            Limit::InRow => 1..=100,
            Limit::PerChat => 0..=10,
            Limit::InAll => 0..=30,
        }
    }

    fn usual(self) -> u64 {
        match self {
            Limit::InRow | Limit::InAll => 10,
            Limit::PerChat => 3,
        }
    }

    fn read(self, typed: &str) -> Option<u64> {
        let digits = typed.bytes().all(|b| b.is_ascii_digit());
        let number = typed.parse().ok().filter(|_| digits)?;
        self.range().contains(&number).then_some(number)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSetting {
    May(May, bool),
    Limit(Limit, u64),
}

impl AgentSetting {
    pub fn read(key: &str, value: &Value) -> Option<Self> {
        if let Some(may) = May::ALL.into_iter().find(|m| m.key() == key) {
            return Some(Self::May(may, value.as_bool().unwrap_or(true)));
        }
        let limit = Limit::ALL.into_iter().find(|l| l.key() == key)?;
        let number = value.as_u64().unwrap_or(limit.usual());
        Some(Self::Limit(limit, number))
    }

    pub fn set_by(call: &Call) -> Option<Self> {
        match call {
            Call::SettingsSet { scope, key, value } if scope == "global" => Self::read(key, value),
            _ => None,
        }
    }

    pub fn is_key(key: &str) -> bool {
        Self::keys().any(|k| k == key)
    }

    pub fn keys() -> impl Iterator<Item = &'static str> {
        (May::ALL.into_iter().map(May::key)).chain(Limit::ALL.into_iter().map(Limit::key))
    }

    fn key(self) -> &'static str {
        match self {
            Self::May(may, _) => may.key(),
            Self::Limit(limit, _) => limit.key(),
        }
    }

    fn value(self) -> Value {
        match self {
            Self::May(_, true) => Value::Null,
            Self::May(_, false) => json!(false),
            Self::Limit(limit, n) if n == limit.usual() => Value::Null,
            Self::Limit(_, n) => json!(n),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentSettings {
    off: HashSet<May>,
    limits: HashMap<Limit, u64>,
}

impl AgentSettings {
    fn may(&self, may: May) -> bool {
        !self.off.contains(&may)
    }

    fn limit(&self, limit: Limit) -> u64 {
        self.limits.get(&limit).copied().unwrap_or(limit.usual())
    }

    pub fn has(&self, setting: AgentSetting) -> bool {
        match setting {
            AgentSetting::May(may, on) => self.may(may) == on,
            AgentSetting::Limit(limit, n) => self.limit(limit) == n,
        }
    }

    pub fn put(&mut self, setting: AgentSetting) {
        match setting {
            AgentSetting::May(may, true) => {
                self.off.remove(&may);
            }
            AgentSetting::May(may, false) => {
                self.off.insert(may);
            }
            AgentSetting::Limit(limit, n) => {
                self.limits.insert(limit, n);
            }
        }
    }
}

pub(in crate::hub::live) const LIMIT_LETTERS: usize = 6;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentsState {
    sent: Vec<AgentSetting>,
    refused: HashMap<&'static str, String>,
    typed: HashMap<Limit, String>,
    types_over: bool,
}

impl AgentsState {
    pub(in crate::hub::live) fn typing(&mut self, limit: Limit) -> &mut String {
        self.refused.remove(limit.key());
        let typed = self.typed.entry(limit).or_default();
        if std::mem::take(&mut self.types_over) {
            typed.clear();
        }
        typed
    }

    pub(in crate::hub::live) fn forget_typed(&mut self, limit: Limit) {
        self.typed.remove(&limit);
    }

    pub(super) fn start_over(&mut self) {
        self.refused.clear();
        self.typed.clear();
    }

    fn is_bad(&self, limit: Limit) -> bool {
        let typed = self.typed.get(&limit).map_or("", |t| t.trim());
        !typed.is_empty() && limit.read(typed).is_none()
    }

    fn shown(&self, stored: &AgentSettings) -> AgentSettings {
        let mut shown = stored.clone();
        self.sent.iter().for_each(|s| shown.put(*s));
        shown
    }
}

pub(in crate::hub::live) fn on_agents(st: &MenuState) -> bool {
    st.layer == Layer::Settings && st.sheet.section == Section::Agents
}

pub(in crate::hub::live) fn set_for_agents(
    st: &mut MenuState,
    live: &Live,
    setting: AgentSetting,
) -> Option<Action> {
    let agents = &mut st.sheet.agents;
    agents.refused.remove(setting.key());
    if agents.shown(&live.agent_settings).has(setting) {
        return None;
    }
    agents.sent.push(setting);
    Some(Action::Send(Box::new(Call::SettingsSet {
        scope: s("global"),
        key: s(setting.key()),
        value: setting.value(),
    })))
}

pub(in crate::hub::live) fn type_limit(st: &mut MenuState, limit: Limit) {
    if st.editing != Editing::Limit(limit) || st.sheet.agents.is_bad(limit) {
        st.sheet.agents.types_over = true;
    }
    st.editing = Editing::Limit(limit);
}

pub(in crate::hub::live) fn finish_limit(
    st: &mut MenuState,
    live: &Live,
    limit: Limit,
) -> Option<Action> {
    st.editing = Editing::None;
    if st.sheet.agents.is_bad(limit) {
        return None;
    }
    let typed = st.sheet.agents.typed.remove(&limit)?;
    let number = limit.read(typed.trim())?;
    set_for_agents(st, live, AgentSetting::Limit(limit, number))
}

pub(in crate::hub::live) fn enter_limit(
    st: &mut MenuState,
    live: &Live,
    limit: Limit,
) -> Option<Action> {
    let sends = finish_limit(st, live, limit);
    if st.sheet.agents.is_bad(limit) {
        type_limit(st, limit);
    }
    sends
}

pub(in crate::hub::live) fn usual_limit(
    st: &mut MenuState,
    live: &Live,
    limit: Limit,
) -> Option<Action> {
    if st.editing == Editing::Limit(limit) {
        st.editing = Editing::None;
    }
    st.sheet.agents.forget_typed(limit);
    set_for_agents(st, live, AgentSetting::Limit(limit, limit.usual()))
}

pub fn agent_setting_answered(st: &mut MenuState, setting: AgentSetting) {
    let sent = &mut st.sheet.agents.sent;
    if let Some(i) = sent.iter().position(|s| *s == setting) {
        sent.remove(i);
    }
}

pub fn agent_setting_refused(st: &mut MenuState, setting: AgentSetting, why: &str) -> bool {
    agent_setting_answered(st, setting);
    let shows = on_agents(st);
    let agents = &mut st.sheet.agents;
    if shows && agents.sent.iter().all(|s| s.key() != setting.key()) {
        let why = why.trim_end_matches('.');
        let why = format!("Not saved: {why}. Try again.");
        agents.refused.insert(setting.key(), why);
    }
    shows
}

pub fn agent_setting_changed(st: &mut MenuState, setting: AgentSetting) {
    st.sheet.agents.refused.remove(setting.key());
}

pub(super) fn agents_page(live: &Live, st: &MenuState) -> AgentsPage {
    let agents = &st.sheet.agents;
    let shown = agents.shown(&live.agent_settings);
    let may_row = |may: May| {
        let (name, does) = may.words();
        let refused = agents.refused.get(may.key());
        MayRow {
            may,
            on: shown.may(may),
            about: About {
                name,
                does: s(does),
                why: refused.cloned(),
                refused: refused.is_some(),
            },
        }
    };
    let limit_row = |limit: Limit| {
        let (name, does) = limit.words();
        let (least, most) = limit.range().into_inner();
        let (stored, usual) = (shown.limit(limit), limit.usual());
        let number = (agents.typed.get(&limit).cloned()).unwrap_or_else(|| stored.to_string());
        let is_bad = agents.is_bad(limit);
        let all = shown.limit(Limit::InAll);
        let bad = is_bad.then(|| format!("Not saved. Only {least} to {most}."));
        let refused = bad.or_else(|| agents.refused.get(limit.key()).cloned());
        let fewer = || {
            (limit == Limit::PerChat && all < stored)
                .then(|| format!("Only {all} for now, because of Helpers in all."))
        };
        LimitRow {
            limit,
            typing: match st.editing == Editing::Limit(limit) {
                false => Typing::Idle,
                true if agents.types_over => Typing::Over,
                true => Typing::On,
            },
            is_bad,
            usual,
            can_go_back: match number.trim() {
                "" => stored != usual,
                typed => typed != usual.to_string(),
            },
            number,
            about: About {
                name,
                does: format!("{does} {least} to {most}."),
                refused: refused.is_some(),
                why: refused.or_else(fewer),
            },
        }
    };
    AgentsPage {
        may: May::ALL.map(may_row).into(),
        limits: Limit::ALL.map(limit_row).into(),
    }
}
