use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use clerse_protocol::{AttachmentId, AttachmentKind, AttachmentRef, Call, MachineId, ViewId};
use clerse_theme::Icon;
use clerse_theme::components::{self as ui, PanelText, TextPanel};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, EntityId, EventEmitter, RenderImage, ScrollHandle,
    Subscription, Task, WeakEntity, Window,
};

use super::attach;
use super::thumbs::AT_ONCE;
use super::window::ThreadWindow;
use crate::app::workbench::{Source, Workbench};
use crate::state::Fetched;
use crate::state::far_files::FarLine;
use crate::viewer::far::{self, PictureOf};

#[derive(Default)]
pub(crate) struct SentPictures {
    list: HashMap<AttachmentId, Sent>,
    sizes: HashMap<AttachmentId, (f32, f32)>,
}

struct Sent {
    kind: AttachmentKind,
    holds: Vec<WeakEntity<Hold>>,
    state: State,
}

enum State {
    Wanted,
    Asked,
    Here(String),
    Making(Task<()>),
    Made(Arc<RenderImage>),
    Text(PanelText),
    Gone,
    Broken,
}

impl Sent {
    fn redraw(&self, cx: &mut App) {
        for h in &self.holds {
            h.update(cx, |_, cx| cx.notify()).ok();
        }
    }
}

struct Hold;

