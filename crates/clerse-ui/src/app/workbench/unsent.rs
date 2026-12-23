//! Typed text survives the app: what is typed or queued and not sent is collected here for
//! `app::unsent`, which has it on disk, and what an earlier app left goes back where it was.
//!
//! Once a second at most, and at once when a message leaves the text box. A text comes back when
//! its workspace is open and read. Nothing is sent by that: a queue goes on waiting only for a
//! reply that still runs. One whose reply ended while no app was there is in its text box, as after
//! a failed reply, for the user to look at and send.

use std::path::PathBuf;
use std::time::Duration;

use clerse_protocol::{AttachmentKind, Call, Node, NodeStatus, ProjectId, Role, TurnOptions};
use clerse_theme::components::EditMode;
use futures::StreamExt;

use super::rename::save_typed;
use super::*;
use crate::app::unsent::{Keeper, Said};
use crate::chat::attach;
use crate::chat::queue::{Held, Message};
use crate::state::BtwMode;
use crate::state::unsent::{Made, Of, Unsent, What};

const QUEUE_IS_BACK: &str = "a queued message is back in its text box: the reply it waited for ended while Clerse was closed";
const EDIT_IS_KEPT: &str =
    "the text you changed is kept: its editor opens again when the message is back";

/// The longest the app's end waits for the daemon to take the last calls.
const LAST_CALLS: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(crate) struct Kept {
    /// None in fixtures and tests: nothing is kept.
    keeper: Option<Keeper>,
    /// What could not be brought back, until the workspace is there and the status line stands.
    unread: Vec<String>,
    /// What the status line says while the last write failed.
    not_saved: Option<String>,
    /// The window stayed open once to say that.
    told_at_end: bool,
    /// Something may have been typed since the last write.
    pub(crate) changed: bool,
    /// How many batches of other apps are part of what is here.
    taken: usize,
    /// Not where it was yet: its workspace is not open.
    waiting: Vec<Unsent>,
    /// Editors that open again once their message is drawn and no other one is open.
    edits: Vec<Unsent>,
    /// Descriptions for the text box, once it is free.
    abouts: Vec<Unsent>,
    /// What went back into a text box, while its message can still arrive.
    late: Vec<Late>,
    /// Texts for the "Add a step" lines of cards that are not drawn (yet, or any more).
    steps: Vec<Unsent>,
    /// The workspace and the card of each window with such a line.
    cards: HashMap<WinId, (Made, Made)>,
    /// The btw panel of this window was open.
    btw: Option<WinId>,
    /// The scene changed: one of these two may be possible now.
    look: bool,
    /// Where each text is whose chat may go away meanwhile (its workspace, its message).
    places: HashMap<NodeId, (Made, Made)>,
}

/// The text of a message that may have been sent: a daemon that stood still stores it when it goes
/// on.
struct Late {
    line: WinId,
    text: String,
    files: usize,
    newest: Option<NodeId>,
    request: Option<u64>,
}

