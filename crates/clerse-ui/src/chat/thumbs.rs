//! The thumbnails of the composer's picture chips (artifact `.cchip.img`). The bytes live in the
//! model's attachment; here is only the small picture the chip draws. It is made once, off the UI
//! thread, when the chip appears, and freed (memory and GPU) when the chip goes.

use std::sync::Arc;

use clerse_protocol::{AttachmentInput, AttachmentKind};
use clerse_theme::components::{ChipMark, FileChip};
use gpui::{Context, RenderImage, Task};

use super::attach;
use crate::app::workbench::{Source, Workbench};

pub(crate) struct Thumb {
    name: String,
    size: usize,
    /// `None` until it is made, and for a picture that cannot be read.
    pub(crate) picture: Option<Arc<RenderImage>>,
    /// Makes it; dropped with the chip, which cancels it.
    _making: Task<()>,
}

impl Thumb {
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
        for a in list.iter().filter(|a| a.kind == AttachmentKind::Image) {
            if !self.thumbs.iter().any(|t| t.is_of(a)) {
                self.thumbs.push(make(a, cx));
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

fn make(a: &AttachmentInput, cx: &mut Context<Workbench>) -> Thumb {
    let (name, size) = attach::key(a);
    let (name, data) = (name.to_string(), a.data.clone());
    let own = name.clone();
    let making = cx.spawn(async move |this, cx| {
        let picture = cx
            .background_executor()
            .spawn(async move { attach::thumbnail(&data) })
            .await;
        this.update(cx, |t, cx| {
            let thumb = (t.thumbs.iter_mut()).find(|t| (&t.name, t.size) == (&own, size));
            if let Some(thumb) = thumb {
                thumb.picture = picture.map(Arc::new);
                t.sync(cx);
                cx.notify();
            }
        })
        .ok();
    });
    Thumb {
        name,
        size,
        picture: None,
        _making: making,
    }
}