impl Hold {
    fn new(
        (id, kind): (AttachmentId, AttachmentKind),
        pictures: &Entity<SentPictures>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (me, key) = (cx.weak_entity(), cx.entity_id());
        pictures.update(cx, |p, cx| p.hold((id, kind), me, cx));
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

    fn text(&self, id: AttachmentId) -> PanelText {
        PanelText::Says(match self.list.get(&id).map(|s| &s.state) {
            Some(State::Text(text)) => return text.clone(),
            Some(State::Gone) => "This text is no longer there".into(),
            Some(State::Broken) => "This text could not be loaded".into(),
            _ => "Loading\u{2026}".into(),
        })
    }

    fn try_again(&mut self, id: AttachmentId, cx: &mut Context<Self>) {
        if let Some(sent) = self.list.get_mut(&id)
            && matches!(sent.state, State::Broken)
        {
            sent.state = State::Wanted;
            cx.emit(Wanted);
        }
    }

    fn hold(
        &mut self,
        (id, kind): (AttachmentId, AttachmentKind),
        by: WeakEntity<Hold>,
        cx: &mut Context<Self>,
    ) {
        let sent = self.list.entry(id).or_insert_with(|| {
            cx.emit(Wanted);
            Sent {
                kind,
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
            cx.defer(move |cx| cx.drop_image(p, None));
        }
        self.make_next(cx);
    }

    fn take_wanted(&mut self) -> Vec<(AttachmentId, AttachmentKind)> {
        (self.list.iter_mut())
            .filter(|(_, s)| matches!(s.state, State::Wanted))
            .map(|(id, s)| {
                s.state = State::Asked;
                (*id, s.kind)
            })
            .collect()
    }

    fn answered(&mut self, id: AttachmentId, got: Fetched, cx: &mut Context<Self>) {
        if let Some(sent) = self.list.get_mut(&id)
            && matches!(sent.state, State::Asked)
        {
            sent.state = match got {
                Fetched::Data(data) if sent.kind == AttachmentKind::Image => State::Here(data),
                Fetched::Data(data) => State::Text(attach::panel_text(&data)),
                Fetched::Gone => State::Gone,
                Fetched::Refused => State::Broken,
                Fetched::Lost => State::Wanted,
            };
            if sent.kind != AttachmentKind::Image {
                sent.redraw(cx);
            }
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
            if let State::Making(done) = std::mem::replace(&mut sent.state, state) {
                done.detach();
            }
            sent.redraw(cx);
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
        if let Some(card) = l.model.card_picture_to_read()
            && let Some(machine) = l.model.far_machine().cloned()
        {
            Self::read_card_picture(card, machine, l.model.far_line(), cx);
        }
        let answers = std::mem::take(&mut l.model.fetched);
        let connected = l.model.connected;
        let ask = self.pictures.update(cx, |p, cx| {
            for (id, got) in answers {
                p.answered(id, got, cx);
            }
            if connected { p.take_wanted() } else { vec![] }
        });
        let machine = l.model.far_machine().cloned();
        let in_pieces = |kind| machine.is_some() && kind == AttachmentKind::Image;
        let (pictures, whole): (Vec<_>, Vec<_>) =
            ask.into_iter().partition(|(_, kind)| in_pieces(*kind));
        if !whole.is_empty() {
            let get = |(id, _)| Call::AttachmentGet { id };
            l.send_all(whole.into_iter().map(get).collect());
        }
        let line = l.model.far_line();
        for (id, _) in pictures {
            if let Some(machine) = machine.clone() {
                Self::read_sent_picture(id, machine, line.clone(), cx);
            }
        }
    }

    fn read_card_picture(
        card: (ViewId, i64),
        machine: MachineId,
        line: FarLine,
        cx: &mut Context<Self>,
    ) {
        let (of, id) = (machine.clone(), PictureOf::Card(card.0));
        let read =
            (cx.background_executor()).spawn(async move { far::picture(&line, &of, id).await });
        cx.spawn(async move |t, cx| {
            let got = read.await;
            t.update(cx, |t, cx| {
                if let Some(l) = t.live_mut() {
                    l.model.card_picture_read(&machine, card, got);
                    l.dirty = true;
                }
                t.refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    fn read_sent_picture(
        id: AttachmentId,
        machine: MachineId,
        line: FarLine,
        cx: &mut Context<Self>,
    ) {
        let of = machine.clone();
        let read = (cx.background_executor())
            .spawn(async move { far::picture(&line, &of, PictureOf::Message(id)).await });
        cx.spawn(async move |t, cx| {
            let got = read.await;
            t.update(cx, |t, cx| {
                if let Some(l) = t.live_mut() {
                    let is_of_it = l.model.far_machine() == Some(&machine);
                    let got = if is_of_it { got } else { Fetched::Lost };
                    l.model.fetched.push((id, got));
                }
                t.sync_pictures(cx);
            })
            .ok();
        })
        .detach();
    }

    pub fn show_sent_files(&mut self, cx: &mut Context<Self>) {
        let pictures = crate::fixtures::sent_pictures();
        self.pictures.update(cx, |p, cx| {
            for (id, data) in pictures {
                let sent = Sent {
                    kind: AttachmentKind::Image,
                    holds: vec![],
                    state: State::Here(data),
                };
                p.list.insert(id, sent);
            }
            p.make_next(cx);
        });
    }
}

#[derive(Default)]
pub(crate) struct SentTexts {
    open: Option<(AttachmentId, ScrollHandle)>,
    held: HashMap<AttachmentId, (Entity<Hold>, Subscription)>,
}

impl SentTexts {
    pub(super) fn click(
        &mut self,
        id: AttachmentId,
        pictures: &Entity<SentPictures>,
        cx: &mut Context<ThreadWindow>,
    ) {
        let was = self.open.take();
        if was.is_some_and(|(open, _)| open == id) {
            return;
        }
        self.open = Some((id, ScrollHandle::new()));
        self.held.entry(id).or_insert_with(|| {
            let hold = cx.new(|cx| Hold::new((id, AttachmentKind::File), pictures, cx));
            let redraws = cx.observe(&hold, |t, _, cx| {
                t.keep_place();
                cx.notify();
            });
            (hold, redraws)
        });
        pictures.update(cx, |p, cx| p.try_again(id, cx));
    }
}

pub(super) type OnSentText = Rc<dyn Fn(AttachmentId, &mut Window, &mut App)>;

pub(super) fn sent_files(
    files: &[AttachmentRef],
    pictures: Option<&Entity<SentPictures>>,
    (texts, on_text): (Option<&SentTexts>, OnSentText),
    agent: ui::AgentLook,
    drawn: bool,
    words: Option<AnyElement>,
) -> gpui::Div {
    let open = texts.and_then(|t| t.open.clone());
    let open = open.zip(pictures).map(|((id, scroll), pictures)| SentText {
        id,
        scroll,
        pictures: pictures.clone(),
        agent,
    });
    let chips = files.iter().map(|f| {
        let (id, name) = (f.id, f.name.clone().into());
        match (f.kind, pictures) {
            (AttachmentKind::Image, Some(p)) => SentPicture {
                id,
                name,
                pictures: p.clone(),
                agent,
                drawn,
            }
            .into_any_element(),
            (AttachmentKind::Image, None) => {
                ui::sent_file(name, Icon::Image, agent).into_any_element()
            }
            (_, None) => ui::sent_text(&name, agent).into_any_element(),
            (_, Some(_)) => {
                let on_text = on_text.clone();
                ui::sent_text(&name, agent)
                    .id(("sent-text", id as usize))
                    .debug_selector(move || format!("sent-text-{id}"))
                    .cursor_pointer()
                    .on_click(move |_, w, cx| on_text(id, w, cx))
                    .into_any_element()
            }
        }
    });
    let files = ui::sent_files(chips);
    match (open, words) {
        (Some(open), words) => ui::around_open_text(files, open, words),
        (None, Some(words)) => gpui::div().child(files).child(words),
        (None, None) => files.mb_0(),
    }
}

#[derive(IntoElement)]
struct SentText {
    id: AttachmentId,
    scroll: ScrollHandle,
    pictures: Entity<SentPictures>,
    agent: ui::AgentLook,
}

impl RenderOnce for SentText {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        TextPanel::new(self.pictures.read(cx).text(self.id), self.scroll).agent(self.agent)
    }
}

#[derive(IntoElement)]
struct SentPicture {
    id: AttachmentId,
    name: gpui::SharedString,
    pictures: Entity<SentPictures>,
    agent: ui::AgentLook,
    drawn: bool,
}

impl RenderOnce for SentPicture {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (id, pictures) = (self.id, &self.pictures);
        if self.drawn {
            window.use_keyed_state(("sent-picture", id as usize), cx, |_, cx| {
                Hold::new((id, AttachmentKind::Image), pictures, cx)
            });
        }
        match pictures.read(cx).get(id) {
            (picture, Some(size)) => ui::sent_picture(self.name, picture, size, self.agent),
            (_, None) => ui::sent_file(self.name, Icon::Image, self.agent),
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

#[cfg(test)]
impl ThreadWindow {
    pub(crate) fn sent_text_shown(&self, cx: &App) -> Option<PanelText> {
        let (id, _) = self.sent_texts.values().find_map(|t| t.open.as_ref())?;
        Some(self.pictures.as_ref()?.read(cx).text(*id))
    }
}