impl Workbench {
    /// Keep unsent text in folder `dir`, and bring back what is there.
    pub(crate) fn keep_unsent_in(&mut self, dir: PathBuf, window: &Window, cx: &mut Context<Self>) {
        let (keeper, mut said) = Keeper::start(dir);
        self.kept.keeper = Some(keeper);
        let task = cx.spawn(async move |this, cx| {
            while let Some(said) = said.next().await {
                if this.update(cx, |t, cx| t.keeper_said(said, cx)).is_err() {
                    return; // window closed
                }
            }
        });
        self._tasks.push(task);
        // The window is to close. If the text cannot be saved it stays, once, and says so.
        let me = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            me.update(cx, |t, cx| t.may_close(cx)).unwrap_or(true)
        });
        // The window is closed, or the app is told to end.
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
            }
        }
        cx.notify();
    }

    /// It stands in the status line for as long as it is so: another message there is replaced at the
    /// next try.
    fn say_not_saved(&mut self, why: &str) {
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

    /// What could not be brought back is said once the workspace is there.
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

    /// Whether the window closes now. The user is told what they would lose, and closes it again if that
    /// is what they want.
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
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

    /// Write what changed since the last time. Called once a second.
    pub(crate) fn keep_unsent(&mut self, cx: &App) {
        if std::mem::take(&mut self.kept.changed) {
            self.keep_now(cx);
        }
    }

    /// The same without waiting for the next second: a message left the text box or the queue.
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
        // Notes are the daemon's: what waits for a quiet moment goes now.
        let notes = self.note_saves.take_all();
        if let Some(l) = self.live_mut() {
            let calls = crate::viewer::apply_note_edits(&mut l.model, notes);
            l.send_all(calls);
            if let Some(conn) = &l.conn {
                conn.finish(LAST_CALLS);
            }
        }
        self.keep_now(cx);
        self.kept.keeper.as_ref().map_or(Ok(()), Keeper::done)
    }

    /// Everything the user wrote that no message of the daemon holds.
    pub(crate) fn unsent(&mut self, cx: &App) -> Vec<Unsent> {
        let was = std::mem::take(&mut self.kept.places);
        let mut places = HashMap::new();
        let Some(l) = self.live_ref() else {
            return vec![];
        };
        let m = &l.model;
        let mut all: Vec<Unsent> = vec![];
        let mut at = |node: NodeId, what: What, all: &mut Vec<Unsent>| {
            // A chat deleted meanwhile keeps its text: undo brings it back.
            let Some(place) = m.made(node).or_else(|| was.get(&node).copied()) else {
                return;
            };
            places.insert(node, place);
            let (project, node) = (Some(place.0), Some(place.1));
            all.push(Unsent {
                project,
                node,
                what,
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
                });
            }
        };
        let draft = |win: WinId, message: Message| What::Draft {
            message,
            options: self.picked(win),
            newest: m.newest_before(win as NodeId),
        };

        // The text box. What it holds can be for another place than its chat.
        let mut typed = Message {
            text: self.input.read(cx).text().to_string(),
            files: m.attachments.clone(),
        };
        let line = self.composer_win.filter(|&w| w != EMPTY_WIN);
        let elsewhere = match (m.resend, m.desc_armed, line.filter(|_| m.btw_armed)) {
            (Some(node), ..) => Some((node, EDITED)),
            (_, Some(chat), _) => Some((chat, ABOUT_IN_BOX)),
            (.., Some(line)) => Some((line as NodeId, ASKED)),
            _ => None,
        };
        if let Some((node, what)) = elsewhere
            && !typed.text.trim().is_empty()
        {
            at(node, what(std::mem::take(&mut typed.text)), &mut all);
        }
        // And those of the other lines. What was typed for a window that is on its way is in the box
        // the user came from: after a restart nobody waits for that window.
        let open = self.workspace;
        let mut boxes = vec![(self.composer_win.unwrap_or(EMPTY_WIN), open, typed)];
        boxes.extend(
            self.drafts
                .iter()
                .map(|(&win, message)| (win, open, message.clone())),
        );
        for (win, project, message) in &mut boxes {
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
                    new_chat(project, message, options, &mut all)
                }
                false => at(win as NodeId, draft(win, message), &mut all),
            }
        }
        // The other workspaces.
        for (&project, left) in &self.left {
            let options = left.picks.options(EMPTY_WIN);
            new_chat(Some(project), left.new_chat.clone(), options, &mut all);
        }
        for (project, message, options) in m.first_unsent() {
            new_chat(Some(project), message, options, &mut all);
        }
        // What was picked, beside a text or alone.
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
                });
            }
        }
        // The queues.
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
        // The editors.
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
        if let Some(edit) = &self.about_edit
            && let Some(crate::derive::TitleKey::Chat(root)) = l.title_key.get(&edit.win())
        {
            let text = edit.editor.read(cx).text();
            if text.trim() != edit.was.trim() {
                at(*root, ABOUT(text.to_string()), &mut all);
            }
        }
        for (root, text) in m.abouts_unsaved() {
            at(root, ABOUT(text.to_string()), &mut all);
        }
        // The cards.
        let on_card = |project: Option<ProjectId>, what: What, all: &mut Vec<Unsent>| {
            let project = project.and_then(|id| m.projects.iter().find(|p| p.id == id));
            if let Some(project) = project {
                all.push(Unsent {
                    project: Some(project.into()),
                    node: None,
                    what,
                });
            }
        };
        for (project, what) in m.notes_unsaved() {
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
        let wire = || l.conn.iter().flat_map(|conn| conn.unanswered());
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
                }),
            }
        }
        // Side questions.
        if let Some((win, text)) = self.btw.typed(cx) {
            at(win as NodeId, What::Question { text, open: true }, &mut all);
        }
        for (&win, text) in &self.btw.unsent {
            at(win as NodeId, ASKED(text.clone()), &mut all);
        }
        // What went out without an answer, and what still waits to go out.
        for (node, what) in m.sent_unanswered(wire()) {
            at(node, what, &mut all);
        }
        for call in m.never_sent() {
            match call {
                Call::TurnSend {
                    node_id,
                    prompt: text,
                    options,
                    attachments: files,
                } => {
                    let what = What::Draft {
                        message: Message { text, files },
                        options,
                        newest: None,
                    };
                    at(node_id, what, &mut all)
                }
                Call::TurnResend {
                    node_id,
                    prompt: Some(text),
                    ..
                } => at(node_id, EDITED(text), &mut all),
                _ => {}
            }
        }
        // What has not been put back yet.
        let kept = &self.kept;
        all.extend(
            (kept
                .waiting
                .iter()
                .chain(&kept.edits)
                .chain(&kept.steps)
                .chain(&kept.abouts))
            .cloned(),
        );
        // The maps have no order: the same texts are the same file.
        all.sort_by_key(|u| (u.project.map(|p| p.id), u.node.map(|n| n.id)));
        self.kept.places = places;
        all
    }

    /// What is picked for line `win`, in the open workspace or in one that was left.
    fn picked(&self, win: WinId) -> TurnOptions {
        let open = self.live_ref().and_then(|l| l.model.made(win as NodeId));
        let left = open.and_then(|(project, _)| {
            let left = self.left.get(&project.id)?;
            (self.workspace != Some(project.id)).then(|| left.picks.options(win))
        });
        left.unwrap_or_else(|| self.controls.options(win))
    }

    /// Another app left this.
    pub(crate) fn unsent_found(&mut self, all: Vec<Unsent>, cx: &mut Context<Self>) {
        self.kept.taken += 1;
        // An app that ended while it took over another's texts left them twice.
        let here = self.unsent(cx);
        let new = all.into_iter().filter(|u| !here.contains(u));
        self.kept.waiting.extend(new);
        self.kept.changed = true;
        self.redraw_queue(cx);
    }

    /// Put back what was written in the workspace that is open now, once it is read.
    pub(crate) fn place_unsent(&mut self, cx: &mut Context<Self>) {
        self.kept.look = true;
        self.say_unread();
        self.late_messages(cx);
        if self.kept.waiting.is_empty() {
            return;
        }
        let Some(m) = self.live_ref().map(|l| &l.model) else {
            return;
        };
        let open = m.current_project().map(Made::from);
        let read = open.is_some_and(|p| {
            m.nodes_of == Some(p.id) && self.workspace == Some(p.id) && m.connected
        });
        let cards = m.views_read();
        // Typed before any workspace was open: that is for the first.
        let (here, away) = (std::mem::take(&mut self.kept.waiting).into_iter()).partition(|u| {
            read && (u.project.is_none() || u.project == open) && (cards || !u.on_card())
        });
        self.kept.waiting = away;
        let here: Vec<Unsent> = here;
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
                What::Step { .. } => self.kept.steps.push(u),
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
            return self.pick_for_next(win, newest);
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
            // `new_chat_back` has it in the box, also when there is a chat by now.
            let left = self.left.entry(project).or_default();
            return left.new_chat.push_front(message);
        };
        if !m.has(node) {
            return; // the user deleted the chat, and the undo of that ended with the app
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
            What::Question { text, open } => {
                let unsent = self.btw.unsent.entry(line).or_default();
                *unsent = Message::in_front(&text, unsent);
                self.kept.btw = open.then_some(line).or(self.kept.btw);
            }
            // Leaving the field saves it, and so did the end of the app.
            What::About { text } => {
                let calls = m.save_description(node.id, &text);
                l.send_all(calls);
            }
            What::Name { of, text } => save_typed(l, Some(node.id), of, &text),
            What::Note { .. } | What::Step { .. } | What::Again { .. } | What::Pick { .. } => {} // above
            What::Sent {
                call,
                request,
                stood,
                newest,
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
                m.sent_before(call, request, stood, newest);
                self.kept.late.extend(late);
                self.take_returned(cx);
            }
        }
    }

    /// Messages that arrived after their text went back into its box: it leaves that again, if
    /// nobody has changed it.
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
            if self.composer_win != Some(t.line) {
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

    /// The queue of `line` waited for `reply`.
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
            paragraphs,
            after_stop,
        };
        let runs = (m.message(reply.id)).is_some_and(|n| n.status == NodeStatus::Streaming);
        if m.has(reply) && runs {
            return self.queue.hold_again(line, held);
        }
        let message = held.whole();
        // It was sent, and the app ended before it wrote that down.
        let same_files = |n: &Node| {
            let mut sent = n.content.attachments.iter();
            let held = message.files.iter().all(|f| {
                let (name, size) = attach::key(f);
                (sent.next())
                    .is_some_and(|a| (a.kind, &*a.name, a.size) == (f.kind, name, size as u64))
            });
            // Behind them are the daemon's own: linked Views and notes to the CLI.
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

    /// An editor or the btw panel that was open is again, once there is a place for it. The keys stay
    /// where the user has them.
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
                window.focus(&keys);
            }
        }
    }

    /// The description that was being typed in the text box is there again. It takes the keys, as `E`
    /// does, so only while nothing else is going on.
    fn about_in_box_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(u) = self.kept.abouts.first() else {
            return;
        };
        let (Some(node), What::AboutInBox { text }) = (u.node, u.what.clone()) else {
            return;
        };
        let Some(m) = self.live_ref().map(|l| &l.model) else {
            return;
        };
        let line = m.own_line(node.id).map(|l| (l.head as WinId, l.tip));
        let free = m.mode == Mode::Normal
            && m.attachments.is_empty()
            && self.input.read(cx).text().is_empty()
            && self.renaming.is_none();
        let (true, true, Some((win, tip))) = (free, m.has(node), line) else {
            return;
        };
        if self.drafts.get(&win).is_some_and(|d| !d.is_empty()) {
            return;
        }
        self.kept.abouts.remove(0);
        self.with_live(window, cx, |l| {
            l.model.select(Some(tip));
            l.model.arm_description();
            l.model.prompt.set(&text);
        });
    }

    /// Only the windows `ids` stay: what stands in the "Add a step" line of another waits for its
    /// return (another workspace was opened, a tab was closed).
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
            // Not of the open workspace, or not read again yet.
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

    /// The message that is edited is not drawn any more: what was changed waits until it is, as after a
    /// restart (`edit_again`).
    pub(super) fn put_edit_away(&mut self, cx: &App) {
        let Some(edit) = self.msg_edit.take() else {
            return;
        };
        let Some(text) = edit.typed(cx) else { return };
        let Some(m) = self.live_ref().map(|l| &l.model) else {
            return;
        };
        // One that was deleted is known from the last time everything was written down.
        let was = || self.kept.places.get(&edit.node()).copied();
        let Some((project, node)) = m.made(edit.node()).or_else(was) else {
            return;
        };
        let reply = edit.mode() == EditMode::ReplyEdit;
        self.kept.edits.push(Unsent {
            project: Some(project),
            node: Some(node),
            what: What::Edit { reply, text },
        });
        self.kept.changed = true;
        if let Some(l) = self.live_mut() {
            l.model.notice(EDIT_IS_KEPT.into());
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
                continue; // it was saved
            }
            if there && self.editor_back(node.id, mode, text.clone(), window, cx) {
                break;
            }
            self.kept.edits.push(u);
        }
        self.kept.edits.extend(edits);
    }
}

const EDITED: fn(String) -> What = |text| What::Edit { reply: false, text };
const ABOUT: fn(String) -> What = |text| What::About { text };
const ABOUT_IN_BOX: fn(String) -> What = |text| What::AboutInBox { text };
const ASKED: fn(String) -> What = |text| What::Question { text, open: false };
