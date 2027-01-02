use std::rc::Weak;
use std::time::Duration;

use clerse_theme::components::{BlockSeen, BlockSpan, Blocks, NewParts};
use gpui::Task;

use super::heights::OVERDRAW;
use super::in_sight::redraw_when_out;
use super::list::redraw_after_jump;
use super::note::Opening;
use super::page_rows::PageRows;
use super::*;
use crate::markdown::Parsed;
use crate::state::files::Typed;
use crate::state::unsent::TypedInFile;
use crate::state::{FileAt, far_files};
use crate::viewer::docked::Shows;
use crate::viewer::on_disk::{self, Page, Saved, Stamp};
use crate::viewer::{far, view_of_win};

const LOOK_EVERY: Duration = Duration::from_millis(900);

#[derive(PartialEq)]
enum Save {
    Done,
    Waits,
    Failed(String),
}

impl Save {
    fn of(typed: Option<&Typed>) -> Save {
        match typed.map(|t| &t.not_saved) {
            None => Save::Done,
            Some(None) => Save::Waits,
            Some(Some(why)) => Save::Failed(why.clone()),
        }
    }
}

pub(super) struct LiveFile {
    path: FileAt,
    seen: Option<Stamp>,
    not_live: Option<String>,
    save: Save,
    pub(super) opens_with: Option<Opening>,
    on_disk: Shows,
    drawn: Weak<()>,
    shown_before_it_was_gone: Option<(Blocks, NewParts)>,
    looking: Option<Task<()>>,
    laid: Blocks,
    rows: PageRows,
    found: Rc<RefCell<Vec<(usize, f32)>>>,
    span: Option<BlockSpan>,
    taller_above: f32,
    jumped: Rc<Cell<Option<(Pixels, Pixels)>>>,
}

impl LiveFile {
    fn new(path: FileAt) -> Self {
        LiveFile {
            path,
            seen: None,
            not_live: None,
            save: Save::Done,
            opens_with: None,
            on_disk: Shows::default(),
            drawn: Weak::new(),
            shown_before_it_was_gone: None,
            looking: None,
            laid: Blocks::default(),
            rows: PageRows::default(),
            found: Default::default(),
            span: None,
            taller_above: 0.,
            jumped: Default::default(),
        }
    }

    fn harvest(&mut self) {
        let first = self.span.as_ref().map_or(0, |s| s.shown.start);
        for (i, height) in self.found.borrow_mut().drain(..) {
            let by = self.rows.laid(i, height);
            self.taller_above += if i < first { by } else { 0. };
        }
    }

    fn lay(&mut self, blocks: &Blocks, width: f32) {
        self.harvest();
        self.rows.wrap_at(width);
        if !self.laid.same(blocks) {
            self.rows.follow(&self.laid, blocks);
            self.laid = blocks.clone();
        }
    }

    fn says(&self) -> Option<String> {
        match (&self.save, &self.not_live) {
            (Save::Failed(why), _) => Some(format!("Not saved: {why}")),
            (_, Some(why)) => Some(format!("Not live: {why}")),
            (_, None) => None,
        }
    }

    pub(super) fn span_at(&self, k: f32) -> Option<BlockSpan> {
        let span = self.span.clone()?;
        Some(BlockSpan {
            above: span.above * f64::from(k),
            below: span.below * f64::from(k),
            ..span
        })
    }

    pub(super) fn heights_at(&self, k: f32) -> BlockSeen {
        let found = self.found.clone();
        Rc::new(move |i, h| found.borrow_mut().push((i, f32::from(h) / k)))
    }

    pub(super) fn redraw_after_jump(&self, scroll: &ScrollHandle) -> AnyElement {
        let margin = scroll.bounds().size.height * OVERDRAW;
        redraw_after_jump(
            scroll.clone(),
            scroll.offset().y,
            margin,
            self.jumped.clone(),
        )
    }
}

struct Watch {
    drawn: Rc<()>,
    _looks: Task<()>,
}

impl Watch {
    fn new(card: gpui::WeakEntity<ThreadWindow>, every: Duration, cx: &mut Context<Self>) -> Self {
        let _looks = cx.spawn(async move |_, cx| {
            while card.update(cx, ThreadWindow::look_at_file).is_ok() {
                cx.background_executor().timer(every).await;
            }
        });
        let drawn = Rc::new(());
        Watch { drawn, _looks }
    }
}

impl ThreadWindow {
    fn may_show_newer_file(&self, cx: &App) -> bool {
        self.file.as_ref().is_some_and(|f| f.save == Save::Done) && !self.has_unsaved_text(cx)
    }

