//! ADR 0036: what is typed or queued and not sent is collected here, and what an earlier app left
//! goes back.

use std::time::Duration;

use clerse_protocol::{AttachmentKind, Call, Node, NodeStatus, ProjectId, Role, TurnOptions};
use clerse_theme::components::EditMode;
use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;

use super::about::AboutEdit;
use super::rename::save_typed;
use super::*;
use crate::app::unsent::{Keeper, Said};
use crate::btw::AskOn;
use crate::chat::attach;
use crate::chat::live::unix_ms;
use crate::chat::queue::{Held, Message, Until};
use crate::chat::slash::sessions::bare_wipe;
use crate::state::BtwMode;
use crate::state::erase::Parts;
use crate::state::unsent::{Made, Of, Unsent, What};

const QUEUE_IS_BACK: &str = "a queued message is back in its text box: the reply it waited for ended while Clerse was closed";
const EDIT_IS_KEPT: &str =
    "the text you changed is kept: its editor opens again when the message is back";
const NEWER_STAYS: &str =
    "the description was changed in another window too: that stays, Enter saves yours";

const LAST_CALLS: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Kept {
    pub(super) keeper: Option<Keeper>,
    unread: Vec<String>,
    not_saved: Option<String>,
    told_at_end: bool,
    pub(crate) changed: bool,
    taken: usize,
    waiting: Vec<Unsent>,
    edits: Vec<Unsent>,
    abouts: Vec<Unsent>,
    late: Vec<Late>,
    steps: Vec<Unsent>,
    pub(super) later: Vec<Unsent>,
    cards: HashMap<WinId, (Made, Made)>,
    btw: Option<WinId>,
    look: bool,
    places: HashMap<NodeId, (Made, Made)>,
}

struct Late {
    line: WinId,
    text: String,
    files: usize,
    newest: Option<NodeId>,
    request: Option<u64>,
}

