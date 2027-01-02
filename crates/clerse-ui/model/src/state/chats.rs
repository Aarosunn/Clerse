use super::*;
use crate::canvas::layout::{FLOW_X, FLOW_Y};
use crate::canvas::section;
use crate::state::side_windows::SideKey;
use clerse_protocol::SectionLayout;

pub(crate) const NOW_A_CHAT: &str = "it is a chat of its own now";

pub const ADD_VIEWS_WINDOW: &str = "add a Views window";
const DESCRIBING: &str = "description: Enter saves, Esc cancels";

impl Model {
    pub fn surface(&self) -> Option<Surface> {
        if self.view == View::Menu {
            Some(Surface::Hub)
        } else {
            self.project.map(Surface::Canvas)
        }
    }

    pub fn act(&mut self, label: &str, undo: Vec<Call>, redo: Vec<Call>) -> Vec<Call> {
        let mut calls = undo.iter().chain(&redo);
        if !self.connected && !(!redo.is_empty() && calls.all(|c| self.waits_for_daemon(c))) {
            self.status = "not connected".into();
            return vec![];
        }
        if let Some(s) = self.surface() {
            self.undo.push(s, Entry::new(label, undo, redo.clone()));
        }
        redo
    }

    pub(crate) fn push_view_step(
        &mut self,
        view: &clerse_protocol::View,
        label: &str,
        undo: Vec<Call>,
        redo: Vec<Call>,
    ) {
        let entry = Entry::new(label, undo, redo);
        (self.undo).push_doing(Surface::Canvas(view.project_id), entry, &[]);
    }

    pub fn act_local(&mut self, label: &str, l: crate::undo::Local) {
        if let Some(s) = self.surface() {
            self.undo.push(s, Entry::local(label, l));
        }
    }

    pub fn name_thread(
        &mut self,
        label: &str,
        head: NodeId,
        name: String,
        tab: Option<bool>,
    ) -> Vec<Call> {
        use clerse_protocol::Author::{Agent, Owner};
        let title = |t: String, tab_named, by| Call::ChatUpdate {
            node_id: head,
            title: Some(t),
            tab_named,
            description: None,
            by,
            collection: None,
            state: None,
        };
        let was = (self.index_of(head)).map(|i| &self.nodes[i].content);
        let old = was.and_then(|c| c.title.clone()).unwrap_or_default();
        let old_tab = tab.map(|_| was.is_some_and(|c| c.tab_named));
        let undo = if was.is_some_and(|c| c.title_by == Some(Agent)) && !old.is_empty() {
            vec![
                title(String::new(), old_tab, Owner),
                title(old, None, Agent),
            ]
        } else {
            vec![title(old, old_tab, Owner)]
        };
        let redo = vec![title(name, tab, Owner)];
        if let Some(s) = self.surface() {
            self.undo.push(s, Entry::new(label, undo, redo.clone()));
        }
        redo
    }

    pub fn undo(&mut self) -> Vec<Call> {
        self.undo_step(true)
    }

    pub fn redo(&mut self) -> Vec<Call> {
        self.undo_step(false)
    }

    fn undo_step(&mut self, back: bool) -> Vec<Call> {
        let unsettled = |s| {
            let cards = matches!(s, Surface::Canvas(_)) && !self.cards_again.is_empty();
            let wipe = matches!(s, Surface::Canvas(_)) && self.wipe_unsettled();
            cards || wipe || self.wipe_name_is_unread(s, back) || self.undo.unsettled(s)
        };
        if self.connected && self.surface().is_some_and(unsettled) {
            self.status = "still loading".into();
            self.ask_for_missing_wipes();
            return std::mem::take(&mut self.lists_failed);
        }
        let next = (self.surface()).and_then(|s| self.undo.next(s, back));
        let calls = next.map_or(vec![], |e| if back { &e.undo } else { &e.redo }.clone());
        if let Some(e) = next.filter(|_| calls.iter().any(|c| self.takes_a_chat_for_a_branch(c))) {
            let (id, word) = (e.id(), if back { "undo" } else { "redo" });
            self.status = format!("cannot {word} \"{}\": {NOW_A_CHAT}", e.label);
            self.undo.drop_entry(id);
            return vec![];
        }
        if self.connected && self.asks_about_shells(&calls, back) {
            return vec![];
        }
        self.step_now(back)
    }

    pub(super) fn takes_a_chat_for_a_branch(&self, call: &Call) -> bool {
        let (Call::NodeDelete { node_id } | Call::BranchDock { node_id, .. }) = call else {
            return false;
        };
        self.heads_chat(*node_id)
    }

    pub fn says_now_a_chat(&self) -> bool {
        self.status.ends_with(NOW_A_CHAT)
    }

