use clerse_protocol::ViewId;
use gpui::Context;

use crate::app::workbench::Workbench;
use crate::state::FileAt;
use crate::state::files::NotSaved;
use crate::state::unsent::TypedInFile;
use crate::viewer::on_disk::{self, Saved};
use crate::viewer::{SAVE_AFTER_MS, far, view_win};

const TRY_AGAIN_MS: u64 = 5000;

impl Workbench {
    pub(crate) fn save_file(&mut self, card: ViewId, cx: &mut Context<Self>) {
        let Some(l) = self.live_mut() else {
            return;
        };
        let Some(sent) = l.model.begin_save_unless_one_runs(card) else {
            return self.save_file_later(card, SAVE_AFTER_MS, cx);
        };
        let TypedInFile {
            path, base, text, ..
        } = sent.clone();
        let (line, before) = (l.model.far_line(), l.model.maybe_written(card));
        let save = (cx.background_executor()).spawn(async move {
            match path {
                FileAt::Here(path) => Ok(on_disk::save(&path, &base, &text)?),
                FileAt::Far(file) => far::save(&line, &file, &base, &text, before).await,
            }
        });
        cx.spawn(async move |this, cx| {
            let saved = save.await;
            this.update(cx, |t, cx| t.file_answered(&sent, saved, cx))
                .ok();
        })
        .detach();
    }

    fn save_file_later(&mut self, card: ViewId, wait_ms: u64, cx: &mut Context<Self>) {
        let due_at = self.now_ms() as u64 + wait_ms;
        let typed = (self.live_ref()).and_then(|l| l.model.typed_in_file(card));
        if let Some(text) = typed.map(|t| t.file.text.clone()) {
            self.note_saves.try_later(card, text, due_at);
            self.arm_for_next_save(cx);
        }
    }

    fn file_answered(
        &mut self,
        sent: &TypedInFile,
        saved: Result<Saved, NotSaved>,
        cx: &mut Context<Self>,
    ) {
        let card = sent.card.id;
        let window = self.windows.get(&view_win(card)).cloned();
        let Some(l) = self.live_mut() else {
            return;
        };
        match saved {
            Err(NotSaved { why, maybe }) => {
                l.model.may_be_written(card, &sent.path, maybe);
                l.model.file_not_saved(card, &sent.path, why);
                (l.model).say_what_no_card_shows(card, window.is_some());
            }
            Ok(saved) if saved.is_typed_in_it => {
                l.model.file_has(card, &sent.path, sent.text.clone());
                if let Some(w) = window {
                    w.update(cx, |w, cx| w.file_has(sent, saved, cx));
                }
            }
            Ok(saved) => {
                let calls = l.model.same_lines_in_file(card, &sent.path, &sent.text);
                l.send_all(calls);
                if l.model.typed_in_file(card).is_none()
                    && let Some(w) = window
                {
                    w.update(cx, |w, cx| w.file_is(sent, saved, cx));
                }
            }
        }
        if l.model.typed_in_file(card).is_some() {
            self.save_file_later(card, TRY_AGAIN_MS, cx);
        } else {
            self.note_saves.take(card);
        }
        self.follow_notes(cx);
        self.keep_now(cx);
        cx.notify();
    }
}