impl Workbench {
    pub(crate) fn keep_unsent_with(
        &mut self,
        (keeper, mut said): (Keeper, UnboundedReceiver<Said>),
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.kept.keeper = Some(keeper);
        let task = cx.spawn(async move |this, cx| {
            while let Some(said) = said.next().await {
                if this.update(cx, |t, cx| t.keeper_said(said, cx)).is_err() {
                    return;
                }
            }
        });
        self._tasks.push(task);
        let me = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            me.update(cx, super::Workbench::may_close).unwrap_or(true)
        });
        cx.on_release(|t, cx| t.end(cx)).detach();
        cx.on_app_quit(|t, cx| {
            t.end(cx);
            async {}
        })
        .detach();
    }

    pub(crate) fn keeper_said(&mut self, said: Said, cx: &mut Context<Self>) {
        match said {
            Said::Found(all) => return self.unsent_found(all, cx),
            Said::NotRead(why) => {
                self.kept.unread.push(why);
                self.redraw_queue(cx);
            }
            Said::NotSaved(why) => self.say_not_saved(&why),
            Said::Saved => {
                self.kept.told_at_end = false;
                let was = self.kept.not_saved.take();
                if let Some(l) = self.live_mut()
                    && was.as_ref() == Some(&l.model.status)
                {
                    l.model.status = "what you typed is saved again".into();
                }
                if let Some(l) = self.live_mut() {
                    l.model.typed_is_gone();
                }
            }
        }
        cx.notify();
    }

    fn say_not_saved(&mut self, why: &str) {
        if self.live_ref().is_some_and(|l| l.model.says_erased()) {
            return;
        }
        let next = match self.kept.told_at_end {
            true => "close Clerse again to lose it",
            false => "it is tried again",
        };
        let text = format!("what you typed is not saved, {next}: {why}");
        let new = self.kept.not_saved.replace(text.clone()).is_none();
        if let Some(l) = self.live_mut() {
            match new {
                true => l.model.notice(text),
                false => l.model.set_error(text),
            }
        }
    }

    fn say_unread(&mut self) {
        let ready = (self.live_ref()).is_some_and(|l| l.model.connected && l.model.loaded);
        if !ready || self.kept.unread.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.kept.unread).join("; ");
        eprintln!("clerse: {text}");
        if let Some(l) = self.live_mut() {
            l.model.notice(text);
        }
    }

    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.save_camera_at_end(cx);
        self.keep_now(cx);
        let saved = self.kept.keeper.as_ref().map_or(Ok(()), Keeper::done);
        let Err(why) = saved else {
            return true;
        };
        if std::mem::replace(&mut self.kept.told_at_end, true) {
            return true;
        }
        self.kept.not_saved = None;
        self.say_not_saved(&why);
        cx.notify();
        false
    }

    fn end(&mut self, cx: &App) {
        if let Err(why) = self.keep_last(cx) {
            eprintln!("clerse: the unsent text is not saved: {why}");
        }
    }

    pub(crate) fn keep_unsent(&mut self, cx: &App) {
        if std::mem::take(&mut self.kept.changed) {
            self.keep_now(cx);
        }
    }

    pub(crate) fn keep_now(&mut self, cx: &App) {
        if self.kept.keeper.is_none() {
            return;
        }
        let all = self.unsent(cx);
        if let Some(keeper) = &self.kept.keeper {
            keeper.keep(all, self.kept.taken);
        }
    }

    fn keep_last(&mut self, cx: &App) -> Result<(), String> {
        let edits = self.note_saves.take_all();
        if let Some(l) = self.live_mut() {
            let (_, notes) = l.model.files_and_notes(edits);
            let calls = crate::viewer::apply_note_edits(&mut l.model, notes);
            l.send_all(calls);
            if let Some(conn) = &l.conn {
                conn.finish(LAST_CALLS);
            }
        }
        self.keep_now(cx);
        self.kept.keeper.as_ref().map_or(Ok(()), Keeper::done)
    }

    pub(crate) fn look_for_erased(&mut self) {
        let Some(l) = self.live_mut() else { return };
        let list = l.model.wiped_text_request(l.now_ms(), unix_ms());
        l.ask(list.into_iter().collect());
        self.kept.changed |= l.model.take_text_marks_changed();
    }

    pub(super) fn forget_erased(&mut self, cx: &mut Context<Self>) {
        let erased = self.live_mut().map(|l| l.model.take_erased());
        for gone in erased.unwrap_or_default() {
            if let Err(why) = self.forget_typed(&gone, cx)
                && let Some(l) = self.live_mut()
            {
                l.model.typed_stays(&gone, &why);
            }
        }
    }

    pub(super) fn forget_typed(
        &mut self,
        gone: &Parts,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let of = |node: NodeId| gone.has(node);
        let of_win = |win: WinId| gone.has_window(win);
        self.forget_editors(gone, cx);
        self.forget_box(gone, cx);
        self.queue.forget(|win, held| of_win(win) || of(held.node));
        self.btw
            .forget(|on| matches!(on, AskOn::Chat(win) if of_win(win)), cx);
        let kept = &mut self.kept;
        for texts in [
            &mut kept.waiting,
            &mut kept.edits,
            &mut kept.abouts,
            &mut kept.steps,
            &mut kept.later,
        ] {
            texts.retain(|u| !gone.has_text(u));
        }
        kept.late.retain(|late| !of_win(late.line));
        kept.places.retain(|node, _| !of(*node));
        kept.btw.take_if(|win| of_win(*win));
        self.keep_now(cx);
        self.kept.keeper.as_ref().map_or(Ok(()), Keeper::done)
    }

    fn forget_editors(&mut self, gone: &Parts, cx: &mut Context<Self>) {
        let of = |node: NodeId| gone.has(node);
        self.msg_edit.take_if(|edit| of(edit.node()));
        for left in self.left.values_mut() {
            left.edit.take_if(|edit| of(edit.node()));
        }
        self.about_edit.take_if(|edit| edit.chat().is_some_and(of));
        self.renaming.take_if(|field| field.chat().is_some_and(of));
        self.perm_reply.take_if(|reply| of(reply.node));
        self.forget_later_edit(of);
        if self.describing.chat_in_box().is_some_and(of) {
            self.cancel_description(cx);
        }
        self.describing.forget_half_typed(of);
        if let Some(l) = self.live_mut()
            && l.model.resend.take_if(|node| of(*node)).is_some()
        {
            self.fill_box(String::new(), cx);
        }
    }

    fn forget_box(&mut self, gone: &Parts, cx: &mut Context<Self>) {
        let of_win = |win: WinId| gone.has_window(win);
        self.stop_reading_for(of_win);
        let in_box = self.composer_win.is_some_and(of_win);
        if in_box {
            self.typed_when_cleared = None;
            if let Some(l) = self.live_mut() {
                l.model.attachments.clear();
            }
        }
        let shown = self.history_key(self.composer_win);
        let own = self.history_key(Some(gone.head as WinId));
        if let Some(history) = self.history.get_mut(&own).filter(|_| gone.typed_here) {
            history.drop_erased_draft();
        }
        let text = self.input.read(cx).text().to_owned();
        let mut drafts = vec![];
        for (chat, history) in &mut self.history {
            let draft = history.forget(&gone.sent, &text);
            drafts.extend(draft.filter(|_| *chat == shown));
        }
        if let Some(draft) = drafts.pop() {
            self.fill_box(draft, cx);
        }
        if !gone.typed_here {
            self.wipe_picked.retain(|win| !of_win(*win));
            self.drafts.retain(|win, _| !of_win(*win));
            if in_box {
                self.end_walk();
                self.fill_box(String::new(), cx);
            }
            return;
        }
        for (_, draft) in self.drafts.iter_mut().filter(|(win, _)| of_win(**win)) {
            draft.files.clear();
        }
        if (self.live_ref()).is_none_or(|l| l.model.heir_is_known(gone)) {
            return;
        }
        let mut words = Message::whole(
            (self.drafts.extract_if(|win, _| of_win(*win)))
                .map(|(_, draft)| draft)
                .collect(),
        );
        if in_box {
            words.push_front(self.take_message_from_walk(cx).as_str().into());
            self.fill_box(String::new(), cx);
        }
        if !words.is_empty() {
            let left = self.left.entry(gone.project).or_default();
            left.new_chat.push_front(words);
        }
    }

    pub(crate) fn unsent(&mut self, cx: &App) -> Vec<Unsent> {
        let was = std::mem::take(&mut self.kept.places);
        let mut places = HashMap::new();
        let Some(l) = self.live_ref() else {
            return vec![];
        };
        let m = &l.model;
        let mut all: Vec<Unsent> = vec![];
        let mut at = |node: NodeId, what: What, all: &mut Vec<Unsent>| {
            let Some(place) = m.made(node).or_else(|| was.get(&node).copied()) else {
                return;
            };
            places.insert(node, place);
            let (project, node) = (Some(place.0), Some(place.1));
            all.push(Unsent {
                project,
                node,
                what,
                wiped: None,
            });
        };
        let new_chat = |project: Option<ProjectId>, message: Message, options, all: &mut Vec<_>| {
            if !message.is_empty() {
                let project = project.and_then(|id| m.projects.iter().find(|p| p.id == id));
                all.push(Unsent {
                    project: project.map(Made::from),
                    node: None,
                    what: What::Draft {
                        message,
                        options,
                        newest: None,
                    },
                    wiped: None,
                });
            }
        };
        let draft = |win: WinId, message: Message| What::Draft {
            message,
            options: self.picked(win),
            newest: m.newest_before(win as NodeId),
        };

        let mut typed = Message {
            text: self.typed(cx),
            files: m.attachments.clone(),
        };
        if self.draft_is_picked() {
            without_bare_wipe(&mut typed);
        }
        let text = &mut typed.text;
        let described = self.describing.chat_in_box();
        let elsewhere = match (described, m.resend) {
            _ if text.trim().is_empty() => None,
            (Some(chat), _) => Some((chat, about_in_box(std::mem::take(text)))),
            (_, Some(node)) => Some((node, edited(std::mem::take(text)))),
            _ => None,
        };
        if let Some((node, what)) = elsewhere {
            at(node, what, &mut all);
        }
        for (&chat, text) in self.describing.half_typed() {
            at(chat, about_in_box(text.clone()), &mut all);
        }
        let open = self.workspace;
        let mut boxes = vec![(self.composer_win.unwrap_or(EMPTY_WIN), open, typed)];
        boxes.extend(
            self.drafts
                .iter()
                .map(|(&win, message)| (win, open, message.clone())),
        );
        for (win, project, message) in &mut boxes {
            if self.wipe_picked.contains(win) {
                without_bare_wipe(message);
            }
            if let Some(c) = m.coming.at(*win) {
                (*win, *project) = (self.home_of(c), c.project);
                if message.text == c.starts_with {
                    message.text.clear();
                }
            }
        }
        for c in m.coming.all() {
            let sent = Message::whole(c.sent.clone());
            boxes.push((self.home_of(c), c.project, sent));
        }
        for (win, project, message) in boxes.into_iter().filter(|(.., m)| !m.is_empty()) {
            match win == EMPTY_WIN {
                true => {
                    let left = project.filter(|_| project != open);
                    let left = left.and_then(|p| self.left.get(&p));
                    let options = left.map(|left| left.picks.options(win));
                    let options = options.unwrap_or_else(|| self.picked(win));
                    new_chat(project, message, options, &mut all);
                }
                false => at(win as NodeId, draft(win, message), &mut all),
            }
        }
        for (&project, left) in &self.left {
            let options = left.picks.options(EMPTY_WIN);
            let mut message = left.new_chat.clone();
            if left.wipe_picked {
                without_bare_wipe(&mut message);
            }
            new_chat(Some(project), message, options, &mut all);
        }
        for (project, message, options) in m.first_unsent() {
            new_chat(Some(project), message, options, &mut all);
        }
        let open = self.controls.unsent().map(|pick| (self.workspace, pick));
        let away = (self.left.iter()).flat_map(|(&project, left)| {
            left.picks.unsent().map(move |pick| (Some(project), pick))
        });
        for (project, (win, options, newest)) in open.chain(away) {
            let what = What::Pick { options, newest };
            if win != EMPTY_WIN {
                at(win as NodeId, what, &mut all);
            } else if let Some(p) = m.projects.iter().find(|p| Some(p.id) == project) {
                all.push(Unsent {
                    project: Some(p.into()),
                    node: None,
                    what,
                    wiped: None,
                });
            }
        }
        for (win, held) in self.queue.all() {
            let known = m.made(held.node).or_else(|| was.get(&held.node).copied());
            let Some(reply) = known else { continue };
            let what = What::Held {
                reply: reply.1,
                messages: held.paragraphs.clone(),
                after_stop: held.after_stop,
                options: self.picked(win),
            };
            at(win as NodeId, what, &mut all);
        }
        let away = self.left.values().filter_map(|left| left.edit.as_ref());
        for edit in away.chain(&self.msg_edit) {
            if let Some(text) = edit.typed(cx) {
                let reply = edit.mode() == EditMode::ReplyEdit;
                at(edit.node(), What::Edit { reply, text }, &mut all);
            }
        }
        for (node, text) in m.shown_edits_unsaved() {
            let text = text.clone();
            at(*node, What::Edit { reply: true, text }, &mut all);
        }
        all.extend(self.about_edit.as_ref().and_then(|edit| edit.unsent(cx)));
        for (root, text) in m.abouts_unsaved() {
            at(
                root,
                What::About {
                    text: text.to_string(),
                    typed_on: None,
                },
                &mut all,
            );
        }
        let on_card = |project: Option<ProjectId>, what: What, all: &mut Vec<Unsent>| {
            let project = project.and_then(|id| m.projects.iter().find(|p| p.id == id));
            if let Some(project) = project {
                all.push(Unsent {
                    project: Some(project.into()),
                    node: None,
                    what,
                    wiped: None,
                });
            }
        };
        let of_cards = m.notes_unsaved().chain(m.other_texts_unsaved());
        for (project, what) in of_cards.chain(m.files_unsaved()) {
            on_card(Some(project), what, &mut all);
        }
        for (&win, w) in &self.windows {
            let view = crate::viewer::view_of_win(win);
            if let Some(text) = w.read(cx).step_typed(cx)
                && let Some(v) = m.views.iter().find(|v| Some(v.id) == view)
            {
                let view = v.into();
                on_card(m.project, What::Step { view, text }, &mut all);
            }
        }
        if let Some((node, of, text)) = self.renaming.as_ref().and_then(|f| f.typed(m, cx)) {
            let what = What::Name { of, text };
            match node {
                Some(node) => at(node, what, &mut all),
                None => on_card(m.project, what, &mut all),
            }
        }
        let wire = || {
            l.conn
                .iter()
                .flat_map(super::super::client::Conn::unanswered)
        };
        for (of, value, known) in m.names_unsaved(wire()) {
            let chat = match of {
                Of::Chat(id, _) => Some(id),
                _ => None,
            };
            let what = What::Again { of, value, known };
            match chat {
                Some(id) => at(id, what, &mut all),
                _ => all.push(Unsent {
                    project: None,
                    node: None,
                    what,
                    wiped: None,
                }),
            }
        }
        let typed = self.btw.typed_on(cx).map(|(on, text)| (on, text, true));
        let put_away = self.btw.unsent.iter();
        let put_away = put_away.map(|(&on, text)| (on, text.clone(), false));
        let refused = m.refused_asks.iter().map(|(node, card, text)| {
            let on = card.map_or(AskOn::Chat(*node as WinId), AskOn::Card);
            (on, text.clone(), false)
        });
        for (on, text, open) in typed.into_iter().chain(put_away).chain(refused) {
            let question = |view| What::Question { text, open, view };
            match on {
                AskOn::Chat(win) => at(win as NodeId, question(None), &mut all),
                AskOn::Card(card) => all.push(Unsent {
                    project: Some(card.project),
                    node: None,
                    what: question(Some(card.view)),
                    wiped: None,
                }),
            }
        }
        for (node, what) in m.sent_unanswered(wire()) {
            at(node, what, &mut all);
        }
        for (node, what) in m.answers_unsaved() {
            at(node, what, &mut all);
        }
        let field = self.perm_reply.as_ref();
        let field = field.map(|r| (&*r.request_id, &*r.input.read(cx).content));
        for (node, what) in m.own_words_unsent(field) {
            at(node, what, &mut all);
        }
        all.extend(m.set_aside.iter().cloned());
        for call in m.never_sent() {
            match call {
                Call::TurnSend {
                    node_id,
                    prompt: text,
                    options,
                    attachments: files,
                    ..
                } => {
                    let what = What::Draft {
                        message: Message { text, files },
                        options,
                        newest: None,
                    };
                    at(node_id, what, &mut all);
                }
                Call::TurnResend {
                    node_id,
                    prompt: Some(text),
                    ..
                } => at(node_id, edited(text), &mut all),
                _ => {}
            }
        }
        all.extend(self.later_typed(cx));
        let kept = &self.kept;
        all.extend(
            (kept
                .waiting
                .iter()
                .chain(&kept.edits)
                .chain(&kept.steps)
                .chain(&kept.later)
                .chain(&kept.abouts))
            .cloned(),
        );
        all.sort_by_key(|u| (u.project.map(|p| p.id), u.node.map(|n| n.id)));
        self.kept.places = places;
        if let Some(l) = self.live_mut() {
            l.model.mark_text_of_wiped(&mut all);
        }
        all
    }

    fn picked(&self, win: WinId) -> TurnOptions {
        let open = self.live_ref().and_then(|l| l.model.made(win as NodeId));
        let left = open.and_then(|(project, _)| {
            let left = self.left.get(&project.id)?;
            (self.workspace != Some(project.id)).then(|| left.picks.options(win))
        });
        left.unwrap_or_else(|| self.controls.options(win))
    }

    pub(crate) fn unsent_found(&mut self, mut all: Vec<Unsent>, cx: &mut Context<Self>) {
        self.kept.taken += 1;
        if let Some(l) = self.live_mut() {
            l.model.learn_text_of_wiped(&all);
        }
        let here = self.unsent(cx);
        if let Some(l) = self.live_mut() {
            l.model.mark_text_of_wiped(&mut all);
        }
        let new = all.into_iter().filter(|u| !here.contains(u));
        self.kept.waiting.extend(new);
        self.keep_now(cx);
        self.redraw_queue(cx);
    }

    pub(crate) fn place_unsent(&mut self, cx: &mut Context<Self>) {
        self.kept.look = true;
        if let Some(l) = self.live_mut() {
            let aside = std::mem::take(&mut l.model.set_aside);
            self.kept.waiting.extend(aside);
        }
        self.say_unread();
        self.late_messages(cx);
        if self.kept.waiting.is_empty() {
            return;
        }
        let Source::Live(l) = &self.source else {
            return;
        };
        let m = &l.model;
        let open = m.current_project().map(Made::from);
        let read = open.is_some_and(|p| {
            m.has_read_nodes_of(p.id) && self.workspace == Some(p.id) && m.connected
        });
        let (cards, requests) = (m.views_read(), m.requests_read());
        let comes_back = |u: &Unsent| match (u.project, u.node) {
            (Some(p), Some(n)) if !u.on_card() => {
                m.index_of(n.id).is_none() && m.may_come_back(p.id, n.id)
            }
            _ => false,
        };
        let (here, away) = (std::mem::take(&mut self.kept.waiting).into_iter()).partition(|u| {
            read && !comes_back(u)
                && (u.project.is_none() || u.project == open)
                && (cards || !u.on_card())
                && (requests || !matches!(u.what, What::OwnWords(_)))
        });
        self.kept.waiting = away;
        let here: Vec<Unsent> = here;
        self.kept.changed |= !here.is_empty();
        for u in here {
            self.place(u, cx);
        }
    }

    fn place(&mut self, u: Unsent, cx: &mut Context<Self>) {
        let Unsent { node, what, .. } = u.clone();
        let Some(l) = self.live_mut() else { return };
        let m = &mut l.model;
        if u.on_card() {
            match what {
                What::Note { view, text, known } => {
                    let calls = m.note_again(view, text, known);
                    l.send_all(calls);
                }
                What::OtherText(text) => {
                    let calls = m.other_text_again(text);
                    l.send_all(calls);
                }
                What::File(file) => {
                    let card = file.card.id;
                    let calls = m.type_in_file_again(file);
                    l.send_all(calls);
                    self.follow_notes(cx);
                    self.save_file(card, cx);
                }
                What::Step { .. } => self.kept.steps.push(u),
                What::Question {
                    text,
                    open,
                    view: Some(view),
                } if m.card(view).is_some() => {
                    if let Some(card) = m.figure_card(view.id) {
                        self.question_back(AskOn::Card(card), &text, open);
                    }
                }
                What::Name { of, text } => save_typed(l, None, of, &text),
                _ => {}
            }
            return;
        }
        if let What::Again { of, value, known } = what {
            if node.is_none_or(|n| m.has(n)) {
                let calls = m.name_again(of, value, known);
                l.send_all(calls);
            }
            return;
        }
        if let What::Pick { options, newest } = what {
            let line = node.map(|n| m.own_line(n.id).map_or(n.id, |l| l.head));
            let old = line.is_some_and(|line| m.spoken_since(line, newest));
            if old || node.is_some_and(|n| !m.has(n)) {
                return;
            }
            let win = line.map_or(EMPTY_WIN, |line| line as WinId);
            let tip = line.and_then(|line| m.own_line(line)).map(|l| l.tip);
            if let Some((tip, chat)) = tip.map(|tip| (tip, m.inherited_options(tip))) {
                self.controls.follow(win, tip, || chat);
            }
            self.controls.pick_again(win, options);
            return self.controls.picked(win, newest);
        }
        let Some(node) = node else {
            let (
                What::Draft {
                    message, options, ..
                },
                Some(project),
            ) = (what, m.project)
            else {
                return;
            };
            self.controls.pick_again(EMPTY_WIN, options);
            let left = self.left.entry(project).or_default();
            return left.new_chat.push_front(message);
        };
        if !m.has(node) {
            return;
        }
        let line = m.own_line(node.id).map_or(node.id, |l| l.head) as WinId;
        match what {
            What::Draft {
                message,
                options,
                newest,
            } => {
                if m.sent_since(line as NodeId, &message.text, newest, None) {
                    return;
                }
                let old = m.spoken_since(line as NodeId, newest);
                if !old {
                    self.controls.pick_again(line, options);
                }
                self.kept.late.push(Late {
                    line,
                    text: message.text.clone(),
                    files: message.files.len(),
                    newest,
                    request: None,
                });
                self.return_to_box(line, message, cx);
            }
            What::Held {
                reply,
                messages,
                after_stop,
                options,
            } => {
                let old = m.spoken_since(line as NodeId, Some(reply.id));
                if !old {
                    self.controls.pick_again(line, options);
                }
                self.place_held(line, reply, messages, after_stop, cx);
            }
            What::Edit { .. } => self.kept.edits.push(u),
            What::AboutInBox { .. } => self.kept.abouts.push(u),
            What::Later { .. } => self.kept.later.push(u),
            What::Question { text, open, .. } => {
                self.question_back(AskOn::Chat(line), &text, open);
            }
            What::About { .. } if !m.heads_chat(node.id) => {}
            What::About {
                text,
                typed_on: Some(typed_on),
            } if m.owner_described_since(node.id, &typed_on, &text) => self.kept.abouts.push(u),
            What::About { text, .. } => {
                let calls = m.save_description(node.id, &text);
                l.send_all(calls);
            }
            What::Name { of, text } => save_typed(l, Some(node.id), of, &text),
            What::Note { .. }
            | What::OtherText(_)
            | What::File(_)
            | What::Step { .. }
            | What::Again { .. }
            | What::Pick { .. } => {}
            What::Sent {
                call,
                request,
                stood,
                newest,
                card,
            } => {
                let mut late = None;
                if let Call::TurnSend {
                    prompt,
                    attachments,
                    ..
                } = &call
                {
                    late = Some(Late {
                        line,
                        text: prompt.clone(),
                        files: attachments.len(),
                        newest: Some(newest),
                        request: Some(request),
                    });
                }
                m.sent_before(call, request, stood, newest, card);
                self.kept.late.extend(late);
                self.take_returned(cx);
            }
            What::Answer {
                request,
                lost,
                field,
                so_far,
            } => {
                m.answer_before(request, lost, field, so_far);
                let calls = std::mem::take(&mut m.view_calls);
                l.send_all(calls);
                l.dirty = true;
                cx.notify();
                self.take_returned(cx);
            }
            What::OwnWords(words) => {
                let open = self.perm_reply.as_ref();
                let field_open = open.is_some_and(|r| words.on(&r.request_id));
                if let Some(l) = self.live_mut() {
                    l.model.own_words_before(words, field_open);
                    l.dirty = true;
                }
                cx.notify();
                self.take_returned(cx);
            }
        }
    }

    fn question_back(&mut self, on: AskOn, text: &str, open: bool) {
        self.btw.put_back(on, text);
        self.kept.btw = open.then(|| on.win()).or(self.kept.btw);
    }

    fn late_messages(&mut self, cx: &mut Context<Self>) {
        if self.kept.late.is_empty() {
            return;
        }
        let late = std::mem::take(&mut self.kept.late);
        let Some(m) = self.live_ref().map(|l| &l.model) else {
            return;
        };
        let (sent, late): (Vec<Late>, _) = (late.into_iter())
            .partition(|t| m.sent_since(t.line as NodeId, &t.text, t.newest, t.request));
        self.kept.late = late;
        for t in sent {
            let same = |text: &str, files: usize| text.trim() == t.text.trim() && files == t.files;
            if !self.has_message_box(t.line) {
                if (self.drafts.get(&t.line)).is_some_and(|d| same(&d.text, d.files.len())) {
                    self.drafts.remove(&t.line);
                }
                continue;
            }
            let input = self.input.clone();
            if let Some(l) = self.live_mut()
                && same(input.read(cx).text(), l.model.attachments.len())
            {
                l.model.attachments.clear();
                input.update(cx, |i, cx| {
                    i.fill(String::new());
                    cx.notify();
                });
            }
        }
    }

    fn place_held(
        &mut self,
        line: WinId,
        reply: Made,
        paragraphs: Vec<Message>,
        after_stop: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.live_mut() else { return };
        let m = &mut l.model;
        let Some(project) = m.project else { return };
        let held = Held {
            project,
            node: reply.id,
            until: Until::ReplyEnds,
            paragraphs,
            after_stop,
        };
        let runs = (m.message(reply.id)).is_some_and(|n| n.status == NodeStatus::Streaming);
        if m.has(reply) && runs {
            return self.queue.hold_again(line, held);
        }
        let message = held.whole();
        let same_files = |n: &Node| {
            let mut sent = n.content.attachments.iter();
            let held = message.files.iter().all(|f| {
                let (name, size) = attach::key(f);
                (sent.next())
                    .is_some_and(|a| (a.kind, &*a.name, a.size) == (f.kind, name, size as u64))
            });
            held && sent.all(|a| a.view_id.is_some() || a.kind == AttachmentKind::Note)
        };
        let sent = m.nodes.iter().any(|n| {
            n.parent_id == Some(reply.id)
                && n.role == Role::User
                && n.status != NodeStatus::Draft
                && n.content.text.trim() == message.text.trim()
                && same_files(n)
                && m.own_line(n.id).is_some_and(|l| l.head as WinId == line)
        });
        if !sent {
            m.status = QUEUE_IS_BACK.into();
            self.return_to_box(line, message, cx);
        }
    }

    pub(crate) fn unsent_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.kept.look) || !self.on_canvas() {
            return;
        }
        if self.msg_edit.is_none() {
            self.edit_again(window, cx);
        }
        self.steps_again(window, cx);
        self.about_in_box_again(window, cx);
        if let Some(win) = self.kept.btw
            && self.scene.windows.iter().any(|w| w.id == win)
            && self
                .live_ref()
                .is_some_and(|l| l.model.mode == Mode::Normal && l.model.left_popup.is_none())
        {
            self.kept.btw = None;
            let keys = window.focused(cx);
            self.open_panel(win, BtwMode::Ask, window, cx);
            if let Some(keys) = keys {
                window.focus(&keys, cx);
            }
        }
    }

    fn about_in_box_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.live_ref().map(|l| &l.model) else {
            return;
        };
        if m.mode != Mode::Normal || self.renaming.is_some() {
            return;
        }
        let half_typed = self.describing.half_typed();
        let tip = |u: &Unsent| {
            let node = u
                .node
                .filter(|n| m.has(*n) && !half_typed.contains_key(&n.id))?;
            let line = m.own_line(node.id)?;
            let drawn = (self.scene.windows.iter()).any(|w| w.id == line.head as WinId);
            drawn.then_some(line.tip)
        };
        let Some((at, tip)) =
            (self.kept.abouts.iter().enumerate()).find_map(|(at, u)| tip(u).map(|tip| (at, tip)))
        else {
            return;
        };
        let what = self.kept.abouts.remove(at).what;
        let beside_newer = matches!(what, What::About { .. });
        let (What::About { text, .. } | What::AboutInBox { text }) = what else {
            return;
        };
        self.with_live(window, cx, |l| {
            l.model.select(Some(tip));
            l.model.arm_description();
            l.model.prompt.set(&text);
            if beside_newer {
                l.model.status = NEWER_STAYS.into();
            }
        });
    }

    pub(super) fn keep_steps(&mut self, ids: &HashSet<WinId>, cx: &App) {
        let gone = |id: &WinId| !ids.contains(id);
        for (&win, &(project, view)) in self.kept.cards.iter().filter(|(id, _)| gone(id)) {
            if let Some(text) = self
                .windows
                .get(&win)
                .and_then(|w| w.read(cx).step_typed(cx))
            {
                self.kept.steps.push(Unsent {
                    project: Some(project),
                    node: None,
                    what: What::Step { view, text },
                    wiped: None,
                });
                self.kept.changed = true;
            }
        }
        self.kept.cards.retain(|id, _| !gone(id));
        let Source::Live(l) = &self.source else {
            return;
        };
        let m = &l.model;
        for w in &self.scene.windows {
            if matches!(w.body, Body::Progress { .. })
                && !self.kept.cards.contains_key(&w.id)
                && let Some(project) = m.current_project()
                && let Some(id) = crate::viewer::view_of_win(w.id)
                && let Some(v) = m.views.iter().find(|v| v.id == id)
            {
                self.kept.cards.insert(w.id, (project.into(), v.into()));
            }
        }
    }

    fn steps_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for u in std::mem::take(&mut self.kept.steps) {
            let What::Step { view, text } = &u.what else {
                continue;
            };
            let there = self
                .live_ref()
                .is_some_and(|l| l.model.card(*view).is_some());
            let drawn = self.windows.get(&crate::viewer::view_win(view.id));
            let back = (drawn.filter(|_| there))
                .is_some_and(|w| w.update(cx, |w, cx| w.step_again(text, window, cx)));
            if !back {
                self.kept.steps.push(u);
            }
        }
    }

    pub(super) fn put_edit_away(&mut self, cx: &App) {
        let Some(edit) = self.msg_edit.take() else {
            return;
        };
        let Some(text) = edit.typed(cx) else { return };
        let Some(m) = self.live_ref().map(|l| &l.model) else {
            return;
        };
        let was = || self.kept.places.get(&edit.node()).copied();
        let Some((project, node)) = m.made(edit.node()).or_else(was) else {
            return;
        };
        let reply = edit.mode() == EditMode::ReplyEdit;
        self.kept.edits.push(Unsent {
            project: Some(project),
            node: Some(node),
            what: What::Edit { reply, text },
            wiped: None,
        });
        self.kept.changed = true;
        if let Some(l) = self.live_mut() {
            l.model.notice(EDIT_IS_KEPT.into());
        }
    }

    pub(super) fn put_about_away(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.about_edit.take() {
            self.place_about(&edit, cx);
        }
    }

    pub(super) fn place_about(&mut self, edit: &AboutEdit, cx: &mut Context<Self>) {
        let typed = edit.unsent(cx);
        if typed.is_some() {
            self.kept.waiting.extend(typed);
            self.kept.changed = true;
            self.place_unsent(cx);
        }
    }

    fn edit_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut edits = std::mem::take(&mut self.kept.edits).into_iter();
        for u in edits.by_ref() {
            let (Some(node), What::Edit { reply, text }) = (u.node, &u.what) else {
                continue;
            };
            let mode = match reply {
                true => EditMode::ReplyEdit,
                false => EditMode::Ask,
            };
            let l = self.live_ref().filter(|l| l.model.has(node));
            let there = l.is_some();
            let says = l.and_then(|l| l.editable(node.id, mode));
            if says.is_some_and(|says| says.trim() == text.trim()) {
                continue;
            }
            if there && self.editor_back(node.id, mode, text.clone(), window, cx) {
                break;
            }
            self.kept.edits.push(u);
        }
        self.kept.edits.extend(edits);
    }
}

fn without_bare_wipe(message: &mut Message) {
    if bare_wipe(&message.text) {
        message.text.clear();
    }
}

fn edited(text: String) -> What {
    What::Edit { reply: false, text }
}

fn about_in_box(text: String) -> What {
    What::AboutInBox { text }
}
