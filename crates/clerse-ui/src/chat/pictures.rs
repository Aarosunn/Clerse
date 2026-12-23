//! The pictures of messages already sent. A row that draws one holds it ([`SentPicture`]), and gpui
//! lets a row's state go with the first frame that does not draw it: with its last holder the
//! picture is freed. Its size stays, so its message is as high when it comes back.

use std::collections::HashMap;
use std::sync::Arc;

use clerse_protocol::{AttachmentId, AttachmentKind, AttachmentRef, Call};
use clerse_theme::Icon;
use clerse_theme::components as ui;
use gpui::prelude::*;
use gpui::{App, Context, Entity, EntityId, EventEmitter, RenderImage, Task, WeakEntity, Window};

use super::attach;
use super::thumbs::AT_ONCE;
use crate::app::workbench::{Source, Workbench};
use crate::state::Fetched;

#[derive(Default)]
pub struct SentPictures {
    list: HashMap<AttachmentId, Sent>,
    sizes: HashMap<AttachmentId, (f32, f32)>,
}

struct Sent {
    holds: Vec<WeakEntity<Hold>>,
    state: State,
}

enum State {
    Wanted,
    Asked,
    /// Its base64, until its turn to be made comes.
    Here(String),
    Making(Task<()>),
    Made(Arc<RenderImage>),
    /// The daemon does not have it, or it cannot be read.
    Broken,
}

struct Hold;

impl Hold {
    fn new(id: AttachmentId, pictures: &Entity<SentPictures>, cx: &mut Context<Self>) -> Self {
        let (me, key) = (cx.weak_entity(), cx.entity_id());
        pictures.update(cx, |p, cx| p.hold(id, me, cx));
        let pictures = pictures.downgrade();
        cx.on_release(move |_, cx| {
            pictures.update(cx, |p, cx| p.let_go(id, key, cx)).ok();
        })
        .detach();
        Hold
    }
}

/// An event, because rows are made during a draw, and a notify made then reaches no observer (gpui
/// `invalidate_view`).
pub(crate) struct Wanted;

impl EventEmitter<Wanted> for SentPictures {}

impl SentPictures {
    fn get(&self, id: AttachmentId) -> (Option<Arc<RenderImage>>, Option<(f32, f32)>) {
        let made = match self.list.get(&id).map(|s| &s.state) {
            Some(State::Made(p)) => Some(p.clone()),
            _ => None,
        };
        (made, self.sizes.get(&id).copied())
    }

    fn hold(&mut self, id: AttachmentId, by: WeakEntity<Hold>, cx: &mut Context<Self>) {
        let sent = self.list.entry(id).or_insert_with(|| {
            cx.emit(Wanted);
            Sent {
                holds: vec![],
                state: State::Wanted,
            }
        });
        sent.holds.push(by);
    }

    fn let_go(&mut self, id: AttachmentId, by: EntityId, cx: &mut Context<Self>) {
        let Some(sent) = self.list.get_mut(&id) else {
            return;
        };
        sent.holds.retain(|h| h.entity_id() != by);
        if !sent.holds.is_empty() {
            return;
        }
        if let Some(State::Made(p)) = self.list.remove(&id).map(|s| s.state) {
            // `App::drop_image` misses a window that is being updated.
            cx.defer(move |cx| cx.drop_image(p, None));
        }
        self.make_next(cx);
    }

    fn take_wanted(&mut self) -> Vec<AttachmentId> {
        (self.list.iter_mut())
            .filter(|(_, s)| matches!(s.state, State::Wanted))
            .map(|(id, s)| {
                s.state = State::Asked;
                *id
            })
            .collect()
    }

    fn answered(&mut self, id: AttachmentId, got: Fetched, cx: &mut Context<Self>) {
        if let Some(sent) = self.list.get_mut(&id)
            && matches!(sent.state, State::Asked)
        {
            sent.state = match got {
                Fetched::Data(data) => State::Here(data),
                Fetched::Refused => State::Broken,
                Fetched::Lost => State::Wanted,
            };
            self.make_next(cx);
        }
    }

