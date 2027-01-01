use super::*;
use crate::app::later::{
    EVERY, Kind, Moment, Plan, Reset, WEEK, day_name, goes, n_hours, row_says,
};
use crate::app::ui_state::{Menu, UiAction};
use crate::chat::note_editor::{Enter, Field};
use crate::chat::window::Later;
use crate::derive::{EMPTY_WIN, NO_CHAT};
use crate::state::schedules::{Row, Stand, Told};
use clerse_protocol::{Call, NodeId, Schedule, ScheduleId, When};
use clerse_theme::components::{
    LaterDay, LaterHit, LaterKind, LaterMonth, LaterPage, LaterRow, LaterScroll, LaterStand,
    LaterTab, LaterView, TimeChoice, TimeList, TimePart,
};
use clerse_theme::tokens::ACCENT_TEXT;
use gpui::SharedString;
use std::time::Duration;

const STANDS: Duration = Duration::from_secs(6);
const WRITE_FIRST: &str = "Write the message first";
const ONLY_TEXT: &str = "Only text can wait, not a file";
const WORDS: f32 = 13.5;
const WORDS_LINE: f32 = 20.;

fn words_field() -> Field {
    Field {
        max_chars: usize::MAX,
        hint: "",
        size: WORDS,
        line: WORDS_LINE / WORDS,
        min_h: WORDS_LINE,
        max_h: Some(4. * WORDS_LINE),
        enter: Enter::Line,
        caret: ACCENT_TEXT,
        math: false,
    }
}

struct Edit {
    id: ScheduleId,
    when: When,
    next_at: Option<i64>,
    editor: Entity<NoteEditor>,
    was: Plan,
    _sub: gpui::Subscription,
}

#[derive(Default)]
struct Scrolls {
    day: LaterScroll,
    hour: LaterScroll,
    minute: LaterScroll,
    every: LaterScroll,
    list: LaterScroll,
}

#[derive(Default)]
pub(crate) struct LaterMenu {
    at: Option<WinId>,
    list: bool,
    plan: Plan,
    edit: Option<Edit>,
    scrolls: Scrolls,
    asked: Option<(WinId, String)>,
    said: Option<(String, Task<()>)>,
}

impl LaterMenu {
    fn centre(&self) {
        let s = &self.scrolls;
        for list in [&s.day, &s.hour, &s.minute, &s.every] {
            list.centre_again();
        }
    }

