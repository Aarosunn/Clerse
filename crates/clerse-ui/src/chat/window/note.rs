use clerse_theme::components::{self as ui, TextShown};
use std::{collections::HashMap, rc::Rc};

use gpui::{
    AnyElement, Context, Entity, IntoElement, MouseButton, Pixels, Point, Subscription, Window,
    div, point, prelude::*, px,
};

use super::in_sight::{Stays, redraw_when_out};
use super::{ThreadWindow, WinEvent};
use crate::canvas::{paint::scale_of, scene::Body};
use crate::chat::note_editor::{NoteEditor, NoteEvent, Room};
use crate::figures;
use crate::markdown::{Parse, Parsed, Place, parse_file, parse_with_checkboxes};
use crate::viewer::lines::place_after;

pub(super) struct NoteSlot {
    editor: Entity<NoteEditor>,
    agreed: String,
    shows: TextShown,
    rendered: Rendered,
    theirs: Option<Parsed>,
    hint: &'static str,
    stays: Option<Line>,
    _sub: Subscription,
}

struct Rendered {
    parse: Parse,
    page: Parsed,
    new: ui::NewParts,
    marks_before_a_click: HashMap<usize, String>,
    texts: ui::DrawnTexts,
    figures: figures::Shared,
    edition: usize,
}

impl Rendered {
    fn new(parse: Parse, page: Parsed) -> Self {
        Rendered {
            parse,
            page,
            new: ui::NewParts::default(),
            marks_before_a_click: HashMap::new(),
            texts: ui::DrawnTexts::default(),
            figures: figures::Shared::default(),
            edition: 0,
        }
    }

    fn follow(&mut self, source: &str) {
        if self.page.source != source {
            self.show(self.read(source));
        }
    }

    fn show(&mut self, page: Parsed) {
        let new = self.new.keep(&self.page.blocks, &page.blocks);
        self.show_with(page, new);
    }

    fn show_theirs(&mut self, page: Parsed) {
        let new = self.new.after(&self.page.blocks, &page.blocks);
        self.show_with(page, new);
    }

    fn show_with(&mut self, page: Parsed, new: ui::NewParts) {
        *self = Rendered {
            new,
            edition: self.edition + 1,
            ..Rendered::new(self.parse, page)
        };
    }

    fn read(&self, source: &str) -> Parsed {
        Parsed::of(source.into(), self.parse)
    }

    fn mark_after_a_click(&mut self, byte: usize) -> String {
        let mark = &self.page.source[byte..=byte];
        let opposite = if matches!(mark, "x" | "X") { " " } else { "x" };
        let before = self.marks_before_a_click.insert(byte, mark.into());
        before.unwrap_or_else(|| opposite.into())
    }

    fn place(&self, byte: usize) -> Option<Place> {
        self.page.places().place(byte)
    }

    fn middle_of_line(&self, byte: usize, card_top: Pixels) -> Option<Pixels> {
        let place = self.place(byte)?;
        let middle = self.texts.middle_of_line(place)?;
        Some(match self.texts.is_figure(place) {
            true => middle.max(card_top),
            false => middle,
        })
    }

    fn block_of(&self, place: Place) -> Option<usize> {
        let before_each = &self.page.before_each;
        before_each
            .partition_point(|before| before.texts <= place.text)
            .checked_sub(1)
    }
}

struct Line {
    byte: usize,
    under_top: Pixels,
    gives_way_to_text_above: bool,
}

pub(super) struct Opening {
    agreed: String,
    text: String,
    rendered: Rendered,
    hint: &'static str,
}

impl Opening {
    fn of_note(text: &str) -> Opening {
        Opening {
            agreed: text.into(),
            text: text.into(),
            rendered: Rendered::new(parse_with_checkboxes, Parsed::default()),
            hint: ui::NOTE_HINT,
        }
    }

    pub(super) fn of_file(page: Parsed, new: ui::NewParts) -> Opening {
        Opening {
            agreed: page.source.clone(),
            text: page.source.clone(),
            rendered: Rendered {
                new,
                ..Rendered::new(parse_file, page)
            },
            hint: "",
        }
    }

    pub(super) fn of_typed(base: &str, text: &str) -> Opening {
        Opening {
            agreed: base.into(),
            text: text.into(),
            rendered: Rendered::new(parse_file, Parsed::default()),
            hint: "",
        }
    }

    pub(super) fn is_unsaved(&self) -> bool {
        self.agreed != self.text
    }
}

impl NoteSlot {
    fn middle_of_line(&self, byte: usize, card_top: Pixels, cx: &gpui::App) -> Option<Pixels> {
        match self.shows {
            TextShown::Rendered => self.rendered.middle_of_line(byte, card_top),
            TextShown::Source => self.editor.read(cx).middle_of_line(byte),
        }
    }