    pub(super) fn step_now(&mut self, back: bool) -> Vec<Call> {
        let Some(s) = self.surface() else {
            return vec![];
        };
        if let Some(next) = self.undo.next(s, back) {
            let ui_only = next.local.is_some() && next.placements.is_none() && next.undo.is_empty();
            let waits = next.only_calls(|c| self.waits_for_daemon(c));
            if !self.connected && !ui_only && !waits {
                self.status = "not connected".into();
                return vec![];
            }
            if next.placements.is_some() && self.saved_layout().is_none() {
                self.status = "the canvas is still loading".into();
                return vec![];
            }
        } else if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        self.name_wipe_step(s, back);
        let e = if back {
            self.undo.undo(s)
        } else {
            self.undo.redo(s)
        };
        let hub = s == Surface::Hub;
        let Some(e) = e else {
            self.status = match (hub, back) {
                (true, true) => "Nothing to undo",
                (true, false) => "Nothing to redo",
                (false, true) => "nothing to undo",
                (false, false) => "nothing to redo",
            }
            .into();
            return vec![];
        };
        let mut e = e.clone();
        self.figure_undone(&e);
        if back {
            self.redo_keeps_windows_that_stand_now(&e);
        }
        match back {
            true => self.onto_cards_now(&mut e.undo, &e.redo),
            false => self.onto_cards_now(&mut e.redo, &e.undo),
        }
        let (word, calls) = if let Some(p) = &e.placements {
            let mut calls = self.placements_step(p, back);
            let (word, mut views) = if back {
                ("undid", e.undo.clone())
            } else {
                ("redid", e.redo.clone())
            };
            if back && e.label == ADD_VIEWS_WINDOW {
                let (open, close) = self.cards_left_out(&calls);
                views.extend(close);
                self.closed_with.insert(e.id(), open);
            } else if !back {
                views.extend(self.closed_with.remove(&e.id()).unwrap_or_default());
            }
            self.show_views(&views);
            calls.extend(views);
            (word, calls)
        } else if back {
            ("undid", self.undo_into_live_collections(e.undo.clone()))
        } else {
            ("redid", e.redo.clone())
        };
        self.status = match (hub, back) {
            (true, true) => format!("Undid: {}", e.label),
            (true, false) => format!("Redid: {}", e.label),
            (false, _) => format!("{word} {}", e.label),
        };
        let local = (e.local.as_ref()).map(|l| if back { l.reversed() } else { l.clone() });
        if calls.is_empty() {
            self.local_steps.extend(local);
        } else {
            let at_once = local.as_ref().is_some_and(crate::undo::Local::at_once);
            let (now, local) = match at_once {
                true => (local, None),
                false => (None, local),
            };
            self.local_steps.extend(now);
            let wipes = |c: &Call| matches!(c, Call::ChatWipe { .. });
            if !back && calls.len() > 1 && calls.iter().all(wipes) {
                return self.wipe_again(e.id(), &calls);
            }
            self.undo.sent(e.id(), local, &calls);
            self.step_goes_out(&calls);
        }
        let line = calls.iter().find_map(|c| match c {
            Call::TurnRestore { node_id } => Some(*node_id),
            _ => None,
        });
        if let Some(node) = line {
            self.goes_out(node, !self.is_of_a_chat(node));
        }
        let line = line.and_then(|n| self.own_line(n));
        if let Some(line) = line {
            self.select(Some(line.tip));
        }
        for c in &calls {
            if let Call::ChatCanvas {
                node_id,
                off_canvas,
            } = c
            {
                match off_canvas {
                    true => self.leave_chat(*node_id),
                    false => {
                        self.opens(*node_id, self.live_selected());
                        self.select_chat(*node_id);
                    }
                }
            }
        }
        for c in &calls {
            if let Call::CanvasSet {
                project_id, layout, ..
            } = c
                && Some(*project_id) == self.project
            {
                self.layout = Some(layout.clone());
            }
        }
        calls
    }

    fn undo_into_live_collections(&self, calls: Vec<Call>) -> Vec<Call> {
        if self.collections.is_empty() {
            return calls;
        }
        let mut calls = calls;
        for c in &mut calls {
            if let Call::ProjectUpdateMany { updates } = c {
                for u in updates {
                    if let Some(to) = &mut u.collection_id
                        && !self.collections.iter().any(|k| k.id == *to)
                    {
                        *to = clerse_protocol::INBOX;
                    }
                }
            }
        }
        calls
    }

    pub fn delete_aside(&mut self, aside_id: AsideId) -> Vec<Call> {
        self.act(
            "delete btw",
            vec![Call::AsideRestore { aside_id }],
            vec![Call::AsideDelete { aside_id }],
        )
    }

    pub fn open_root_chat_count(&self) -> usize {
        self.nodes
            .iter()
            .filter(|n| {
                n.is_chat()
                    && n.content.resend_of.is_none()
                    && !n.content.off_canvas
                    && n.content.state != clerse_protocol::ItemState::Archived
            })
            .count()
    }