    fn leave_edit(&mut self) {
        if let Some(edit) = self.edit.take() {
            self.plan = edit.was;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Lacks {
    Words,
    Text,
}

impl Lacks {
    fn says(self) -> &'static str {
        match self {
            Lacks::Words => WRITE_FIRST,
            Lacks::Text => ONLY_TEXT,
        }
    }
}

fn drawn(row: &Row, now: &Moment) -> LaterRow {
    let (day, clock) = row_says(&row.of, now, row.stand != Stand::Set);
    LaterRow {
        id: row.of.id,
        day: day.into(),
        clock: clock.map(SharedString::from),
        says: row.of.text.clone().into(),
        stand: match row.stand {
            Stand::Set => LaterStand::Set,
            Stand::Missed => LaterStand::Missed,
            Stand::Waits => LaterStand::Waits,
            Stand::Removed => LaterStand::Removed,
        },
    }
}

impl Workbench {
    fn chat_in(&self, win: WinId) -> Option<NodeId> {
        let l = self.live_ref()?;
        let first = win == EMPTY_WIN && l.model.project.is_some();
        let chat = l.daemon_window.get(&win).map(|w| w.head);
        chat.or(first.then_some(NO_CHAT))
    }

    fn later_limit(&self, line: WinId) -> Option<Reset> {
        let model = &self.live_ref()?.model;
        let Some(Edit {
            when: When::Limit { account_id },
            next_at,
            ..
        }) = self.later.edit
        else {
            return model.limit_reset(self.runs_on(line));
        };
        model.limit_reset(account_id).or(Some(Reset {
            account: account_id,
            at: next_at?,
            of: "",
        }))
    }

    fn lacks_to_wait(&self, cx: &App) -> Option<Lacks> {
        let files = (self.live_ref()).is_some_and(|l| !l.model.attachments.is_empty());
        if files || self.box_waits_for_files() {
            return Some(Lacks::Text);
        }
        let text = self.input.read(cx).text();
        text.trim().is_empty().then_some(Lacks::Words)
    }

    pub(super) fn later_in(&self, win: WinId, cx: &App) -> Option<Later> {
        let l = self.live_ref()?;
        let (chat, line) = (self.chat_in(win)?, l.line_in(win));
        if self.describing.chat_in_box() == Some(chat) {
            return None;
        }
        let now = l.model.moment();
        let (missed, rows): (Vec<Row>, Vec<Row>) =
            (l.model.schedule_rows(chat).into_iter()).partition(|r| r.in_box);
        let count = rows.iter().filter(|r| r.stand == Stand::Set).count();
        let has_file = match self.composer_win == Some(line) {
            true => self.lacks_to_wait(cx) == Some(Lacks::Text),
            false => (self.drafts.get(&line)).is_some_and(|d| !d.files.is_empty()),
        };
        let open = self.controls.open == Some((Menu::Later, line));
        Some(Later {
            chat,
            count,
            any: !rows.is_empty(),
            has_file,
            menu: open.then(|| self.later_view(line, count, &rows, &now, cx)),
            shown: (self.settled_plan().filter(|_| open))
                .and_then(|(plan, now, limit)| plan.moment(&now, limit)),
            missed: missed.iter().map(|r| drawn(r, &now)).collect(),
        })
    }

    fn later_view(
        &self,
        line: WinId,
        count: usize,
        rows: &[Row],
        now: &Moment,
        cx: &App,
    ) -> LaterView {
        let limit = self.later_limit(line);
        let of = &self.later;
        let page = match (&of.edit, of.list) {
            (None, true) => LaterPage::List(
                rows.iter().map(|r| drawn(r, now)).collect(),
                of.scrolls.list.clone(),
            ),
            _ => LaterPage::Pick(Box::new(self.time_choice(now, limit, cx))),
        };
        LaterView {
            room: 0.,
            tab: match of.list {
                true => LaterTab::List,
                false => LaterTab::New,
            },
            count,
            kinds: Plan::kinds(now, limit).len(),
            page,
        }
    }

    fn time_choice(&self, now: &Moment, limit: Option<Reset>, cx: &App) -> TimeChoice {
        let mut plan = self.later.plan.clone();
        plan.settle(now, limit);
        let edit = self.later.edit.as_ref();
        let refused = edit.and(self.later.said.as_ref());
        let (go, can_go) = match edit {
            Some(e) => {
                let some = !e.editor.read(cx).text().trim().is_empty();
                let says = refused.map(|(why, _)| why.clone());
                (says.unwrap_or_else(|| plan.save(now, limit)), some)
            }
            None => match self.lacks_to_wait(cx) {
                Some(lacks) => (lacks.says().to_owned(), false),
                None => (plan.send(now, limit), true),
            },
        };
        let asking = self.live_ref().is_some_and(|l| l.model.is_setting_time());
        let kinds = Plan::kinds(now, limit).into_iter().map(|kind| LaterKind {
            value: kind as usize,
            label: kind.label().into(),
            chosen: kind == plan.kind,
            apart: kind == Kind::EveryDay,
        });
        let tells = limit.filter(|_| plan.kind == Kind::Limit).map(|l| {
            let words = format!("Your {}limit resets", l.of);
            (words.into(), now.in_a_line(l.at).into())
        });
        TimeChoice {
            words: edit.map(|e| (e.editor.clone().into(), e.editor.read(cx).focus.clone())),
            kinds: kinds.collect(),
            month: (plan.kind == Kind::Day).then(|| {
                let m = plan.month(now);
                let days = m.days.into_iter().map(|d| LaterDay {
                    day: d.day,
                    over: d.over,
                    today: d.today,
                    chosen: d.chosen,
                });
                LaterMonth {
                    name: m.name.into(),
                    letters: m.letters,
                    empty: m.empty,
                    days: days.collect(),
                    first: m.first,
                }
            }),
            lists: self.time_lists(&plan, now),
            tells,
            go: go.into(),
            ready: can_go && !asking && plan.when(now, limit).is_some(),
        }
    }

    fn time_lists(&self, plan: &Plan, now: &Moment) -> Vec<TimeList> {
        let scrolls = &self.later.scrolls;
        let time = plan.time();
        let hours = plan.hours(now).into_iter();
        let minutes = plan.minutes(now, time.hour).into_iter();
        let hour = TimeList {
            part: TimePart::Hour,
            rows: (hours.map(|h| (usize::from(h), now.habits.hour(h).into()))).collect(),
            chosen: Some(usize::from(time.hour)),
            scroll: scrolls.hour.clone(),
        };
        let minute = TimeList {
            part: TimePart::Minute,
            rows: (minutes.map(|m| (usize::from(m), format!("{m:02}").into()))).collect(),
            chosen: Some(usize::from(time.minute)),
            scroll: scrolls.minute.clone(),
        };
        match plan.kind {
            Kind::Limit => vec![],
            Kind::Hours => {
                let says = |n: u32| match n {
                    1 => "1 hour".into(),
                    n => n_hours(n).into(),
                };
                vec![TimeList {
                    part: TimePart::Every,
                    rows: EVERY.map(|n| (n as usize, says(n))).to_vec(),
                    chosen: Some(plan.every as usize),
                    scroll: scrolls.every.clone(),
                }]
            }
            Kind::Weekly => {
                let days =
                    (WEEK.into_iter().enumerate()).map(|(i, d)| (i, day_name(d)[..3].into()));
                let day = TimeList {
                    part: TimePart::Day,
                    rows: days.collect(),
                    chosen: WEEK.iter().position(|d| *d == plan.weekday),
                    scroll: scrolls.day.clone(),
                };
                vec![day, hour, minute]
            }
            _ => vec![hour, minute],
        }
    }

    pub(super) fn later_hit(
        &mut self,
        win: WinId,
        hit: LaterHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self.chat_in(win) else {
            return;
        };
        match hit {
            LaterHit::Clock => self.press_clock(win, chat, window, cx),
            LaterHit::Dismiss => self.ui_action(UiAction::Close, window, cx),
            LaterHit::Tab(tab) => {
                self.leave_later_edit(window, cx);
                self.later.list = tab == LaterTab::List;
                self.later.centre();
            }
            LaterHit::Cancel => self.leave_later_edit(window, cx),
            LaterHit::Go => self.set_later(chat, window, cx),
            LaterHit::Edit(id) => self.edit_later(chat, id, window, cx),
            LaterHit::SendNow(id) => {
                if self.controls.open.is_some_and(|(m, _)| m == Menu::Later) {
                    self.ui_action(UiAction::Close, window, cx);
                }
                self.with_live(window, cx, |l| {
                    let calls = l.model.send_schedule(chat, id);
                    l.send_all(calls);
                });
            }
            LaterHit::Remove(id) => self.remove_later(chat, id, window, cx),
            LaterHit::Undo(id) => self.with_live(window, cx, |l| {
                let calls = l.model.undo_removal(id);
                l.send_all(calls);
            }),
            LaterHit::Kind(_) | LaterHit::TurnMonth(_) | LaterHit::Date(_) | LaterHit::Part(..) => {
                self.unsay_later(cx);
                self.pick_time(hit);
            }
            LaterHit::More => {}
        }
        self.sync(cx);
    }

    fn press_clock(
        &mut self,
        win: WinId,
        chat: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_selected(win) {
            self.win_event(WinEvent::Select(win), window, cx);
        }
        self.leave_coming(cx);
        self.refresh(cx);
        let Some(line) = self.composer_win else {
            return;
        };
        if self.controls.open == Some((Menu::Later, line)) {
            return self.ui_action(UiAction::Close, window, cx);
        }
        let lacks = self.lacks_to_wait(cx);
        let set = self.later_in(win, cx).is_some_and(|l| l.any);
        if let Some(lacks) = lacks.filter(|_| !set) {
            self.say_later(chat, lacks.says().into(), cx);
            if lacks == Lacks::Words {
                window.focus(&self.input.read(cx).focus.clone(), cx);
            }
            return;
        }
        self.unsay_later(cx);
        if self.later.at.replace(line) != Some(line) {
            self.later.plan = Plan::default();
        }
        if let Some(now) = self.live_ref().map(|l| l.model.moment()) {
            let limit = self.later_limit(line);
            self.later.plan.opens(&now, limit);
        }
        self.later.list = lacks.is_some();
        self.later.centre();
        self.later.scrolls.list.to_top();
        self.with_live(window, cx, |l| l.send_all(vec![Call::UsageLimits {}]));
        self.ui_action(UiAction::Toggle(Menu::Later, line), window, cx);
    }

    fn settled_plan(&self) -> Option<(Plan, Moment, Option<Reset>)> {
        let now = self.live_ref()?.model.moment();
        let limit = self.later_limit(self.later.at?);
        let mut plan = self.later.plan.clone();
        plan.settle(&now, limit);
        Some((plan, now, limit))
    }

    fn pick_time(&mut self, hit: LaterHit) {
        let Some((mut plan, now, limit)) = self.settled_plan() else {
            return;
        };
        match hit {
            LaterHit::Kind(kind) => {
                if let Some(kind) = Kind::ALL.get(kind) {
                    plan.pick_kind(*kind);
                    self.later.centre();
                }
            }
            LaterHit::TurnMonth(by) => plan.turn_month(&now, by),
            LaterHit::Date(day) => plan.pick_date(&now, day),
            LaterHit::Part(TimePart::Day, i) => {
                plan.weekday = WEEK.get(i).copied().unwrap_or(plan.weekday);
            }
            LaterHit::Part(TimePart::Hour, h) => plan.pick_hour(h as u8),
            LaterHit::Part(TimePart::Minute, m) => plan.pick_minute(m as u8),
            LaterHit::Part(TimePart::Every, n) => plan.every = n as u32,
            _ => {}
        }
        plan.settle(&now, limit);
        self.later.plan = plan;
    }

    fn set_later(&mut self, chat: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some((plan, now, limit)) = self.settled_plan() else {
            return;
        };
        let (shown, line) = (self.later_shown(cx), self.composer_win);
        self.later.plan = plan.clone();
        if shown != plan.moment(&now, limit) {
            return self.unsay_later(cx);
        }
        let edit = self.later.edit.as_ref();
        let (Some(when), Some(line)) = (plan.when(&now, limit), line) else {
            return;
        };
        let instead_of = edit.map(|e| e.id);
        let text = match edit {
            Some(e) => e.editor.read(cx).text().trim().to_owned(),
            None if self.lacks_to_wait(cx).is_some() => return,
            None => self.input.read(cx).text().trim().to_owned(),
        };
        if text.is_empty() {
            return;
        }
        self.unsay_later(cx);
        let mut asked = false;
        let words = text.clone();
        let options = (chat == NO_CHAT).then(|| self.controls.options(line));
        self.with_live(window, cx, |l| {
            if let Some(options) = options {
                l.model.turn_options = options;
            }
            let calls = l.model.set_time(chat, text, when, instead_of);
            asked = !calls.is_empty();
            l.send_all(calls);
        });
        if asked {
            self.later.asked = instead_of.is_none().then_some((line, words));
        }
    }

    fn later_shown(&self, cx: &App) -> Option<(When, Option<i64>)> {
        let win = self.scene.selected?;
        self.windows.get(&win)?.read(cx).later_shown()
    }

    fn edit_later(
        &mut self,
        chat: NodeId,
        id: ScheduleId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.live_ref() else { return };
        let now = l.model.moment();
        let rows = l.model.schedule_rows(chat).into_iter();
        let Some(row) = { rows }.find(|r| r.of.id == id && r.stand == Stand::Set) else {
            return;
        };
        let editor = cx.new(|cx| NoteEditor::field(&row.of.text, words_field(), window, cx));
        let _sub = cx.subscribe_in(&editor, window, |t, _, e: &NoteEvent, w, cx| match e {
            NoteEvent::Cancelled => {
                t.leave_later_edit(w, cx);
                t.sync(cx);
            }
            NoteEvent::Edited => {
                t.unsay_later(cx);
                t.sync(cx);
            }
            NoteEvent::Submitted | NoteEvent::Blurred => {}
        });
        window.focus(&editor.read(cx).focus.clone(), cx);
        let plan = Plan::of(&row.of, &now);
        self.later.leave_edit();
        self.later.edit = Some(Edit {
            id,
            when: row.of.when,
            next_at: row.of.next_at,
            editor,
            was: std::mem::replace(&mut self.later.plan, plan),
            _sub,
        });
        self.later.centre();
    }

    fn leave_later_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.later.edit.is_some() {
            self.later.leave_edit();
            window.focus(&self.focus, cx);
        }
    }

    pub(super) fn later_edit_focused(&self, window: &Window, cx: &App) -> bool {
        let edit = self.later.edit.as_ref();
        edit.is_some_and(|e| e.editor.read(cx).focus.is_focused(window))
    }

    pub(crate) fn escapes_later_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let edits = self.later.edit.is_some();
        if edits {
            self.leave_later_edit(window, cx);
            self.sync(cx);
        }
        edits
    }