    fn show(&mut self, to: TextShown, cx: &mut gpui::App) {
        self.shows = to;
        self.theirs = None;
        if to == TextShown::Rendered {
            self.rendered.follow(self.editor.read(cx).text());
        }
        self.editor.update(cx, |e, _| e.room = Room::default());
    }

    fn turn(&mut self, to: TextShown, byte: usize, card_top: Pixels, cx: &mut gpui::App) {
        let middle = self.middle_of_line(byte, card_top, cx);
        self.stays = middle.map(|y| Line {
            byte,
            under_top: y - card_top,
            gives_way_to_text_above: false,
        });
        self.show(to, cx);
    }

    pub(super) fn page(&self) -> Option<&ui::Blocks> {
        (self.shows == TextShown::Rendered).then_some(&self.rendered.page.blocks)
    }

    pub(super) fn blocks_and_new(self) -> (ui::Blocks, ui::NewParts) {
        (self.rendered.page.blocks, self.rendered.new)
    }

    pub(super) fn is_unsaved(&self, cx: &gpui::App) -> bool {
        self.editor.read(cx).text() != self.agreed
    }

    pub(super) fn says(&self, text: &str, cx: &gpui::App) -> bool {
        self.editor.read(cx).text() == text
    }

    pub(super) fn agrees_on(&mut self, base: &str) {
        self.agreed = base.into();
    }

    pub(super) fn type_again(&mut self, base: &str, text: &str, cx: &mut gpui::App) {
        self.agreed = base.into();
        self.editor.update(cx, |e, cx| e.set_text(text, cx));
    }

    pub(super) fn follow_file(&mut self, page: Parsed, card_top: Pixels, cx: &mut gpui::App) {
        let e = self.editor.read(cx);
        if e.text() != page.source {
            let was = e.caret();
            let caret = place_after(was, e.text(), &page.source);
            let middle = e.middle_of_line(was);
            if self.shows == TextShown::Source {
                self.stays = middle.map(|y| Line {
                    byte: caret,
                    under_top: y - card_top,
                    gives_way_to_text_above: false,
                });
            }
            self.editor.update(cx, |e, cx| {
                e.set_text(&page.source, cx);
                e.put_caret(caret, cx);
            });
        }
        self.agreed.clone_from(&page.source);
        let is_news = self.rendered.page.source != page.source;
        match self.shows {
            TextShown::Rendered => self.theirs = is_news.then_some(page),
            TextShown::Source if is_news => self.rendered.show(page),
            TextShown::Source => {}
        }
    }
}

impl ThreadWindow {
    pub fn note_text(&self, cx: &gpui::App) -> Option<String> {
        Some(self.note.as_ref()?.editor.read(cx).text().to_string())
    }

    pub(crate) fn note_edit(&self, cx: &gpui::App) -> Option<(String, String)> {
        let s = self.note.as_ref()?;
        Some((s.agreed.clone(), s.editor.read(cx).text().to_string()))
    }

    pub(crate) fn follow_note(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(s) = self.note.as_mut().filter(|_| self.file.is_none()) else {
            return;
        };
        let shown = s.editor.read(cx).text();
        if s.agreed == text || (shown != text && shown != s.agreed) {
            return;
        }
        if shown != text {
            self.follow_tail = false;
        }
        if shown.is_empty() {
            s.show(TextShown::Rendered, cx);
        }
        s.agreed = text.into();
        s.editor.update(cx, |e, cx| e.set_text(text, cx));
        let is_news = s.shows == TextShown::Rendered && s.rendered.page.source != text;
        s.theirs = is_news.then(|| s.rendered.read(text));
        cx.notify();
    }

    pub fn note_focus(&self, cx: &gpui::App) -> Option<gpui::FocusHandle> {
        Some(self.note.as_ref()?.editor.read(cx).focus.clone())
    }

    pub fn fill_note(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.note {
            s.editor.update(cx, |e, cx| {
                e.fill(text);
                cx.notify();
            });
        }
    }