    pub fn close_chat(&mut self, root: NodeId) -> Vec<Call> {
        if self.open_root_chat_count() < 2 {
            return vec![];
        }
        if self.connected {
            self.leave_chat(root);
        }
        let canvas = |off_canvas| Call::ChatCanvas {
            node_id: root,
            off_canvas,
        };
        self.act("close chat", vec![canvas(false)], vec![canvas(true)])
    }

    fn leave_chat(&mut self, root: NodeId) {
        if self.selected.and_then(|s| self.root_of(s)) != Some(root) {
            return;
        }
        let roots: Vec<NodeId> = self.chat_roots().iter().map(|n| n.id).collect();
        let node = |id| self.index_of(id).map(|i| &self.nodes[i]);
        let home = clerse_protocol::section_chat(node, root);
        let to = if home != root && roots.contains(&home) {
            Some(home)
        } else {
            let at = roots.iter().position(|&r| r == root);
            at.and_then(|i| roots.get(if i == 0 { 1 } else { i - 1 }).copied())
        };
        if let Some(to) = to {
            self.enter_mode(Mode::Normal);
            self.select_chat(to);
            self.left = Some(root);
        }
    }

    fn select_chat(&mut self, root: NodeId) {
        let tip = self.line_of(root).map_or(root, |l| l.tip);
        self.select(Some(tip));
    }

    pub fn dock_branch(&mut self, head: NodeId, docked: bool, name: &str) -> Vec<Call> {
        let (label, said) = if docked {
            (
                "minimise a branch",
                "is behind the counter of its message (u undoes)",
            )
        } else {
            ("open a branch", "has its own window again (u undoes)")
        };
        self.status = format!("{name} {said}");
        self.act(
            label,
            vec![Call::BranchDock {
                node_id: head,
                docked: !docked,
            }],
            vec![Call::BranchDock {
                node_id: head,
                docked,
            }],
        )
    }