    fn has_unsaved_text(&self, cx: &App) -> bool {
        let opens_with = self.file.as_ref().and_then(|f| f.opens_with.as_ref());
        self.note.as_ref().is_some_and(|s| s.is_unsaved(cx))
            || opens_with.is_some_and(Opening::is_unsaved)
    }

    fn look_at_file(&mut self, cx: &mut Context<Self>) {
        if !self.may_show_newer_file(cx) {
            return;
        }
        let Some(f) = self.file.as_mut().filter(|f| f.looking.is_none()) else {
            return;
        };
        let (path, seen) = (f.path.clone(), f.seen.clone());
        let line = self.far_line.clone();
        let look = (cx.background_executor()).spawn(async move {
            match path {
                FileAt::Here(path) => on_disk::page_if_changed(&path, seen),
                FileAt::Far(file) => far::page_if_changed(&line, &file, seen).await,
            }
        });
        f.looking = Some(cx.spawn(async move |t, cx| {
            let page = look.await;
            t.update(cx, |t, cx| {
                let Some(f) = &mut t.file else { return };
                if let Some(done) = f.looking.take() {
                    done.detach();
                }
                if let Some(page) = page
                    && t.may_show_newer_file(cx)
                {
                    t.show_page(page, cx);
                }
                t.tell_what_it_shows();
            })
            .ok();
        }));
    }

    fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        let Some(f) = &mut self.file else { return };
        f.seen = page.stamp_if_read;
        let why = page.shows.as_ref().err().cloned();
        let mut changed = f.not_live != why;
        f.not_live = why;
        match page.shows {
            Ok(page) => {
                let is_known = self.note.as_ref().is_some_and(|s| s.says(&page.source, cx));
                changed |= !is_known;
                self.take_page(page, cx);
            }
            Err(_) => {
                f.opens_with = None;
                if let Some(gone) = self.note.take_if(|s| s.page().is_some()) {
                    f.shown_before_it_was_gone = Some(gone.blocks_and_new());
                    changed = true;
                }
                if self.note.is_none() {
                    f.on_disk = Shows::WhatItHeld;
                }
            }
        }
        if changed {
            self.follow_tail = false;
            cx.notify();
        }
    }

    fn take_page(&mut self, page: Parsed, cx: &mut Context<Self>) {
        let top = self.scroll.bounds().top();
        if let Some(f) = &mut self.file {
            f.on_disk = Shows::file(&page.source);
        }
        self.tell_what_it_shows();
        match (&mut self.note, &mut self.file) {
            (Some(s), _) => {
                if !s.says(&page.source, cx) {
                    self.follow_tail = false;
                }
                s.follow_file(page, top, cx);
            }
            (None, Some(f)) => {
                let new = match &f.shown_before_it_was_gone {
                    Some((was, new)) => new.after(was, &page.blocks),
                    None => NewParts::default(),
                };
                redraw_when_out(&new, cx);
                f.opens_with = Some(Opening::of_file(page, new));
            }
            (None, None) => {}
        }
    }

    fn tell_what_it_shows(&self) {
        if let (Some(f), Some(view)) = (&self.file, view_of_win(self.win.id)) {
            (self.drawn_files).show(view, f.drawn.clone(), f.on_disk.clone());
        }
    }

    fn saved_as(&mut self, sent: &TypedInFile, stamp: Stamp) -> bool {
        let Some(f) = self.file.as_mut().filter(|f| f.path == sent.path) else {
            return false;
        };
        f.looking = None;
        f.seen = Some(stamp);
        f.not_live = None;
        true
    }

    pub(crate) fn file_has(&mut self, sent: &TypedInFile, saved: Saved, cx: &mut Context<Self>) {
        if !self.saved_as(sent, saved.stamp) {
            return;
        }
        match self.note.as_mut().filter(|s| !s.says(&sent.text, cx)) {
            Some(s) => s.agrees_on(&sent.text),
            None => self.take_page(saved.text, cx),
        }
        cx.notify();
    }

    pub(crate) fn file_is(&mut self, sent: &TypedInFile, saved: Saved, cx: &mut Context<Self>) {
        if self.saved_as(sent, saved.stamp) {
            self.take_page(saved.text, cx);
            cx.notify();
        }
    }

    pub(crate) fn follow_typed(&mut self, typed: Option<&Typed>, cx: &mut Context<Self>) {
        self.hold_file();
        let Some(f) = &mut self.file else { return };
        let typed = typed.filter(|t| t.file.path == f.path);
        let save = Save::of(typed);
        if f.save != save {
            f.save = save;
            cx.notify();
        }
        let Some(TypedInFile { base, text, .. }) = typed.map(|t| &t.file) else {
            return;
        };
        if self.has_unsaved_text(cx) {
            return;
        }
        match (&mut self.note, &mut self.file) {
            (Some(s), _) => s.type_again(base, text, cx),
            (None, Some(f)) => f.opens_with = Some(Opening::of_typed(base, text)),
            (None, None) => {}
        }
    }

    fn hold_file(&mut self) {
        if self.file.as_ref().map(|f| &f.path) != self.win.live_file.as_ref() {
            self.file = self.win.live_file.clone().map(LiveFile::new);
            self.note = None;
        }
    }

    pub(super) fn follow_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hold_file();
        let Some(f) = &mut self.file else { return };
        if !self.behind_hub {
            let key = SharedString::from(format!("live-file {}", f.path.display()));
            let card = cx.weak_entity();
            let every = match f.path {
                FileAt::Here(_) => LOOK_EVERY,
                FileAt::Far(_) => far_files::LOOK_EVERY,
            };
            let watch = window.use_keyed_state(key, cx, |_, cx| Watch::new(card, every, cx));
            f.drawn = Rc::downgrade(&watch.read(cx).drawn);
        }
        self.lay_page(window);
    }

    pub(super) fn settle_heights(&mut self) {
        let (k, width) = (self.laid_out_zoom, self.page_width());
        let page = self.note.as_ref().and_then(note::NoteSlot::page);
        let (Some(f), Some(blocks)) = (&mut self.file, page) else {
            return;
        };
        f.lay(blocks, width);
        let moved = std::mem::take(&mut f.taller_above) * k;
        if moved != 0. && !self.follow_tail {
            let mut offset = self.scroll.offset();
            offset.y -= px(moved);
            self.scroll.set_offset(offset);
        }
    }

    pub(super) fn top_of(&self, block: usize) -> f64 {
        self.file.as_ref().map_or(0., |f| f.rows.top(block))
    }

    pub(super) fn top_of_view(&self) -> f64 {
        f64::from(-f32::from(self.scroll.offset().y) / self.laid_out_zoom - ui::NOTE_PAD.1)
    }

    fn span_near(&self, top: f64) -> Option<BlockSpan> {
        let laid_out = f32::from(self.scroll.bounds().size.height);
        let view = if laid_out > 0. {
            laid_out
        } else {
            self.window_h
        };
        let k = self.laid_out_zoom;
        let (view, margin) = (f64::from(view / k), f64::from(view / k * OVERDRAW));
        let f = self.file.as_ref()?;
        Some(f.rows.span(top - margin..top + view + margin))
    }

    pub(super) fn show_only_near(&mut self, top: f64) {
        let span = self.span_near(top);
        if let Some(f) = &mut self.file {
            f.span = span.map(|span| BlockSpan {
                beside: 0..0,
                ..span
            });
        }
    }

    pub(super) fn shows_a_guess(&self) -> bool {
        let Some(f) = &self.file else { return false };
        (f.span.as_ref()).is_some_and(|span| !f.rows.are_laid(&span.shown))
    }

    pub(super) fn take_heights(&mut self) {
        if let Some(f) = &mut self.file {
            f.harvest();
        }
    }

    fn page_width(&self) -> f32 {
        self.body_width() - 2. * ui::NOTE_PAD.0
    }

    fn lay_page(&mut self, window: &Window) {
        if self.note.as_ref().and_then(note::NoteSlot::page).is_none() {
            return;
        }
        self.settle_heights();
        let Some(mut span) = self.span_near(self.top_of_view()) else {
            return;
        };
        if !self.zoom_rests {
            span.beside = 0..0;
        }
        if !span.beside.is_empty() {
            window.request_animation_frame();
        }
        if let Some(f) = &mut self.file {
            f.span = Some(span);
        }
    }

    #[cfg(test)]
    pub(crate) fn blocks_built(&self) -> usize {
        self.file.as_ref().map_or(0, |f| f.found.borrow().len())
    }

    pub(super) fn card_body(&self) -> AnyElement {
        let body = match (&self.file, &self.note) {
            (Some(_), Some(_)) => self.note_body(),
            _ => self.stored_body(),
        };
        match self.file.as_ref().and_then(LiveFile::says) {
            Some(why) => (div().size_full().flex().flex_col())
                .child(ui::diff_banner(&why, false))
                .child(div().flex_1().min_h_0().child(body))
                .into_any_element(),
            None => body,
        }
    }
}