    pub fn note_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        self.note
            .as_ref()
            .is_some_and(|s| s.editor.read(cx).focus.is_focused(window))
            || self
                .step_input
                .as_ref()
                .is_some_and(|s| s.focus.is_focused(window))
    }

    pub fn in_note_editor(
        &self,
        p: gpui::Point<gpui::Pixels>,
        window: &Window,
        cx: &gpui::App,
    ) -> bool {
        (self.note.as_ref())
            .filter(|s| s.shows == TextShown::Source)
            .is_some_and(|s| s.editor.read(cx).on_screen(window).contains(&p))
    }

    pub(super) fn ensure_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.note.is_some() {
            return;
        }
        let opening = match (&mut self.file, &self.win.body) {
            (Some(f), _) => f.opens_with.take(),
            (None, Body::Note { text }) => Some(Opening::of_note(text)),
            _ => None,
        };
        let Some(Opening {
            agreed,
            text,
            rendered,
            hint,
        }) = opening
        else {
            return;
        };
        let win = self.win.id;
        let on = self.on_event.clone();
        let made = on.clone();
        window.defer(cx, move |w, cx| made(WinEvent::NoteMade(win), w, cx));
        let scroll = self.scroll.clone();
        let editor = cx.new(|cx| {
            let mut e = NoteEditor::new(&text, Some(scroll), window, cx);
            e.placeholder = hint.into();
            e
        });
        let _sub = cx.subscribe_in(&editor, window, move |_, _, ev, w, cx| {
            let event = match ev {
                NoteEvent::Edited => WinEvent::NoteEdited(win),
                NoteEvent::Blurred => WinEvent::NoteBlurred(win),
                NoteEvent::Submitted | NoteEvent::Cancelled => return,
            };
            let on = on.clone();
            w.defer(cx, move |w, cx| on(event, w, cx));
        });
        self.note = Some(NoteSlot {
            editor,
            shows: match text.is_empty() && self.file.is_none() {
                true => TextShown::Source,
                false => TextShown::Rendered,
            },
            rendered,
            theirs: None,
            hint,
            agreed,
            stays: None,
            _sub,
        });
    }

    pub(super) fn note_shown(&self) -> Option<TextShown> {
        Some(self.note.as_ref()?.shows)
    }

    pub(crate) fn turn_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.note_shown() {
            Some(TextShown::Rendered) => {
                let first_in_sight = self.scroll.bounds().origin;
                let is_at_top = !self.is_scrolled();
                self.edit_note(first_in_sight, window, cx);
                if let Some(line) = self.note.as_mut().and_then(|s| s.stays.as_mut()) {
                    line.gives_way_to_text_above = is_at_top;
                }
            }
            Some(TextShown::Source) => self.read_note(cx),
            None => {}
        }
    }

    pub(crate) fn read_note(&mut self, cx: &mut Context<Self>) {
        let top = self.scroll.bounds().top();
        if let Some(s) = &mut self.note {
            let caret = s.editor.read(cx).caret();
            s.turn(TextShown::Rendered, caret, top, cx);
            cx.notify();
        }
    }

    fn edit_note(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let top = self.scroll.bounds().top();
        let Some(s) = &mut self.note else {
            return;
        };
        if s.shows == TextShown::Source {
            return;
        }
        let r = &s.rendered;
        let byte = (r.texts.nearest(at)).map_or(0, |p| r.page.places().byte(p));
        s.turn(TextShown::Source, byte, top, cx);
        s.editor.update(cx, |e, cx| e.put_caret(byte, cx));
        let focus = s.editor.read(cx).focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(crate) fn tick_note(&mut self, nth: usize, cx: &mut Context<Self>) {
        let Some(s) = &mut self.note else {
            return;
        };
        let (editor, r) = (&s.editor, &mut s.rendered);
        let is_outdated = r.page.source != editor.read(cx).text();
        if is_outdated || s.shows == TextShown::Source {
            return;
        }
        let Some(&at) = r.page.bytes_of_checkboxes.get(nth) else {
            return;
        };
        let mark = r.mark_after_a_click(at);
        editor.update(cx, |e, cx| e.replace(at..at + 1, &mark, cx));
        let page = r.read(editor.read(cx).text());
        r.new = r.new.keep(&r.page.blocks, &page.blocks);
        r.page = page;
        cx.notify();
    }

    pub(super) fn settle_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.note else {
            return;
        };
        if s.editor.read(cx).focus.is_focused(window) && s.shows == TextShown::Rendered {
            s.show(TextShown::Source, cx);
        }
        let text = s.editor.read(cx).text();
        let theirs = s.theirs.take().filter(|page| page.source == text);
        if s.shows == TextShown::Rendered && theirs.is_none() {
            s.rendered.follow(text);
        }
        if let Some(line) = s.stays.take() {
            self.keep_line(&line, window, cx);
        }
        if let Some(theirs) = theirs {
            self.turn_to_theirs(theirs, window, cx);
        }
    }

    fn turn_to_theirs(&mut self, theirs: Parsed, window: &mut Window, cx: &mut Context<Self>) {
        let is_scrolled = self.is_scrolled();
        if is_scrolled {
            self.settle_heights();
            self.show_only_near(self.top_of_view());
            self.lay_out_note_page(|_| (), window, cx);
        }
        let Some(r) = self.note.as_mut().map(|s| &mut s.rendered) else {
            return;
        };
        let (was, texts) = (r.page.blocks.clone(), r.texts.clone());
        r.show_theirs(theirs);
        let now = r.page.blocks.clone();
        redraw_when_out(&r.new, cx);
        if is_scrolled && let Some(line) = self.line_that_stays(&was, &now, |p| texts.row_of(p)) {
            self.keep_in_sight(&line, window, cx);
        }
    }

    fn keep_in_sight(&mut self, line: &Stays, window: &mut Window, cx: &mut Context<Self>) {
        self.settle_heights();
        let Some(r) = self.note.as_ref().map(|s| &s.rendered) else {
            return;
        };
        let (Some(block), texts) = (r.block_of(line.place), r.texts.clone()) else {
            return;
        };
        self.show_only_near(self.top_of(block));
        let middle = |_: &gpui::App| texts.middle_of_line(line.place);
        let Some(middle) = self.lay_out_note_page(middle, window, cx) else {
            return;
        };
        let top = self.top_of(block);
        loop {
            let lower = (self.top_of(block) - top) as f32 * self.laid_out_zoom;
            self.scroll_back_to(line, middle + px(lower));
            self.show_only_near(self.top_of_view());
            if !self.shows_a_guess() {
                return;
            }
            self.lay_out_note_page(|_| (), window, cx);
        }
    }

    fn keep_line(&mut self, line: &Line, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &self.note else {
            return;
        };
        if s.shows == TextShown::Rendered {
            if let Some(place) = s.rendered.place(line.byte) {
                let under_top = line.under_top;
                self.keep_in_sight(&Stays { place, under_top }, window, cx);
            }
            return;
        }
        let editor = s.editor.clone();
        let middle = |cx: &gpui::App| editor.read(cx).middle_of_line(line.byte);
        let Some(middle) = self.lay_out_note_page(middle, window, cx) else {
            return;
        };
        let card = self.scroll.bounds();
        let mut lower = middle - card.top() - line.under_top;
        if line.gives_way_to_text_above {
            lower = lower.min(px(0.));
        }
        let scrolled = lower.max(px(0.));
        let k = scale_of(window);
        editor.update(cx, |e, _| {
            e.room = Room {
                above: f32::from(scrolled - lower) / k,
                height: f32::from(card.size.height + scrolled) / k,
            };
        });
        self.scroll.set_offset(point(px(0.), -scrolled));
    }

    pub(super) fn note_page(&self) -> Option<AnyElement> {
        let s = self.note.as_ref()?;
        if s.shows == TextShown::Source {
            return Some(s.editor.clone().into_any_element());
        }
        let r = &s.rendered;
        let (me, texts) = (self.me.clone(), r.texts.clone());
        let note = self.me.clone();
        let on_tick = Rc::new(move |nth, _: &mut Window, cx: &mut gpui::App| {
            if let Some(note) = note.as_ref().and_then(gpui::WeakEntity::upgrade) {
                note.update(cx, |t, cx| t.tick_note(nth, cx));
            }
        });
        let Parsed {
            blocks,
            before_each,
            ..
        } = &r.page;
        let span = self
            .file
            .as_ref()
            .and_then(|f| f.span_at(self.laid_out_zoom));
        let first = span.as_ref().map_or(0, |span| span.shown.start);
        let before = before_each.get(first).copied().unwrap_or_default();
        let mut words = ui::note_words(blocks).editable(&r.texts, before, r.edition, on_tick);
        let draws_figures = self.draws_figures && self.file.is_none();
        words = words.new_parts(&r.new);
        words = words.figures(draws_figures.then(|| figures::of_note(&r.figures)));
        if let Some(f) = &self.file {
            let seen = f.heights_at(self.laid_out_zoom);
            words = words.span(span).on_block_height(seen);
        }
        let page = ui::note_page(words, s.hint.into());
        let page = page.on_mouse_down(MouseButton::Left, move |e, window, cx| {
            if e.click_count == 2
                && !texts.is_link(e.position)
                && let Some(me) = me.as_ref().and_then(gpui::WeakEntity::upgrade)
            {
                me.update(cx, |t, cx| t.edit_note(e.position, window, cx));
                cx.stop_propagation();
            }
        });
        Some(page.into_any_element())
    }

    pub(super) fn note_body(&self) -> AnyElement {
        let body = div()
            .id(("note", self.win.id as usize))
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(self.note_page());
        match &self.file {
            Some(f) => (div().relative().size_full().child(body))
                .child(f.redraw_after_jump(&self.scroll))
                .into_any_element(),
            None => body.into_any_element(),
        }
    }
}