    pub fn reply_to_note(&mut self, reply: NodeId, text: &str) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        let mut calls = match crate::viewer::reply_note(self, reply, text) {
            Ok(c) => c,
            Err(why) => {
                self.status = why;
                return vec![];
            }
        };
        calls.push(Call::ReplyUpdate {
            node_id: reply,
            hidden: Some(true),
            display_text: None,
        });
        self.reply_notes.push((reply, text.to_string()));
        self.status = "reply moved into a note View; the line in the chat opens it again".into();
        calls
    }

    pub(super) fn reply_note_made(&mut self, view: &clerse_protocol::View) {
        let tab = &view.item;
        let Some(at) = self.reply_notes.iter().position(|(n, t)| {
            view.node_id == Some(*n)
                && tab.kind == clerse_protocol::ViewKind::Note
                && tab.text.as_deref() == Some(t)
        }) else {
            return;
        };
        let (reply, _) = self.reply_notes.remove(at);
        let hidden = |hidden| Call::ReplyUpdate {
            node_id: reply,
            hidden: Some(hidden),
            display_text: None,
        };
        self.push_view_step(
            view,
            "move a reply into a note View",
            vec![hidden(false), Call::ViewDelete { view_id: view.id }],
            vec![Call::ViewRestore { view_id: view.id }, hidden(true)],
        );
    }

    pub(super) fn empty_view_made(
        &mut self,
        item: &clerse_protocol::ViewItem,
        view: &clerse_protocol::View,
    ) {
        use clerse_protocol::ViewKind::{File, Image, Note};
        let empty = matches!(item.kind, Note | Image | File)
            && item.text.as_deref().is_none_or(str::is_empty)
            && item.data.is_none()
            && item.tool_use_id.is_none();
        if !empty {
            return;
        }
        self.push_view_step(
            view,
            &format!("new {}", item.title),
            vec![Call::ViewDelete { view_id: view.id }],
            vec![Call::ViewRestore { view_id: view.id }],
        );
    }

    pub fn set_reply_hidden(&mut self, node_id: NodeId, hidden: bool) -> Vec<Call> {
        let label = if hidden { "hide reply" } else { "show reply" };
        self.status = if hidden {
            "reply hidden to one line: click it to open (u undoes)"
        } else {
            "reply opened"
        }
        .into();
        self.act(
            label,
            vec![Call::ReplyUpdate {
                node_id,
                hidden: Some(!hidden),
                display_text: None,
            }],
            vec![Call::ReplyUpdate {
                node_id,
                hidden: Some(hidden),
                display_text: None,
            }],
        )
    }

    pub fn edit_reply_display(
        &mut self,
        node_id: NodeId,
        previous: Option<String>,
        new_text: String,
    ) -> Vec<Call> {
        let who = self.agent_of(node_id);
        self.status = format!("reply edited for display only: {who} still has the original");
        if self.connected {
            self.shown_edits_out.push((node_id, new_text.clone()));
        }
        self.act(
            "edit reply",
            vec![Call::ReplyUpdate {
                node_id,
                hidden: None,
                display_text: Some(previous.unwrap_or_default()),
            }],
            vec![Call::ReplyUpdate {
                node_id,
                hidden: None,
                display_text: Some(new_text),
            }],
        )
    }

    pub(super) fn shown_edit_over(&mut self, node: NodeId, text: &str) -> bool {
        let out = &mut self.shown_edits_out;
        let i = out.iter().position(|(n, t)| *n == node && t == text);
        i.map(|i| out.remove(i)).is_some()
    }

    pub fn shown_edit_back(&mut self) -> Option<(NodeId, String)> {
        let project_id = self.project?;
        if self.shown_edits_back.is_empty()
            || !self.connected
            || !self.listed.contains(&Call::NodeList { project_id })
        {
            return None;
        }
        let mut back = std::mem::take(&mut self.shown_edits_back);
        back.retain(|(n, text)| {
            let shown = self.message(*n).map(|n| &n.content.display_text);
            shown.is_none_or(|t| t.as_ref() != Some(text))
        });
        self.shown_edits_back = back;
        let there = |(n, _): &&(NodeId, String)| self.message(*n).is_some();
        self.shown_edits_back.iter().find(there).cloned()
    }

    pub fn reopen_chat(&mut self, root: NodeId) -> Vec<Call> {
        vec![Call::ChatCanvas {
            node_id: root,
            off_canvas: false,
        }]
    }

    pub fn saved_layout(&self) -> Option<&CanvasLayout> {
        let settled = !self.layout_old && self.wipe_is_read();
        self.layout.as_ref().filter(|_| settled)
    }

    /// A change that was refused because another window's came first goes on top of the answer, and
    /// is saved again (ADR 0018, two windows on one workspace). What this window changed by itself
    /// does not.
    pub(super) fn layout_answered(&mut self, value: Value) -> Vec<Call> {
        let mut layout = match value.is_null() {
            true => Some(CanvasLayout::default()),
            false => parse(value),
        };
        if let Some(layout) = &mut layout {
            self.with_new_numbers(layout);
        }
        if layout.is_none() {
            self.notice("the saved canvas could not be read: changes to it are not saved".into());
        }
        let mut next = layout.clone();
        let mut derived = std::mem::take(&mut self.layout_derived);
        if std::mem::take(&mut self.layout_refused)
            && let Some(project) = self.project
            && let (Some(theirs), Some(before), Some(own)) =
                (&layout, &self.layout_stored, &self.layout)
        {
            let only_here = |root: &NodeId| theirs.sections.iter().all(|s| s.root != *root);
            self.layout_derived = derived.extract_if(|root, _| only_here(root)).collect();
            let mut steps = own.clone();
            steps.sections.retain_mut(|s| {
                if derived.get(&s.root) != Some(s) {
                    return true;
                }
                let was = before.sections.iter().find(|b| b.root == s.root);
                was.map(|b| *s = b.clone()).is_some()
            });
            let own_change = Placements::between(project, before, &steps);
            let mut on_top = own_change.applied(theirs, false);
            if own.camera != before.camera {
                on_top.camera = own.camera;
            }
            if own.selected != before.selected {
                on_top.selected = own.selected;
            }
            next = Some(on_top);
        }
        self.layout_came |= next != self.layout;
        self.layout_old = false;
        self.layout_stored = layout;
        self.layout = next;
        match (self.project, &self.layout) {
            (Some(project_id), Some(layout)) if self.layout != self.layout_stored => {
                let layout = layout.clone();
                vec![Call::CanvasSet {
                    project_id,
                    layout,
                    seen: None,
                }]
            }
            _ => vec![],
        }
    }

    pub(super) fn after_another_window(
        &self,
        call: &Call,
        result: &Result<Value, RpcError>,
    ) -> bool {
        matches!(call, Call::CanvasSet { project_id, .. } if Some(*project_id) == self.project)
            && matches!(result, Err(e) if e.code == ErrorCode::Conflict)
    }

    pub(super) fn read_layout_again(&mut self) -> Vec<Call> {
        self.layout_refused = true;
        match self.project {
            Some(project_id) if !std::mem::replace(&mut self.layout_old, true) => {
                vec![Call::CanvasGet { project_id }]
            }
            _ => vec![],
        }
    }

    pub fn set_layout(&mut self, layout: CanvasLayout, label: Option<&str>) -> Vec<Call> {
        let Some(project_id) = self.project else {
            return vec![];
        };
        if label.is_some() && self.offline() {
            return vec![];
        }
        let Some(before) = self.saved_layout().cloned() else {
            return vec![];
        };
        self.layout = Some(layout.clone());
        let placements = Placements::between(project_id, &before, &layout);
        let set = vec![Call::CanvasSet {
            project_id,
            layout,
            seen: None,
        }];
        match label {
            Some(l) => self.act_placements(l, placements, set),
            None => set,
        }
    }

    pub fn arrange(
        &mut self,
        drawn: &[SectionLayout],
        new: &[SectionLayout],
        label: Option<&str>,
    ) -> Vec<Call> {
        let Some((before, after)) = self.arranged(drawn, new) else {
            return vec![];
        };
        if label.is_some() && self.offline() {
            return vec![];
        }
        self.layout = Some(before);
        self.set_layout(after, label)
    }

    pub fn arrange_local(
        &mut self,
        drawn: &[SectionLayout],
        new: &[SectionLayout],
        label: &str,
        local: crate::undo::Local,
    ) -> Vec<Call> {
        let arranged = self.arranged(drawn, new).filter(|_| self.connected);
        let (Some(project_id), Some((before, after))) = (self.project, arranged) else {
            self.act_local(label, local);
            return vec![];
        };
        let entry =
            Entry::local(label, local).moving(Placements::between(project_id, &before, &after));
        self.layout = Some(after.clone());
        let set = vec![Call::CanvasSet {
            project_id,
            layout: after,
            seen: None,
        }];
        if let Some(s) = self.surface() {
            self.undo.push_doing(s, entry, &set);
        }
        set
    }

    fn offline(&mut self) -> bool {
        if !self.connected {
            self.status = "not connected".into();
        }
        !self.connected
    }

    pub(crate) fn stored_corner(&self, root: NodeId) -> (f64, f64) {
        let saved = self.layout.iter().flat_map(|l| &l.sections);
        (saved.into_iter().find(|s| s.root == root))
            .map_or((FLOW_X.into(), FLOW_Y.into()), |s| (s.x, s.y))
    }

    fn without_places(&self, sections: &[SectionLayout]) -> Vec<SectionLayout> {
        let mut out = sections.to_vec();
        if self.has_places() {
            for s in &mut out {
                (s.x, s.y) = self.stored_corner(s.root);
            }
        }
        out
    }

    fn arranged(
        &self,
        drawn: &[SectionLayout],
        new: &[SectionLayout],
    ) -> Option<(CanvasLayout, CanvasLayout)> {
        let (drawn, new) = (self.without_places(drawn), &self.without_places(new)[..]);
        let saved = self.saved_layout()?;
        let unsaved: Vec<SectionLayout> = (drawn.iter())
            .filter(|d| new.iter().any(|n| n.root == d.root))
            .filter(|d| saved.sections.iter().all(|s| s.root != d.root))
            .cloned()
            .collect();
        let before = section::store(saved, &unsaved);
        let after = section::store(&before, new);
        (after != before).then_some((before, after))
    }

    pub fn arrange_with(
        &mut self,
        drawn: &[SectionLayout],
        new: &[SectionLayout],
        label: &str,
        undo: Vec<Call>,
        redo: Vec<Call>,
    ) -> Vec<Call> {
        let (Some(project_id), Some((before, after))) = (self.project, self.arranged(drawn, new))
        else {
            return self.act(label, undo, redo);
        };
        if self.offline() {
            return vec![];
        }
        let moved = Placements::between(project_id, &before, &after);
        let entry = Entry::new(label, undo, redo.clone()).moving(moved);
        self.show_views(&redo);
        self.layout = Some(after.clone());
        let mut calls = vec![Call::CanvasSet {
            project_id,
            layout: after,
            seen: None,
        }];
        calls.extend(redo);
        if let Some(s) = self.surface() {
            self.undo.push_doing(s, entry, &calls);
        }
        calls
    }

    pub fn takes_back(&self, undo: &Call) -> bool {
        self.surface()
            .is_some_and(|s| self.undo.takes_back(s, undo))
    }

    pub fn arrange_into(
        &mut self,
        drawn: &[SectionLayout],
        new: &[SectionLayout],
        made_by: &Call,
    ) -> Vec<Call> {
        let (Some(project_id), Some((before, after))) = (self.project, self.arranged(drawn, new))
        else {
            return vec![];
        };
        let moved = Placements::between(project_id, &before, &after);
        if let Some(s) = self.surface() {
            self.undo.add_move(s, made_by, moved);
        }
        self.set_layout(after, None)
    }

    fn cards_left_out(&self, next: &[Call]) -> (Vec<Call>, Vec<Call>) {
        let (Some(now), Some(Call::CanvasSet { layout, .. })) = (&self.layout, next.first()) else {
            return (vec![], vec![]);
        };
        let stays = |root, id| {
            (layout.sections.iter()).any(|s| s.root == root && s.windows.iter().any(|w| w.id == id))
        };
        (now.sections.iter())
            .flat_map(|s| s.windows.iter().map(move |w| (s.root, w)))
            .filter(|(root, w)| !stays(*root, w.id))
            .flat_map(|(_, w)| &w.cards)
            .filter_map(|c| {
                crate::viewer::state_step(self, c.view()?, clerse_protocol::ViewState::Closed)
            })
            .unzip()
    }

    fn onto_cards_now(&self, step: &mut [Call], from: &[Call]) {
        let item_for = |id| {
            from.iter().find_map(|c| match c {
                Call::ViewUpdate {
                    view_id,
                    item: Some(item),
                    ..
                } if *view_id == id => Some(item),
                _ => None,
            })
        };
        for c in step {
            if let Call::ViewUpdate {
                view_id,
                item: Some(to),
                ..
            } = c
                && let Some(from) = item_for(*view_id)
                && let Some(v) = self.views.iter().find(|v| v.id == *view_id)
            {
                *to = crate::undo::merge_item(&v.item, from, to);
            }
        }
    }

    pub fn show_views(&mut self, calls: &[Call]) {
        for c in calls {
            let Call::ViewUpdate {
                view_id,
                state,
                linked_id,
                unlink,
                place,
                tile,
                ..
            } = c
            else {
                continue;
            };
            if let Some(v) = self.views.iter_mut().find(|v| v.id == *view_id) {
                v.state = state.unwrap_or(v.state);
                v.place = match tile {
                    true => None,
                    false => place.or(v.place),
                };
                v.linked_id = match unlink {
                    true => None,
                    false => linked_id.or(v.linked_id),
                };
                self.views_rev += 1;
            }
        }
    }

    pub fn restore_sections(&mut self, new: Vec<SectionLayout>) -> Vec<Call> {
        if new.is_empty() {
            return vec![];
        }
        let new = self.without_places(&new);
        let of = |l: &Option<CanvasLayout>, root| {
            let sections = l.iter().flat_map(|l| &l.sections);
            sections.into_iter().find(|s| s.root == root).cloned()
        };
        let own: Vec<SectionLayout> = (new.iter())
            .filter(|n| {
                let now = of(&self.layout, n.root);
                now == of(&self.layout_stored, n.root)
                    || now.as_ref() == self.layout_derived.get(&n.root)
            })
            .cloned()
            .collect();
        let calls = self.arrange(&[], &new, None);
        if !calls.is_empty() {
            self.layout_derived
                .extend(own.into_iter().map(|s| (s.root, s)));
        }
        calls
    }

    pub fn keep_orphans(
        &mut self,
        drawn: &[section::Drawn],
        owners: &HashMap<clerse_protocol::ViewId, crate::derive::ViewOwner>,
    ) -> Vec<Call> {
        let Some(saved) = &self.layout else {
            return vec![];
        };
        let orphans: Vec<_> = (self.views.iter())
            .filter(|v| v.node_id.is_some() && !owners.contains_key(&v.id))
            .map(|v| v.id)
            .collect();
        if orphans.is_empty() {
            return vec![];
        }
        let new: Vec<SectionLayout> = (drawn.iter().map(|s| &s.layout))
            .filter(|s| {
                s.windows
                    .iter()
                    .flat_map(|w| &w.cards)
                    .any(|c| c.view().is_some_and(|v| orphans.contains(&v)))
            })
            .filter(|s| saved.sections.iter().all(|o| o.root != s.root))
            .cloned()
            .collect();
        self.restore_sections(new)
    }

    fn act_placements(&mut self, label: &str, p: Placements, set: Vec<Call>) -> Vec<Call> {
        if let Some(s) = self.surface() {
            self.undo.push_doing(s, Entry::placements(label, p), &set);
        }
        set
    }

    fn placements_step(&self, p: &Placements, back: bool) -> Vec<Call> {
        match self.saved_layout() {
            Some(now) if self.project == Some(p.project_id) => vec![Call::CanvasSet {
                project_id: p.project_id,
                layout: p.applied(now, back),
                seen: None,
            }],
            _ => vec![],
        }
    }

    pub fn aside_branch(&mut self, aside_id: AsideId) -> Vec<Call> {
        let existing = self
            .asides
            .iter()
            .find(|a| a.id == aside_id)
            .and_then(|a| a.branch_node_id)
            .filter(|&id| self.index_of(id).is_some());
        match existing {
            Some(id) => {
                self.select(Some(id));
                vec![]
            }
            None => self.go_to_new(Call::AsideBranch { aside_id }, String::new()),
        }
    }

    pub fn toggle_collection(&mut self) {
        self.left_popup = match self.left_popup {
            Some(LeftPopup::Views) => None,
            _ => Some(LeftPopup::Views),
        };
    }

    pub fn views_open(&self) -> bool {
        self.left_popup == Some(LeftPopup::Views)
    }

    pub fn btw_mode(&self) -> Option<BtwMode> {
        match self.left_popup {
            Some(LeftPopup::Btw(m)) => Some(m),
            _ => None,
        }
    }

    pub fn open_btw(&mut self, mode: BtwMode) {
        self.left_popup = Some(LeftPopup::Btw(mode));
    }

    pub fn toggle_btw_history(&mut self) {
        self.left_popup = match self.left_popup {
            Some(LeftPopup::Btw(BtwMode::Ask)) => {
                Some(LeftPopup::Btw(BtwMode::History { open: None }))
            }
            Some(LeftPopup::Btw(BtwMode::History { .. })) => Some(LeftPopup::Btw(BtwMode::Ask)),
            other => other,
        };
    }

    pub fn expand_btw(&mut self, id: AsideId) {
        if let Some(LeftPopup::Btw(BtwMode::History { open })) = &mut self.left_popup {
            *open = (*open != Some(id)).then_some(id);
        }
    }

    pub fn side_list(&self) -> Option<SideKey> {
        match self.left_popup {
            Some(LeftPopup::Side(key)) => Some(key),
            _ => None,
        }
    }

    pub fn toggle_side_list(&mut self, key: SideKey) {
        self.left_popup = (self.side_list() != Some(key)).then_some(LeftPopup::Side(key));
    }

    pub fn tools_open(&self) -> bool {
        self.left_popup == Some(LeftPopup::Tools)
    }

    pub fn open_tools(&mut self) {
        self.left_popup = Some(LeftPopup::Tools);
    }

    pub fn close_left_popup(&mut self) {
        self.left_popup = None;
    }

    pub(super) fn heads_branch(&self, n: &Node) -> bool {
        let first = n.content.resend_of.and_then(|id| self.index_of(id));
        first.map_or(n, |i| &self.nodes[i]).is_branch()
    }

    pub fn chat_roots(&self) -> Vec<&Node> {
        self.nodes
            .iter()
            .filter(|n| n.is_chat() && !n.content.off_canvas)
            .filter(|n| self.root_of(n.id) == Some(n.id))
            .collect()
    }

    pub fn closed_roots(&self) -> std::collections::BTreeSet<NodeId> {
        (self.nodes.iter())
            .filter(|n| n.is_chat() && n.content.off_canvas)
            .map(|n| n.id)
            .collect()
    }

    pub fn is_off_canvas(&self, id: NodeId) -> bool {
        self.root_of(id)
            .and_then(|r| self.nodes.iter().find(|n| n.id == r))
            .is_some_and(|r| r.content.off_canvas)
    }

    pub fn cycle_chat(&mut self, delta: i64) {
        let roots: Vec<NodeId> = self.chat_roots().iter().map(|n| n.id).collect();
        if roots.is_empty() {
            return;
        }
        let n = roots.len() as i64;
        let cur = self
            .selected
            .and_then(|id| self.root_of(id))
            .and_then(|r| roots.iter().position(|&x| x == r));
        let at = match cur {
            Some(i) => (i as i64 + delta).rem_euclid(n),
            None if delta < 0 => n - 1,
            None => 0,
        };
        self.select_newest_shown(roots[at as usize]);
    }

    pub fn select_newest_shown(&mut self, root: NodeId) {
        let shown = (self.nodes_of_chat(root)).filter(|n| !self.hidden.contains(&n.id));
        let newest = shown.map(|n| n.id).max();
        let in_line = newest.and_then(|n| self.line_of(n)).map(|line| line.tip);
        self.select(in_line.or(newest));
    }

    pub fn chat_newest(&self, root: NodeId) -> Option<NodeId> {
        self.nodes_of_chat(root).map(|n| n.id).max()
    }

    pub fn newest_reply_in_chat(&self, root: NodeId) -> Option<NodeId> {
        let newest = self.nodes_of_chat(root);
        let newest = newest.max_by_key(|n| (n.role == Role::Assistant, n.id));
        newest.map(|n| n.id)
    }

    fn nodes_of_chat(&self, root: NodeId) -> impl Iterator<Item = &Node> {
        let roots = (self.nodes.iter().enumerate())
            .filter(move |(_, n)| n.parent_id.is_none() && self.root_of(n.id) == Some(root));
        roots.flat_map(|(start, _)| {
            self.nodes[start..]
                .iter()
                .zip(&self.depth[start..])
                .enumerate()
                .take_while(|(i, (_, d))| *i == 0 || **d > 0)
                .map(|(_, (node, _))| node)
        })
    }

    pub fn plan_at(&self, mut id: NodeId) -> Option<&[PlanTask]> {
        let epoch = self.nodes[self.index_of(id)?].content.session_epoch;
        loop {
            let n = &self.nodes[self.index_of(id)?];
            if n.content.session_epoch != epoch {
                return None;
            }
            if let Some(p) = self.plans.get(&id) {
                return Some(p);
            }
            id = n.parent_id.or(n.content.resend_of)?;
        }
    }

    pub(super) fn keep_plan(&mut self, node: &Node) {
        let cut = node.parent_id.is_none() && node.content.detached_from.is_some();
        let had = (self.index_of(node.id)).and_then(|i| self.nodes[i].parent_id);
        if cut
            && had.is_some()
            && let Some(plan) = self.plan_at(node.id).map(<[_]>::to_vec)
        {
            self.plans.insert(node.id, plan);
        }
    }

    pub(super) fn plan_calls(&self, wanted: impl Fn(NodeId) -> bool) -> Vec<Call> {
        let goes_on = |n: &&Node| n.status != NodeStatus::Draft && !self.heads_branch(n);
        let followed = self.nodes.iter().filter(goes_on);
        let followed: BTreeSet<NodeId> = followed.filter_map(|n| n.parent_id).collect();
        let silent: Vec<_> = (self.accounts.iter())
            .filter(|a| a.driver != Driver::Claude && a.capabilities.plan)
            .map(|a| a.id)
            .collect();
        self.nodes
            .iter()
            .filter(|n| wanted(n.id))
            .filter(|n| !followed.contains(&n.id) || n.content.detached_from.is_some())
            .filter(|n| {
                if n.content.detached_from.is_some() || silent.contains(&n.account_id) {
                    return true;
                }
                let mut cur = Some(n.id);
                while let Some(id) = cur {
                    let Some(node) = self.nodes.iter().find(|x| x.id == id) else {
                        break;
                    };
                    if node.content.tools.iter().any(|t| is_task_tool(&t.name)) {
                        return true;
                    }
                    cur = node.parent_id;
                }
                false
            })
            .map(|n| Call::PlanGet { node_id: n.id })
            .collect()
    }

    pub(super) fn placed_since(&self, told: &clerse_protocol::View) -> bool {
        let held = self.views.iter().find(|v| v.id == told.id);
        held.filter(|v| v.place.is_some() && told.place.is_none())
            .is_some_and(|v| {
                let unplaced = clerse_protocol::View {
                    place: None,
                    ..v.clone()
                };
                unplaced == *told
            })
    }

    pub(super) fn upsert_view(&mut self, v: clerse_protocol::View) {
        let v = self.with_ours(self.with_picture(v));
        self.card_seen(&v);
        if Some(v.project_id) != self.project {
            self.card_left_changed(v);
            return;
        }
        self.views_rev += 1;
        match self.views.iter_mut().find(|x| x.id == v.id) {
            Some(x) => *x = v,
            None => {
                self.views.push(v);
                self.views.sort_by_key(|x| x.id);
            }
        }
    }

    pub(super) fn subtree(&self, id: NodeId) -> BTreeSet<NodeId> {
        let Some(i) = self.index_of(id) else {
            return BTreeSet::new();
        };
        let mut gone: BTreeSet<NodeId> =
            (crate::derive::attempts_of(&self.nodes, id).into_iter()).collect();
        for n in &self.nodes[i..] {
            if n.parent_id.is_some_and(|p| gone.contains(&p)) {
                gone.insert(n.id);
            }
        }
        gone
    }

    pub(super) fn drop_subtree(&mut self, id: NodeId) {
        let Some(i) = self.index_of(id) else {
            return;
        };
        let up = self.nodes[i].toward_chat();
        let gone = self.subtree(id);
        self.nodes.retain(|n| !gone.contains(&n.id));
        self.reorder();
        self.plans.retain(|k, _| !gone.contains(k));
        self.context.retain(|k, _| !gone.contains(k));
        if self.selected.is_some_and(|s| gone.contains(&s)) {
            self.selected = None;
            self.followed = None;
            self.select(up);
        }
    }

    pub(super) fn upsert_aside(&mut self, a: Aside) {
        self.aside_seen(&a);
        match self.asides.iter_mut().find(|x| x.id == a.id) {
            Some(x) => *x = a,
            None => {
                self.asides.push(a);
                self.asides.sort_by_key(|x| std::cmp::Reverse(x.id));
            }
        }
    }

    pub fn root_of(&self, id: NodeId) -> Option<NodeId> {
        let nodes = &self.nodes;
        let mut at = self.index_of(id)?;
        while let Some(up) = nodes[at].toward_chat() {
            let before = nodes[..at].iter().rposition(|n| n.id == up);
            at = match before.or_else(|| self.index_of(up)) {
                Some(up) => up,
                None if nodes[at].parent_id.is_none() => break,
                None => return None,
            };
        }
        Some(nodes[at].id)
    }

    pub fn arm_description(&mut self) {
        let Some(root) = self.live_selected().and_then(|id| self.root_of(id)) else {
            self.status = "select a chat to describe".into();
            return;
        };
        let current = self.description_of(root).to_owned();
        self.set_mode(Mode::Insert);
        self.keys_to_box = true;
        self.prompt.set(&current);
        self.desc_armed = Some(root);
        self.status.clear();
    }

    pub fn box_sign(&self) -> Option<&'static str> {
        self.desc_armed.map(|_| DESCRIBING)
    }

    pub fn typing_brings_sign_back(&mut self) -> bool {
        let covered = self.desc_armed.is_some()
            && self.connected
            && !self.status.is_empty()
            && !self.status_is_error()
            && self.selected.is_some_and(|at| self.says_under(at));
        if covered {
            self.status.clear();
        }
        covered
    }

    pub fn leave_description(&mut self) {
        if self.desc_armed.take().is_none() {
            return;
        }
        self.prompt.take();
        self.first_returned_to_box();
    }
}

pub fn root_of(model: &Model, id: NodeId) -> NodeId {
    model.root_of(id).unwrap_or(id)
}
