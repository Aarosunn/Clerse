use std::path::PathBuf;
use std::time::Duration;

use clerse_theme::components::{BlockSpan, Blocks, DrawnTexts, Markdown, NewParts, Place};
use gpui::Task;

use super::heights::OVERDRAW;
use super::in_sight::redraw_when_out;
use super::list::redraw_after_jump;
use super::page_rows::PageRows;
use super::*;
use crate::markdown::{Block, texts};
use crate::viewer::on_disk::{self, Page};

const LOOK_EVERY: Duration = Duration::from_millis(900);

pub(super) struct LiveFile {
    path: PathBuf,
    page: Option<Page>,
    next: Option<Page>,
    last_read: Option<Blocks>,
    new: NewParts,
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
            next: None,
            last_read: None,
            new: NewParts::default(),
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

    fn newest(&mut self) -> Option<&mut Page> {
        self.next.as_mut().or(self.page.as_mut())
    }

    fn differs(&mut self, page: Page) -> bool {
        if let Some(newest) = self.newest()
            && newest.shows == page.shows
        {
            newest.stamp_if_read = page.stamp_if_read;
            return false;
        }
        self.next = Some(page);
        true
    }

    fn turn_to(&mut self, page: Page) {
        let was = self.blocks().cloned().unwrap_or_default();
        self.page = Some(page);
        let now = self.blocks().cloned();
        self.rows
            .follow(&was, now.as_ref().unwrap_or(&Blocks::default()));
        let Some(now) = now else { return };
        if let Some(last_read) = self.last_read.replace(now.clone()) {
            self.new = self.new.after(&last_read, &now);
        }
    }
}

#[derive(Default)]
struct TextsOfSpan {
    drawn: DrawnTexts,
    first: usize,
}

impl TextsOfSpan {
    fn middle_of_line(&self, Place { text, at }: Place) -> Option<Pixels> {
        let text = text.checked_sub(self.first)?;
        self.drawn.middle_of_line(Place { text, at })
    }
}

fn texts_in<'a>(blocks: impl Iterator<Item = &'a Block>) -> usize {
    blocks.map(|b| texts(std::slice::from_ref(b)).len()).sum()
}

fn block_of_text(blocks: &Blocks, text: usize) -> usize {
    let mut before = 0;
    let ends_before = |b: &&Block| {
        before += texts_in(std::iter::once(*b));
        before <= text
    };
    blocks.iter().take_while(ends_before).count()
}

fn padded(words: Markdown) -> gpui::Div {
    let (x, y) = ui::NOTE_PAD;
    div().px(u(x)).py(u(y)).child(words)
}

struct Watch {
    _looks: Task<()>,
}

impl Watch {
    fn new(card: gpui::WeakEntity<ThreadWindow>, cx: &mut Context<Self>) -> Self {
        let _looks = cx.spawn(async move |_, cx| {
            while card.update(cx, ThreadWindow::look_at_file).is_ok() {
                cx.background_executor().timer(LOOK_EVERY).await;
            }
        });
        Watch { _looks }
    }
}

