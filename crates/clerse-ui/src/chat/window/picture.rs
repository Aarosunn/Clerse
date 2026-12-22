//! The picture of an image View. gpui decodes it when it is first drawn and keeps that, in memory
//! and on the GPU, for as long as the app runs: some 15 MB each for a screenshot. So the windows
//! that have drawn it hold it here, all that have the same bytes the same one, and it is freed when
//! none does any more.

use std::{collections::HashMap, sync::Arc, time::Duration};

use gpui::{App, AppContext, Context, Entity, Global, Image, WeakEntity};

use super::ThreadWindow;
use super::card::image_format;
use crate::canvas::scene::Body;

/// So long a picture stays that no window holds: a View that is minimised and restored, or goes on
/// in another window, has it at once instead of decoding it again.
const STAYS: Duration = Duration::from_secs(5);

/// What a window with an image View has drawn.
pub(super) struct Shown {
    /// The View's bytes, to tell whether it still shows the same.
    bytes: Arc<[u8]>,
    /// `None`: of a type gpui cannot draw.
    picture: Option<(Arc<Image>, Entity<Held>)>,
}

/// Alive while a window holds the picture.
struct Held(Arc<Image>);

/// The pictures that windows hold, by gpui's id for their bytes.
#[derive(Default)]
struct Pictures(HashMap<u64, WeakEntity<Held>>);

impl Global for Pictures {}

fn hold(image: Image, cx: &mut App) -> (Arc<Image>, Entity<Held>) {
    let id = image.id();
    let held = cx.default_global::<Pictures>().0.get(&id);
    if let Some(held) = held.and_then(WeakEntity::upgrade) {
        return (held.read(cx).0.clone(), held);
    }
    let image = Arc::new(image);
    let held = cx.new(|cx: &mut Context<Held>| {
        cx.on_release(|held, cx| let_go(held.0.clone(), cx))
            .detach();
        Held(image.clone())
    });
    (cx.default_global::<Pictures>().0).insert(id, held.downgrade());
    (image, held)
}

fn let_go(image: Arc<Image>, cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(STAYS).await;
        cx.update(|cx| {
            let held = &mut cx.default_global::<Pictures>().0;
            let again = held.get(&image.id()).and_then(WeakEntity::upgrade);
            if again.is_none() {
                held.remove(&image.id());
                image.free(cx);
            }
        })
        .ok();
    })
    .detach();
}

impl ThreadWindow {
    /// Called by each draw: has the picture of the image View it shows, and no other.
    pub(super) fn hold_picture(&mut self, cx: &mut App) {
        let Body::Image {
            media_type, bytes, ..
        } = &self.win.body
        else {
            self.picture = None;
            return;
        };
        let same = |s: &Shown| Arc::ptr_eq(&s.bytes, &bytes.0);
        if self.picture.as_ref().is_some_and(same) {
            return;
        }
        let image = image_format(media_type).map(|f| Image::from_bytes(f, bytes.0.to_vec()));
        self.picture = Some(Shown {
            bytes: bytes.0.clone(),
            picture: image.map(|i| hold(i, cx)),
        });
    }

    /// The picture to draw; `None` for a type gpui cannot.
    pub(super) fn picture(&self) -> Option<Arc<Image>> {
        let shown = self.picture.as_ref()?.picture.as_ref()?;
        Some(shown.0.clone())
    }
}
