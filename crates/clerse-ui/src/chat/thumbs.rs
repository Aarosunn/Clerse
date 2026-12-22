//! The thumbnails of the composer's picture chips (artifact `.cchip.img`). The bytes live in the
//! model's attachment; here is only the small picture the chip draws. It is made once, off the UI
//! thread, when the chip appears ([`AT_ONCE`] of them at a time), and freed (memory and GPU) when
//! the chip goes.

use std::sync::Arc;

use clerse_protocol::{AttachmentInput, AttachmentKind};
use clerse_theme::components::{ChipMark, FileChip};
use gpui::{Context, RenderImage, Task};

use super::attach;
use crate::app::workbench::{Source, Workbench};

/// Pictures decoded at the same time: a big photo takes a core and some 100 MB while it is.
pub(crate) const AT_ONCE: usize = 2;

pub(crate) struct Thumb {
    name: String,
    size: usize,
    /// `None` until it is made, and for a picture that cannot be read.
    pub(crate) picture: Option<Arc<RenderImage>>,
    /// It has been tried.
    made: bool,
    /// Makes it, once its turn has come; dropped with the chip, which cancels it.
    pub(crate) making: Option<Task<()>>,
}

impl Thumb {
    fn waiting(a: &AttachmentInput) -> Self {
        let (name, size) = attach::key(a);
        Thumb {
            name: name.to_string(),
            size,
            picture: None,
            made: false,
            making: None,
        }
    }

    fn is_of(&self, a: &AttachmentInput) -> bool {
        a.kind == AttachmentKind::Image && attach::key(a) == (self.name.as_str(), self.size)
    }
}

impl Workbench {
    /// The chips follow the model's attachments: a new picture's thumbnail is started, a removed
    /// (or sent) one's is freed. A fixture's chips are its own.
    pub(crate) fn sync_chips(&mut self, cx: &mut Context<Self>) {
        let Source::Live(l) = &self.source else {
            return;
        };
        let list = &l.model.attachments;
        for gone in self
            .thumbs
            .extract_if(.., |t| !list.iter().any(|a| t.is_of(a)))
        {
            if let Some(p) = gone.picture {
                // Later: gpui only reaches a window's textures while nothing is updating it.
                cx.defer(move |cx| cx.drop_image(p, None));
            }
        }
        let mut busy = self.thumbs.iter().filter(|t| t.making.is_some()).count();
        for a in list.iter().filter(|a| a.kind == AttachmentKind::Image) {
            let i = self.thumbs.iter().position(|t| t.is_of(a));
            let i = i.unwrap_or_else(|| {
                self.thumbs.push(Thumb::waiting(a));
                self.thumbs.len() - 1
            });
            let thumb = &mut self.thumbs[i];
            if busy < AT_ONCE && !thumb.made && thumb.making.is_none() {
                thumb.making = Some(make(a, cx));
                busy += 1;
            }
        }
        let mark = |a: &AttachmentInput| match a.kind {
            AttachmentKind::Image => {
                let thumb = self.thumbs.iter().find(|t| t.is_of(a));
                ChipMark::Picture(thumb.and_then(|t| t.picture.clone()))
            }
            _ => ChipMark::File,
        };
        self.controls.chips = (list.iter())
            .map(|a| FileChip {
                name: a.name.clone().into(),
                mark: mark(a),
            })
            .collect();
    }

    /// `--fixture canvas-chips`: the composer carries a file, two pictures and one that cannot be
    /// read.
    pub fn show_chips(&mut self, cx: &mut Context<Self>) {
        let picture = |w, h| {
            let px = |x, y| image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 120]);
            let mut png = std::io::Cursor::new(vec![]);
            image::RgbImage::from_fn(w, h, px)
                .write_to(&mut png, image::ImageFormat::Png)
                .ok()?;
            let a = attach::image_input("", "image/png", png.get_ref()).ok()?;
            attach::thumbnail(&a.data).map(Arc::new)
        };
        let chip = |name: &'static str, mark| FileChip {
            name: name.into(),
            mark,
        };
        self.controls.chips = vec![
            chip("notes.md", ChipMark::File),
            chip("a.png", ChipMark::Picture(picture(640, 360))),
            chip("tall.png", ChipMark::Picture(picture(200, 900))),
            chip("broken.png", ChipMark::Picture(None)),
        ];
        self.sync(cx);
    }
}

/// Make the thumbnail of `a`; then the next picture's turn comes (`sync_chips`).
fn make(a: &AttachmentInput, cx: &mut Context<Workbench>) -> Task<()> {
    let (name, size) = attach::key(a);
    let (name, data) = (name.to_string(), a.data.clone());
    cx.spawn(async move |this, cx| {
        let picture = cx
            .background_executor()
            .spawn(async move { attach::thumbnail(&data) })
            .await;
        this.update(cx, |t, cx| {
            let thumb = (t.thumbs.iter_mut()).find(|t| (&t.name, t.size) == (&name, size));
            if let Some(thumb) = thumb {
                thumb.picture = picture.map(Arc::new);
                thumb.made = true;
                if let Some(done) = thumb.making.take() {
                    done.detach();
                }
                t.sync(cx);
                cx.notify();
            }
        })
        .ok();
    })
}