impl ThreadWindow {
    fn look_at_file(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.file.as_mut().filter(|f| f.looking.is_none()) else {
            return;
        };
        let seen = f.newest().and_then(|page| page.stamp_if_read);
        let path = f.path.clone();
        let look =
            (cx.background_executor()).spawn(async move { on_disk::page_if_changed(&path, seen) });
        f.looking = Some(cx.spawn(async move |t, cx| {
            let page = look.await;
            t.update(cx, |t, cx| {
                let Some(f) = &mut t.file else { return };
                if let Some(done) = f.looking.take() {
                    done.detach();
                }
                if page.is_some_and(|page| f.differs(page)) {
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
        let Some(f) = &self.file else { return };
        if !self.behind_hub {
            let key = SharedString::from(format!("live-file {}", f.path.display()));
            let card = cx.weak_entity();
            window.use_keyed_state(key, cx, |_, cx| Watch::new(card, cx));
        }
        self.settle_heights();
        if let Some(next) = self.file.as_mut().and_then(|f| f.next.take()) {
            self.turn_page(next, window, cx);
        }
        self.lay_page(window);
    }

    fn settle_heights(&mut self) {
        let width = self.body_width() - 2. * ui::NOTE_PAD.0;
        let Some(f) = &mut self.file else { return };
        f.harvest();
        let moved = std::mem::take(&mut f.taller_above) * self.laid_out_zoom;
        f.rows.wrap_at(width);
        if moved != 0. && f.blocks().is_some() && !self.follow_tail {
            let mut offset = self.scroll.offset();
            offset.y -= px(moved);
            self.scroll.set_offset(offset);
        }
    }

    fn turn_page(&mut self, next: Page, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.file.as_ref().and_then(|f| f.blocks().cloned());
        let was = was.filter(|_| self.is_scrolled() && next.shows.is_ok());
        let seen = was.map(|was| {
            let texts = self.texts_near(self.top_of_view(), &was, window, cx);
            (was, texts)
        });
        let Some(f) = &mut self.file else { return };
        f.turn_to(next);
        redraw_when_out(&f.new, cx);
        let Some((was, texts)) = seen else { return };
        let Some(now) = f.blocks().cloned() else {
            return;
        };
        let Some(line) = self.line_that_stays(&was, &now, |p| texts.middle_of_line(p)) else {
            return;
        };
        let block = block_of_text(&now, line.place.text);
        let texts = self.texts_near(self.top_of(block), &now, window, cx);
        let Some(middle) = texts.middle_of_line(line.place) else {
            return;
        };
        let top = self.top_of(block);
        loop {
            let lower = (self.top_of(block) - top) as f32 * self.laid_out_zoom;
            self.scroll_back_to(&line, middle + px(lower));
            if self.is_laid_near(self.top_of_view()) {
                return;
            }
            self.texts_near(self.top_of_view(), &now, window, cx);
        }
    }

    fn top_of(&self, block: usize) -> f64 {
        self.file.as_ref().map_or(0., |f| f.rows.top(block))
    }

    fn top_of_view(&self) -> f64 {
        f64::from(-f32::from(self.scroll.offset().y) / self.laid_out_zoom - ui::NOTE_PAD.1)
    }

    fn is_laid_near(&self, top: f64) -> bool {
        let near = self.near(top);
        (self.file.as_ref()).is_none_or(|f| f.rows.are_laid(&f.rows.span(near).shown))
    }

    fn texts_near(
        &mut self,
        top: f64,
        blocks: &Blocks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TextsOfSpan {
        let mut texts = TextsOfSpan::default();
        let Some(f) = &self.file else { return texts };
        let span = BlockSpan {
            beside: 0..0,
            ..f.rows.span(self.near(top))
        };
        texts.first = texts_in(blocks.iter().take(span.shown.start));
        let words = self.file_words(f, blocks, &span).texts(&texts.drawn);
        self.laid_out(padded(words), |_| (), window, cx);
        if let Some(f) = &mut self.file {
            f.span = Some(span);
            f.harvest();
        }
        texts
    }

    fn near(&self, top: f64) -> std::ops::Range<f64> {
        let laid_out = f32::from(self.scroll.bounds().size.height);
        let view = if laid_out > 0. {
            laid_out
        } else {
            self.window_h
        };
        let k = self.laid_out_zoom;
        let (view, margin) = (f64::from(view / k), f64::from(view / k * OVERDRAW));
        top - margin..top + view + margin
    }

    fn lay_page(&mut self, window: &Window) {
        let near = self.near(self.top_of_view());
        let Some(f) = &mut self.file else { return };
        if f.blocks().is_none() {
            f.span = None;
            return;
        }
        let mut span = f.rows.span(near);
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

    fn file_words(&self, f: &LiveFile, blocks: &Blocks, span: &BlockSpan) -> Markdown {
        let k = self.laid_out_zoom;
        let span = BlockSpan {
            above: span.above * f64::from(k),
            below: span.below * f64::from(k),
            ..span.clone()
        };
        let found = f.found.clone();
        ui::note_words(blocks)
            .new_parts(&f.new)
            .span(Some(span))
            .on_block_height(Rc::new(move |i, h| {
                found.borrow_mut().push((i, f32::from(h) / k));
            }))
    }

    fn file_page(&self, f: &LiveFile, blocks: &Blocks) -> AnyElement {
        let words = (f.span.as_ref()).map(|span| {
            let words = self.file_words(f, blocks, span);
            padded(words.kept(self.body_width(), false))
        });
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
                    .children(words),
            )
            .child(redraw_after_jump(scroll, planned, margin, f.jumped.clone()))
            .into_any_element()
    }
}