    fn remove_later(
        &mut self,
        chat: NodeId,
        id: ScheduleId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_live(window, cx, |l| {
            let calls = l.model.remove_schedule(chat, id);
            l.send_all(calls);
        });
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(STANDS).await;
            this.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    let calls = l.model.removal_over(id);
                    l.send_all(calls);
                    l.dirty = true;
                });
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn forget_closed_later(&mut self) {
        if !matches!(self.controls.open, Some((Menu::Later, _))) {
            self.later.leave_edit();
        }
    }

    pub(super) fn hear_later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let told = (self.live_mut()).map_or_default(|l| l.model.take_told());
        for told in told {
            match told {
                Told::Set { new, edited: true } => {
                    self.leave_later_edit(window, cx);
                    self.later.list = true;
                    self.later.scrolls.list.show_row(new.id);
                }
                Told::Set { new, edited: false } => {
                    self.take_set_words(&new, cx);
                    self.close_later(window, cx);
                    let Some(l) = self.live_ref() else { return };
                    let says = goes(&new, &l.model.moment());
                    self.say_later(new.node_id, says, cx);
                }
                Told::Not { chat, why } => {
                    self.later.asked = None;
                    if self.later.edit.is_none() {
                        self.close_later(window, cx);
                    }
                    self.say_later(chat, why, cx);
                }
            }
        }
    }

    fn close_later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.controls.open, Some((Menu::Later, _))) {
            self.ui_action(UiAction::Close, window, cx);
        }
    }

    fn take_set_words(&mut self, new: &Schedule, cx: &mut Context<Self>) {
        let Some((mut line, words)) = self.later.asked.take() else {
            return;
        };
        if line == EMPTY_WIN && self.composer_win != Some(line) {
            line = new.node_id as WinId;
            if let Some(left) = self.left.get_mut(&new.project_id)
                && left.new_chat.text.trim() == words
            {
                left.new_chat.text.clear();
            }
        }
        if self.composer_win != Some(line) {
            if let Some(draft) = self.drafts.get_mut(&line)
                && draft.text.trim() == words
            {
                draft.text.clear();
            }
        } else if self.input.read(cx).text().trim() == words {
            self.input.update(cx, |i, cx| {
                i.fill(String::new());
                cx.notify();
            });
            self.end_walk();
            if let Some(l) = self.live_mut() {
                l.model.resend = None;
            }
        }
        self.keep_now(cx);
    }

    fn say_later(&mut self, chat: NodeId, words: String, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else { return };
        l.model.status.clone_from(&words);
        l.model
            .scope_status(Some(chat).filter(|chat| *chat != NO_CHAT));
        l.dirty = true;
        let over = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STANDS).await;
            this.update(cx, Self::unsay_later).ok();
        });
        self.later.said = Some((words, over));
        self.sync(cx);
    }

    pub(super) fn unsay_later(&mut self, cx: &mut Context<Self>) {
        let Some((words, over)) = self.later.said.take() else {
            return;
        };
        over.detach();
        if let Some(l) = self.live_mut()
            && l.model.status == words
        {
            l.model.status.clear();
            l.dirty = true;
            self.sync(cx);
        }
    }
}
