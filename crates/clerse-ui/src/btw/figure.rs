use clerse_protocol::{AttachmentInput, AttachmentKind, ViewId, ViewItem};
use clerse_theme::components as ui;
use clerse_theme::tokens::*;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, WeakEntity,
    Window, div,
};

use super::{Panel, handler};
use crate::app::workbench::Workbench;
use crate::canvas::scene::WinId;
use crate::chat::live::Live;
use crate::figures::{Change, has_been};
use crate::markdown::Block;
use crate::viewer::view_of_win;
use clerse_protocol::{Aside, NodeId, NodeStatus};

const CHANGED: (&str, &str) = ("figure-changed", "The figure changed.");
const AS_BEFORE: (&str, &str) = ("figure-as-before", "The figure is as it was before.");
const SAME: (&str, &str) = ("figure-same", "This is the same figure.");
const NOT_DRAWN: (&str, &str) = (
    "figure-not-drawn",
    "This change cannot be drawn. The figure stays as it was.",
);
const NOT_SAVED: (&str, &str) = (
    "figure-not-saved",
    "This change could not be saved. The figure stays as it was.",
);

const OFF: &str = "figures are switched off in Settings";
const CHAT_GONE: &str = "the chat of this figure is gone";
pub(super) const EMPTY: &str = "No btw yet on this figure.";

pub(super) fn is_drawing(b: &Block) -> bool {
    matches!(b, Block::CodeBlock { lang, .. } if ui::is_figure(lang.as_deref()))
}

fn as_block(source: &str) -> String {
    format!("```ui\n{}\n```", source.trim())
}

fn as_attachment(item: &ViewItem) -> AttachmentInput {
    AttachmentInput {
        kind: AttachmentKind::Note,
        name: item.title.clone(),
        media_type: None,
        data: as_block(item.text.as_deref().unwrap_or_default()),
        upload: None,
    }
}

impl Workbench {
    pub(crate) fn btw_node(&self, win: WinId) -> Option<NodeId> {
        let l = self.live_ref()?;
        match view_of_win(win) {
            Some(view) => l.model.figure_asks_from(l.model.figure(view)?),
            None => super::pick_node(&l.model.nodes, &l.win_of_node, l.model.selected, win),
        }
    }

    pub(super) fn figure_lost_its_chat(&mut self, win: WinId, cx: &mut Context<Self>) -> bool {
        view_of_win(win).is_some() && self.refuse_btw(CHAT_GONE.into(), cx)
    }

    pub(super) fn figure_waits(&mut self, win: WinId, cx: &mut Context<Self>) -> bool {
        let Some((view, l)) = view_of_win(win).zip(self.live_ref()) else {
            return false;
        };
        let why = match l.model.figure_is_asked(view) {
            true => "this figure still waits for an answer",
            false if l.model.figures == Some(false) => OFF,
            false => return false,
        };
        self.refuse_btw(why.into(), cx)
    }

    pub(crate) fn change_figures(&mut self) {
        if let Some(l) = self.live_mut() {
            let calls = l.model.figures_answered();
            l.dirty |= !calls.is_empty();
            l.send_all(calls);
        }
    }

    fn figure_before(&mut self, view: ViewId, window: &mut Window, cx: &mut Context<Self>) {
        self.close_btw(window, cx);
        self.with_live(window, cx, |l| {
            let calls = l.model.figure_before(view);
            l.send_all(calls);
            l.dirty = true;
        });
    }

    fn figure_to_message(&mut self, view: ViewId, window: &mut Window, cx: &mut Context<Self>) {
        let node = self.btw_node(crate::viewer::view_win(view));
        let Some((l, node)) = self.live_ref().zip(node) else {
            return;
        };
        let Some(&chat) = l.win_of_node.get(&node) else {
            return;
        };
        let Some(item) = l.model.figure(view).map(|v| v.item.clone()) else {
            return;
        };
        self.close_btw(window, cx);
        self.type_in(chat, window, cx);
        if self.composer_win != Some(chat) {
            return;
        }
        self.with_live(window, cx, |l| {
            let mine: Vec<String> = (item.versions.iter().chain(&item.text))
                .map(|text| as_block(text))
                .collect();
            let is_mine =
                |a: &AttachmentInput| a.kind == AttachmentKind::Note && mine.contains(&a.data);
            l.model.attachments.retain(|a| !is_mine(a));
            l.model.attach(as_attachment(&item));
            l.dirty = true;
        });
        self.kept.changed = true;
    }

    pub(super) fn figure_change(&self, a: &Aside) -> Option<&Change> {
        self.live_ref()?.model.figure_answers.get(&a.id)
    }

    pub(super) fn can_be_pinned(&self, a: &Aside) -> bool {
        let changes = |l: &Live| l.model.figure_asks.contains_key(&a.id);
        a.status == NodeStatus::Done && !self.live_ref().is_some_and(changes)
    }

    pub(super) fn figure_said(&self, a: &Aside) -> Option<AnyElement> {
        let card = self.live_ref()?.model.figure(a.view_id?)?;
        let touched_since = Some(card.updated_at) > a.content.finished_at;
        let (name, said) = match self.figure_change(a)? {
            Change::CannotBeDrawn => NOT_DRAWN,
            Change::Same => SAME,
            Change::NotSaved => NOT_SAVED,
            Change::To(text) if has_been(&card.item, text) => CHANGED,
            Change::To(_) if touched_since => AS_BEFORE,
            Change::To(_) => return None,
        };
        let said = ui::text(14., BTW_ANSWER)
            .whitespace_normal()
            .debug_selector(|| name.into())
            .child(said);
        Some(said.into_any_element())
    }

    pub(super) fn figure_buttons(
        &self,
        p: &Panel,
        answer: Option<&Change>,
        this: &WeakEntity<Self>,
    ) -> Option<AnyElement> {
        let view = view_of_win(p.win)?;
        let model = &self.live_ref()?.model;
        let item = &model.figure(view)?.item;
        let waits = model.figure_is_asked(view) || model.figure_changes(view);
        if item.versions.is_empty() || waits {
            return None;
        }
        let is_last = answer.is_none_or(
            |a| matches!(a, Change::To(text) if Some(text.as_str()) == item.text.as_deref()),
        );
        let button =
            |id, label, first, f: fn(&mut Self, ViewId, &mut Window, &mut Context<Self>)| {
                let on = handler(this.clone(), move |t, w, cx| f(t, view, w, cx));
                ui::popout_button(id, label, first, on)
            };
        let row = div()
            .flex()
            .gap(u(8.))
            .child(button(
                "figure-to-message",
                "Add to message",
                true,
                Self::figure_to_message,
            ))
            .children(
                is_last.then(|| button("figure-before", "Undo change", false, Self::figure_before)),
            );
        Some(row.into_any_element())
    }
}
