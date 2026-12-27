use std::path::PathBuf;
use std::rc::Weak;
use std::time::Duration;

use clerse_theme::components::{BlockSpan, Blocks};
use gpui::Task;

use super::heights::OVERDRAW;
use super::list::redraw_after_jump;
use super::page_rows::PageRows;
use super::*;
use crate::viewer::docked::{Shows, shown_by};
use crate::viewer::on_disk::{self, Page};
use crate::viewer::view_of_win;

const LOOK_EVERY: Duration = Duration::from_millis(900);

pub(super) struct LiveFile {
    path: PathBuf,
    page: Option<Page>,
    text: Shows,
    drawn: Weak<()>,
    looking: Option<Task<()>>,
    rows: PageRows,
    found: Rc<RefCell<Vec<(usize, f32)>>>,
    span: Option<BlockSpan>,
    taller_above: f32,
    jumped: Rc<Cell<Option<(Pixels, Pixels)>>>,
}

impl LiveFile {
    fn new(path: PathBuf) -> Self {
        LiveFile {
            path,
            page: None,
            text: Shows::default(),
            drawn: Weak::new(),
            looking: None,
            rows: PageRows::default(),
            found: Default::default(),
            span: None,
            taller_above: 0.,
            jumped: Default::default(),
        }
    }

    fn blocks(&self) -> Option<&Blocks> {
        self.page.as_ref()?.shows.as_ref().ok()
    }

    fn harvest(&mut self) {
        let first = self.span.as_ref().map_or(0, |s| s.shown.start);
        for (i, height) in self.found.borrow_mut().drain(..) {
            let by = self.rows.laid(i, height);
            self.taller_above += if i < first { by } else { 0. };
        }
    }

    fn show(&mut self, page: Page) -> bool {
        if (self.page.as_ref()).is_some_and(|was| was.shows == page.shows) {
            self.page = Some(page);
            return false;
        }
        self.harvest();
        let was = self.blocks().cloned().unwrap_or_default();
        self.page = Some(page);
        let now = self.blocks().cloned().unwrap_or_default();
        self.rows.follow(&was, &now);
        true
    }
}

struct Watch {
    drawn: Rc<()>,
    _looks: Task<()>,
}

impl Watch {
    fn new(card: gpui::WeakEntity<ThreadWindow>, cx: &mut Context<Self>) -> Self {
        let _looks = cx.spawn(async move |_, cx| {
            while card.update(cx, ThreadWindow::look_at_file).is_ok() {
                cx.background_executor().timer(LOOK_EVERY).await;
            }
        });
        let drawn = Rc::new(());
        Watch { drawn, _looks }
    }
}

impl ThreadWindow {
    fn look_at_file(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.file.as_mut().filter(|f| f.looking.is_none()) else {
            return;
        };
        let (path, seen) = (
            f.path.clone(),
            f.page.as_ref().and_then(|p| p.stamp_if_read),
        );
        let look = cx.background_executor().spawn(async move {
            let found = on_disk::text_if_changed(&path, seen)?;
            Some((shown_by(&found), Page::from(found)))
        });
        f.looking = Some(cx.spawn(async move |t, cx| {
            let new = look.await;
            t.update(cx, |t, cx| {
                let Some(f) = &mut t.file else { return };
                if let Some(done) = f.looking.take() {
                    done.detach();
                }
                let is_new = new.is_some_and(|(text, page)| {
                    f.text = text;
                    f.show(page)
                });
                if let Some(view) = view_of_win(t.win.id) {
                    (t.drawn_files).show(view, f.drawn.clone(), f.text.clone());
                }
                if is_new {
                    t.follow_tail = false;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    pub(super) fn follow_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file.as_ref().map(|f| &f.path) != self.win.live_file.as_ref() {
            self.file = self.win.live_file.clone().map(LiveFile::new);
        }
        let Some(f) = &mut self.file else { return };
        if !self.behind_hub {
            let key = SharedString::from(format!("live-file {}", f.path.display()));
            let card = cx.weak_entity();
            let watch = window.use_keyed_state(key, cx, |_, cx| Watch::new(card, cx));
            f.drawn = Rc::downgrade(&watch.read(cx).drawn);
        }
        self.lay_page(window);
    }

    fn lay_page(&mut self, window: &Window) {
        let (k, (pad_x, pad_y)) = (self.laid_out_zoom, ui::NOTE_PAD);
        let width = self.body_width() - 2. * pad_x;
        let Some(f) = &mut self.file else { return };
        f.harvest();
        let moved = std::mem::take(&mut f.taller_above) * k;
        f.rows.wrap_at(width);
        if f.blocks().is_none() {
            f.span = None;
            return;
        }
        let mut offset = self.scroll.offset();
        if moved != 0. && !self.follow_tail {
            offset.y -= px(moved);
            self.scroll.set_offset(offset);
        }
        let laid_out = f32::from(self.scroll.bounds().size.height);
        let view = if laid_out > 0. {
            laid_out
        } else {
            self.window_h
        };
        let top = f64::from(-f32::from(offset.y) / k - pad_y);
        let (view, margin) = (f64::from(view / k), f64::from(view / k * OVERDRAW));
        let mut span = f.rows.span(top - margin..top + view + margin);
        if !self.zoom_rests {
            span.beside = 0..0;
        }
        if !span.beside.is_empty() {
            window.request_animation_frame();
        }
        f.span = Some(span);
    }

    #[cfg(test)]
    pub(crate) fn blocks_built(&self) -> usize {
        self.file.as_ref().map_or(0, |f| f.found.borrow().len())
    }

    pub(super) fn card_body(&self) -> AnyElement {
        let Some((f, page)) = (self.file.as_ref()).and_then(|f| Some((f, f.page.as_ref()?))) else {
            return self.stored_body();
        };
        match &page.shows {
            Ok(blocks) => self.file_page(f, blocks),
            Err(why) => (div().size_full().flex().flex_col())
                .child(ui::diff_banner(&format!("Not live: {why}"), false))
                .child(div().flex_1().min_h_0().child(self.stored_body()))
                .into_any_element(),
        }
    }

    fn file_page(&self, f: &LiveFile, blocks: &Blocks) -> AnyElement {
        let (k, (pad_x, pad_y)) = (self.laid_out_zoom, ui::NOTE_PAD);
        let px_of = |s: &BlockSpan| BlockSpan {
            above: s.above * f64::from(k),
            below: s.below * f64::from(k),
            ..s.clone()
        };
        let found = f.found.clone();
        let words = ui::note_words(blocks)
            .kept(self.body_width(), false)
            .span(f.span.as_ref().map(px_of))
            .on_block_height(Rc::new(move |i, h| {
                found.borrow_mut().push((i, f32::from(h) / k));
            }));
        let margin = self.scroll.bounds().size.height * OVERDRAW;
        let (scroll, planned) = (self.scroll.clone(), self.scroll.offset().y);
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id(("scroll", self.win.id as usize))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().px(u(pad_x)).py(u(pad_y)).child(words)),
            )
            .child(redraw_after_jump(scroll, planned, margin, f.jumped.clone()))
            .into_any_element()
    }
}
