use super::*;
use serde::{Deserialize, Serialize};

pub const COLUMNS: [&str; 5] = ["Name", "Collection", "Chats", "Last active", "Status"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyBtn {
    Enter,
    Allow,
    Always,
    Deny,
    Why,
    Copy,
    Expand,
    Keys,
}

impl KeyBtn {
    pub fn cap(self) -> &'static str {
        match self {
            Self::Enter => "↵",
            _ => self.key(),
        }
    }

    pub fn answers(self) -> bool {
        matches!(self, Self::Allow | Self::Always | Self::Deny)
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::Allow => "y",
            Self::Always => "a",
            Self::Deny => "n",
            Self::Why => "N",
            Self::Copy => "c",
            Self::Expand => "e",
            Self::Keys => "?",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Click {
    Nav(usize),
    Collection(usize),
    AddCollection,
    FieldAway,
    Sidebar,
    Waiting,
    Canvas,
    Daemon,
    New,
    RestartDaemon(Press),
    Pointer,
    List,
    Search,
    Settings,
    Section(Section),
    SheetKeys,
    Row(usize),
    DragStart(usize),
    Drop(usize),
    Key(KeyBtn),
    Timeout(u64),
    QuestionsWait(bool),
    Figures(bool),
    AgentTalk(crate::chat::window::AgentTalk),
    AgentsMay(May, bool),
    LimitField(Limit),
    LimitBack(Limit),
    When(bool),
    WhenPick(usize),
    RulesOpen(Option<ProjectId>),
    RulesPick(ProjectId, clerse_protocol::RulesGo),
    RemoveRule(i64),
    StopShell(clerse_protocol::ShellId),
    Folder(clerse_protocol::FolderAnswered),
    PageRow(usize),
    Dismiss,
    UsageFold(AccountId),
    AccountName(AccountId),
    AddAccount,
    AccountField(AccountField),
    CostBy(CostBy),
}

pub fn click(st: &mut MenuState, live: &Live, c: Click) -> Option<Action> {
    st.mouse = true;
    if c == Click::Pointer {
        return None;
    }
    if st.layer == Layer::None && st.keys && c != Click::SheetKeys {
        return None;
    }
    st.armed = None;
    st.sheet.leaving = None;
    if st.editing == Editing::Filter {
        st.editing = Editing::None;
    }
    if c == Click::FieldAway {
        match st.editing {
            Editing::Project | Editing::Collection => st.text.clear(),
            Editing::Account(id) => {
                st.editing = Editing::None;
                return rename_account(st, live, id);
            }
            Editing::Limit(limit) => return finish_limit(st, live, limit),
            _ => return None,
        }
        st.editing = Editing::None;
        return None;
    }
    match c {
        Click::DragStart(i) => {
            drag::start(st, live, i);
            return None;
        }
        Click::Drop(i) => return drag::drop_on(st, live, i),
        _ => {}
    }
    if st.layer == Layer::None {
        match side_item(live, &c) {
            Some(f) => {
                st.zone = Zone::Side;
                st.side = Some(f);
            }
            None if matches!(c, Click::List | Click::Row(_)) => st.zone = Zone::List,
            None => {}
        }
    }
    match c {
        Click::Dismiss => {
            if st.sheet.when.is_some() || st.sheet.rules_open.is_some() || st.sheet.adding.is_some()
            {
                st.drop_open_choice();
                None
            } else if st.layer == Layer::Settings {
                close_settings(st);
                None
            } else if st.layer == Layer::Waiting {
                key(st, live, "escape")
            } else {
                None
            }
        }
        Click::Sidebar => {
            toggle(st);
            None
        }
        Click::RestartDaemon(press) => Some(Action::RestartDaemon(press)),
        Click::New if !can_add(st) => None,
        Click::New => activate(st, live, SideFocus::New),
        Click::Nav(_)
        | Click::Collection(_)
        | Click::AddCollection
        | Click::Waiting
        | Click::Canvas
        | Click::Daemon => {
            let f = match c {
                Click::Daemon => SideFocus::Daemon,
                _ => side_item(live, &c)?,
            };
            if st.layer != Layer::None {
                return None;
            }
            activate(st, live, f)
        }
        Click::Pointer | Click::FieldAway | Click::List | Click::DragStart(_) | Click::Drop(_) => {
            None
        }
        Click::Search => {
            if st.layer == Layer::None {
                st.filter.get_or_insert_default();
                st.editing = Editing::Filter;
            }
            None
        }
        Click::Settings => {
            if st.layer == Layer::None {
                open_settings(st, None);
            }
            None
        }
        Click::Section(section) => {
            if st.layer == Layer::Settings {
                st.sheet.section = section;
                focus_sheet(st, false);
            }
            None
        }
        Click::SheetKeys => {
            if st.layer == Layer::Settings {
                st.sheet.keys = !st.sheet.keys;
                if st.sheet.keys {
                    st.drop_open_choice();
                }
            } else {
                st.keys = false;
            }
            None
        }
        Click::StopShell(shell_id) => Some(Action::Send(Box::new(Call::ShellStop { shell_id }))),
        Click::Row(i) => row(st, live, i),
        Click::Key(b) => {
            let waiting_btn = b != KeyBtn::Enter;
            if waiting_btn && st.layer != Layer::Waiting {
                return None;
            }
            match st.editing {
                Editing::Why => {
                    if beside_reply(st, live, b) {
                        return None;
                    }
                }
                Editing::Spill => st.editing = Editing::None,
                _ => {}
            }
            key(st, live, b.key())
        }
        Click::Timeout(v) => {
            if !on_permissions(st) {
                return None;
            }
            st.sheet.zone = SheetZone::Page;
            st.row = ROW_TIMEOUT;
            Some(timeout_set(v.clamp(*SLIDER.start(), *SLIDER.end())))
        }
        Click::Figures(draws) => {
            let on_replies = st.layer == Layer::Settings && st.sheet.section == Section::Replies;
            on_replies.then(|| set_figures(draws))
        }
        Click::AgentTalk(how) => {
            let on_debug = st.layer == Layer::Settings && st.sheet.section == Section::Debug;
            on_debug.then(|| set_agent_talk(how))
        }
        Click::AgentsMay(..) | Click::LimitField(_) | Click::LimitBack(_) if !on_agents(st) => None,
        Click::AgentsMay(may, on) => set_for_agents(st, live, AgentSetting::May(may, on)),
        Click::LimitField(limit) => {
            type_limit(st, limit);
            None
        }
        Click::LimitBack(limit) => usual_limit(st, live, limit),
        Click::QuestionsWait(waits) => on_permissions(st).then(|| set_questions_wait(waits)),
        Click::When(open) => {
            if !on_permissions(st) {
                return None;
            }
            st.sheet.zone = SheetZone::Page;
            st.row = ROW_WHEN;
            st.sheet.when = open.then(|| when_index(live));
            None
        }
        Click::WhenPick(i) => {
            if !on_permissions(st) {
                return None;
            }
            pick_when(st, i)
        }
        Click::RulesOpen(open) => {
            if on_rules(st) {
                let waits = |id: &ProjectId| st.sheet.rules_sent.contains_key(id);
                st.sheet.rules_open = open.filter(|id| !waits(id));
            }
            None
        }
        Click::RulesPick(id, go) => on_rules(st).then(|| pick_rules(st, live, id, go)).flatten(),
        Click::RemoveRule(id) => {
            let i = live.allow_rules.iter().position(|r| r.id == id)?;
            if !on_permissions(st) {
                return None;
            }
            st.sheet.zone = SheetZone::Page;
            st.row = FIRST_RULE + i;
            remove_rule(st, live, i)
        }
        Click::Folder(shown) => (on_permissions(st))
            .then(|| turn_folder(live, &shown))
            .flatten(),
        Click::PageRow(i) => {
            if on_permissions(st) {
                st.sheet.zone = SheetZone::Page;
                st.row = i.min(last_row(live));
                st.sheet.when = None;
            }
            None
        }
        Click::UsageFold(id) => {
            let row = live.accounts.iter().position(|a| a.id == id)?;
            if st.layer == Layer::Settings && st.sheet.section == Section::Usage {
                st.sheet.zone = SheetZone::Page;
                st.row = row;
                st.sheet.fold_usage(id);
            }
            None
        }
        Click::AccountName(_) | Click::AddAccount | Click::AccountField(_)
            if st.layer != Layer::Settings || st.sheet.section != Section::Usage =>
        {
            None
        }
        Click::AccountName(id) => {
            open_account_name(st, live, id);
            None
        }
        Click::AddAccount => {
            open_new_account(st, live, AccountField::Name);
            None
        }
        Click::AccountField(f) => {
            open_new_account(st, live, f);
            None
        }
        Click::CostBy(by) => {
            if st.layer == Layer::Settings && st.sheet.section == Section::Cost {
                st.sheet.cost_by = by;
            }
            None
        }
    }
}

fn side_item(live: &Live, c: &Click) -> Option<SideFocus> {
    Some(match *c {
        Click::Nav(i) => SideFocus::View(*HomeView::NAV.get(i)?),
        Click::Collection(i) => SideFocus::View(HomeView::Collection(live.collections.get(i)?.id)),
        Click::AddCollection => SideFocus::AddCollection,
        Click::Waiting => SideFocus::Waiting,
        Click::Canvas => SideFocus::Canvas,
        _ => return None,
    })
}

fn row(st: &mut MenuState, live: &Live, i: usize) -> Option<Action> {
    match st.layer {
        Layer::Waiting if !st.keys => {
            select(st, live, i);
            return None;
        }
        Layer::None => {}
        _ => return None,
    }
    let cx = Ctx::new(live, st);
    let id = cx.shown.get(i).map(|&j| cx.all[j].p.id)?;
    let same = cx.sel.map(|j| cx.all[j].p.id) == Some(id);
    drop(cx);
    if same {
        return open(st, live);
    }
    st.ws = Some(id);
    None
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SheetUi {
    pub drag: Option<u32>,
    pub dragging: bool,
    pub cost_hover: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetAction {
    DragTo(u32),
    DragEnd,
    CostHover(Option<usize>),
}

impl SheetUi {
    pub fn apply(&mut self, a: SheetAction) {
        match a {
            SheetAction::DragTo(v) => {
                self.drag = Some(v);
                self.dragging = true;
            }
            SheetAction::DragEnd => self.dragging = false,
            SheetAction::CostHover(i) => self.cost_hover = i,
        }
    }

    pub fn scene_changed(&mut self, shown: u32, before: u32) {
        if !self.dragging && (self.drag == Some(shown) || shown != before) {
            self.drag = None;
        }
    }

    pub fn apply_to(&self, sheet: &mut Settings) {
        let Page::Permissions(p) = &mut sheet.page else {
            return;
        };
        if let Some(v) = self.drag {
            p.timeout.value = v.clamp(p.timeout.min, p.timeout.max);
            p.timeout.shown = p.timeout.value;
        }
    }
}

pub fn slider_value(fraction: f32, min: u32, max: u32, step: u32) -> u32 {
    let f = fraction.clamp(0., 1.);
    let step = step.max(1);
    let steps = (f * (max - min) as f32 / step as f32).round() as u32;
    (min + steps * step).min(max)
}

pub fn track_fraction(x: f32, left: f32, width: f32, design_w: f32, thumb: f32) -> f32 {
    if width <= 0. {
        return 0.;
    }
    let scale = width / design_w;
    (((x - left) / scale - thumb / 2.) / (design_w - thumb)).clamp(0., 1.)
}
