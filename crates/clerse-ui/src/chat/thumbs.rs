use std::sync::Arc;

use clerse_protocol::{AttachmentInput, AttachmentKind};
use clerse_theme::components::{ChipMark, FileChip, TextPanel};
use gpui::{Context, Pixels, Point, RenderImage, ScrollHandle, Task, Window, px};

use super::attach;
use crate::app::workbench::{BoxAt, Source, Workbench};

pub(crate) const AT_ONCE: usize = 2;

pub(crate) struct Thumb {
    name: String,
    size: usize,
    pub(crate) picture: Option<Arc<RenderImage>>,
    made: bool,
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

pub(crate) struct OpenText {
    at: BoxAt,
    file: AttachmentInput,
    panel: TextPanel,
    clicked: Option<Point<Pixels>>,
}

const SAME_SPOT: Pixels = px(4.);

impl OpenText {
    fn mouse_rests(&self, at: Point<Pixels>) -> bool {
        (self.clicked.map(|clicked| at - clicked))
            .is_some_and(|by| by.x.abs().max(by.y.abs()) <= SAME_SPOT)
    }
}

impl Workbench {
    pub(crate) fn open_chip(&mut self, i: usize, window: &Window, cx: &mut Context<Self>) {
        let was = self.open_text.take();
        let at = self.box_now();
        let file = (self.live_ref()).and_then(|l| l.model.attachments.get(i));
        self.open_text = (file.filter(|file| was.is_none_or(|was| was.file != **file)))
            .cloned()
            .map(|file| {
                let panel = TextPanel::new(attach::panel_text(&file.data), ScrollHandle::new());
                OpenText {
                    at,
                    file,
                    panel,
                    clicked: Some(window.mouse_position()),
                }
            });
        self.sync(cx);
    }

    pub(crate) fn mouse_leaves_chip(&mut self, to: Point<Pixels>) {
        if let Some(open) = &mut self.open_text
            && !open.mouse_rests(to)
        {
            open.clicked = None;
        }
    }

    pub(crate) fn press_chips(&mut self, window: &Window, cx: &mut Context<Self>) {
        let at = window.mouse_position();
        if (self.open_text.as_ref()).is_some_and(|open| open.mouse_rests(at)) {
            self.open_text = None;
            cx.stop_propagation();
            self.sync(cx);
        }
    }

    pub(crate) fn sync_chips(&mut self, cx: &mut Context<Self>) {
        let Source::Live(l) = &self.source else {
            return;
        };
        let list: Vec<&AttachmentInput> = (l.model.attachments.iter())
            .chain(self.drafts.values().flat_map(|d| &d.files))
            .collect();
        for gone in self
            .thumbs
            .extract_if(.., |t| !list.iter().any(|a| t.is_of(a)))
        {
            if let Some(p) = gone.picture {
                cx.defer(move |cx| cx.drop_image(p, None));
            }
        }
        let mut busy = self.thumbs.iter().filter(|t| t.making.is_some()).count();
        for a in list.into_iter().filter(|a| a.kind == AttachmentKind::Image) {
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
        let mut chips = self.chips_of(&l.model.attachments);
        let open = (self.open_text.as_ref())
            .filter(|open| open.at == self.box_now())
            .and_then(|open| {
                let mut files = l.model.attachments.iter();
                Some((files.position(|a| *a == open.file)?, open.panel.clone()))
            });
        match open {
            Some((i, panel)) => chips[i].mark = ChipMark::File { open: Some(panel) },
            None => self.open_text = None,
        }
        self.controls.chips = chips;
    }

    pub(crate) fn chips_of(&self, files: &[AttachmentInput]) -> Vec<FileChip> {
        let mark = |a: &AttachmentInput| match a.kind {
            AttachmentKind::Image => {
                let thumb = self.thumbs.iter().find(|t| t.is_of(a));
                ChipMark::Picture(thumb.and_then(|t| t.picture.clone()))
            }
            _ => ChipMark::File { open: None },
        };
        (files.iter())
            .map(|a| FileChip {
                name: a.name.clone().into(),
                mark: mark(a),
            })
            .collect()
    }

    pub fn show_chips(&mut self, cx: &mut Context<Self>) {
        let picture = |w, h| attach::thumbnail(&crate::fixtures::picture(w, h)).map(Arc::new);
        let chip = |name: &'static str, mark| FileChip {
            name: name.into(),
            mark,
        };
        self.controls.chips = vec![
            chip("notes.md", ChipMark::File { open: None }),
            chip("a.png", ChipMark::Picture(picture(640, 360))),
            chip("tall.png", ChipMark::Picture(picture(200, 900))),
            chip("broken.png", ChipMark::Picture(None)),
        ];
        self.sync(cx);
    }
}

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