    fn make_next(&mut self, cx: &mut Context<Self>) {
        let making = |s: &&Sent| matches!(s.state, State::Making(_));
        let mut free = AT_ONCE.saturating_sub(self.list.values().filter(making).count());
        for (&id, sent) in &mut self.list {
            if free == 0 {
                return;
            }
            if let State::Here(data) = &mut sent.state {
                sent.state = State::Making(make(id, std::mem::take(data), cx));
                free -= 1;
            }
        }
    }

    fn made(
        &mut self,
        id: AttachmentId,
        picture: Option<(RenderImage, (f32, f32))>,
        cx: &mut Context<Self>,
    ) {
        if let Some(sent) = self.list.get_mut(&id) {
            let state = match picture {
                Some((p, size)) => {
                    self.sizes.insert(id, size);
                    State::Made(Arc::new(p))
                }
                None => State::Broken,
            };
            // This runs in that task: dropping it here would stop it halfway.
            if let State::Making(done) = std::mem::replace(&mut sent.state, state) {
                done.detach();
            }
            for h in &sent.holds {
                h.update(cx, |_, cx| cx.notify()).ok();
            }
        }
        self.make_next(cx);
    }
}

fn make(id: AttachmentId, data: String, cx: &mut Context<SentPictures>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let picture = cx
            .background_executor()
            .spawn(async move { attach::picture(&data) })
            .await;
        this.update(cx, |p, cx| p.made(id, picture, cx)).ok();
    })
}

impl Workbench {
    pub(crate) fn sync_pictures(&mut self, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let answers = std::mem::take(&mut l.model.fetched);
        let connected = l.model.connected;
        let ask = self.pictures.update(cx, |p, cx| {
            for (id, got) in answers {
                p.answered(id, got, cx);
            }
            if connected { p.take_wanted() } else { vec![] }
        });
        if !ask.is_empty() {
            let get = |id| Call::AttachmentGet { id };
            l.send_all(ask.into_iter().map(get).collect());
        }
    }

    pub fn show_sent_files(&mut self, cx: &mut Context<Self>) {
        let pictures = crate::fixtures::sent_pictures();
        self.pictures.update(cx, |p, cx| {
            for (id, data) in pictures {
                let (holds, state) = (vec![], State::Here(data));
                p.list.insert(id, Sent { holds, state });
            }
            p.make_next(cx);
        });
    }
}

/// `pictures`: `None` in a window that shows none (a miniature without a workbench, a test).
/// `drawn`: the row is on screen, not only measured.
pub(super) fn sent_files(
    files: &[AttachmentRef],
    pictures: Option<&Entity<SentPictures>>,
    drawn: bool,
) -> impl IntoElement {
    ui::sent_files(files.iter().map(|f| {
        let name = f.name.clone().into();
        match (f.kind, pictures) {
            (AttachmentKind::Image, Some(p)) => SentPicture {
                id: f.id,
                name,
                pictures: p.clone(),
                drawn,
            }
            .into_any_element(),
            (AttachmentKind::Image, None) => ui::sent_file(name, Icon::Image).into_any_element(),
            _ => ui::sent_file(name, Icon::File).into_any_element(),
        }
    }))
}

#[derive(IntoElement)]
struct SentPicture {
    id: AttachmentId,
    name: gpui::SharedString,
    pictures: Entity<SentPictures>,
    drawn: bool,
}

impl RenderOnce for SentPicture {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (id, pictures) = (self.id, &self.pictures);
        if self.drawn {
            window.use_keyed_state(("sent-picture", id as usize), cx, |_, cx| {
                Hold::new(id, pictures, cx)
            });
        }
        match pictures.read(cx).get(id) {
            (picture, Some(size)) => ui::sent_picture(self.name, picture, size),
            (_, None) => ui::sent_file(self.name, Icon::Image),
        }
        .debug_selector(move || format!("sent-picture-{id}"))
    }
}

#[cfg(test)]
impl SentPictures {
    pub(crate) fn shown(&self, id: AttachmentId) -> Option<Arc<RenderImage>> {
        self.get(id).0
    }

    pub(crate) fn kept(&self) -> usize {
        self.list.len()
    }
}
