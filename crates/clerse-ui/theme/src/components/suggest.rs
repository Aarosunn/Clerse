use super::*;
use crate::motion;
use crate::shapes::{self, Outline};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, Div, ElementId, HighlightStyle, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, RenderOnce, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Window, canvas, div, point, px, size,
};
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuggestHit {
    Row(usize),
    Chat(i64),
    OverChat(i64),
}

pub type PickHandler = Rc<dyn Fn(SuggestHit, &mut Window, &mut App)>;

#[derive(Clone, Debug, PartialEq)]
pub struct SuggestRow {
    pub chat: Option<i64>,
    pub label: SharedString,
    pub matched: Range<usize>,
    pub note: Option<SharedString>,
    pub kind: SuggestKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SuggestKind {
    Choice,
    Dimmed,
    Note,
    Session { messages: SharedString },
    Short { name: SharedString, typed: bool },
}

pub fn suggest_text_color(on: bool, dimmed: bool) -> u32 {
    if dimmed {
        TEXT_HINT
    } else if on {
        CREAM
    } else {
        SUGGEST_TEXT
    }
}

fn match_in(matched: &Range<usize>, len: usize) -> Range<usize> {
    let start = matched.start.min(len);
    start..matched.end.clamp(start, len)
}

#[derive(Clone, Default)]
pub struct SuggestScroll {
    at: Rc<Cell<f32>>,
    handle: ScrollHandle,
    pill: ScrollPill,
}

impl SuggestScroll {
    pub fn at(&self) -> f32 {
        self.at.get()
    }

    pub fn go(&self, to: f32) {
        self.at.set(to);
    }

    pub fn back_to_top(&mut self) {
        self.at = Rc::default();
    }

    fn follow_handle(&self, k: f32) {
        self.go(-f32::from(self.handle.offset().y) / k);
    }
}

impl PartialEq for SuggestScroll {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.at, &other.at)
    }
}

impl std::fmt::Debug for SuggestScroll {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_tuple("SuggestScroll").field(&self.at()).finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SuggestGeom {
    pub body: Bounds<f32>,
    pub list_h: f32,
    pub visible: usize,
    pub rows: usize,
    pub row_h: f32,
}

pub fn suggest_geom(
    composer: Bounds<f32>,
    content_w: f32,
    rows: usize,
    row_h: f32,
    max_rows: usize,
) -> SuggestGeom {
    let max_w = composer.size.width - SUGGEST_KEEP_LEFT;
    let w = content_w.min(max_w).max(SUGGEST_MIN_W);
    let visible = rows.min(max_rows);
    let list_h = if visible == 0 {
        0.
    } else {
        (visible as f32 * row_h + (visible - 1) as f32 * SUGGEST_ROW_GAP).min(SUGGEST_LIST_MAX_H)
    };
    let (pt, _, pb, _) = SUGGEST_PAD;
    let h = pt + list_h + pb;
    let right = composer.origin.x + composer.size.width - SUGGEST_RIGHT;
    SuggestGeom {
        body: Bounds::new(point(right - w, composer.origin.y - h), size(w, h)),
        list_h,
        visible,
        rows,
        row_h,
    }
}

impl SuggestGeom {
    pub fn origin(&self) -> Point<f32> {
        point(self.body.origin.x - SUGGEST_JOIN, self.body.origin.y)
    }

    fn all_h(&self) -> f32 {
        (self.rows as f32 * (self.row_h + SUGGEST_ROW_GAP) - SUGGEST_ROW_GAP).max(0.)
    }

    pub fn max_scroll(&self) -> f32 {
        (self.all_h() - self.list_h).max(0.)
    }
}

pub fn suggest_outline(body: Bounds<f32>, k: f32) -> Outline {
    shapes::top_bulge(body, SUGGEST_RADIUS * k, SUGGEST_JOIN * k)
}

pub fn suggest_scroll(cursor: usize, scroll: f32, g: &SuggestGeom) -> f32 {
    let scroll = scroll.clamp(0., g.max_scroll());
    let top = cursor as f32 * (g.row_h + SUGGEST_ROW_GAP);
    let bottom = top + g.row_h;
    if top < scroll {
        top
    } else if bottom > scroll + g.list_h {
        bottom - g.list_h
    } else {
        scroll
    }
}

pub fn suggest_visible_range(g: &SuggestGeom, scroll: f32) -> Range<usize> {
    if g.rows == 0 || g.list_h <= 0. {
        return 0..0;
    }
    let stride = g.row_h + SUGGEST_ROW_GAP;
    if stride <= 0. {
        return 0..g.rows.min(g.visible);
    }
    let scroll = scroll.clamp(0., g.max_scroll());
    let first = ((scroll / stride).floor() as usize).min(g.rows);
    let end = (((scroll + g.list_h) / stride).ceil() as usize).clamp(first, g.rows);
    first..end
}

pub fn suggest_list(
    g: SuggestGeom,
    rows: &[SuggestRow],
    cursor: Option<usize>,
    scroll: &SuggestScroll,
    (closing, agent): (bool, AgentLook),
    key: impl Into<ElementId>,
    on_pick: PickHandler,
) -> AnyElement {
    let range = suggest_visible_range(&g, scroll.at());
    let top = range.start as f32 * (g.row_h + SUGGEST_ROW_GAP);
    let messages_w = messages_w(rows);
    let drawn = div()
        .absolute()
        .left_0()
        .top(u(top))
        .w_full()
        .flex()
        .flex_col()
        .gap(u(SUGGEST_ROW_GAP))
        .children(range.filter_map(|i| {
            rows.get(i).map(|r| {
                suggest_row(
                    i,
                    r,
                    Some(i) == cursor,
                    g.row_h,
                    messages_w,
                    agent,
                    on_pick.clone(),
                )
            })
        }));
    SuggestList {
        g,
        drawn: drawn.into_any_element(),
        scroll: scroll.clone(),
        closing,
        key: key.into(),
        agent,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct SuggestList {
    g: SuggestGeom,
    drawn: AnyElement,
    scroll: SuggestScroll,
    closing: bool,
    key: ElementId,
    agent: AgentLook,
}

impl RenderOnce for SuggestList {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let SuggestList {
            g,
            drawn,
            scroll,
            closing,
            key,
            agent,
        } = self;
        let k = f32::from(window.rem_size()) / 16.;
        let at = scroll.at().clamp(0., g.max_scroll());
        scroll.handle.set_offset(point(px(0.), px(-at * k)));
        let rows = div()
            .id("suggest-rows")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll.handle)
            .child(div().relative().w_full().h(u(g.all_h())).child(drawn));
        let dragged = scroll.clone();
        let bar = pill_bar(
            "suggest-bar",
            ScrollAxis::Vertical,
            &scroll.handle,
            &scroll.pill,
        )
        .beside(SUGGEST_JOIN)
        .shown_over()
        .on_scrolled(move |_, _| dragged.follow_handle(k));
        let beside = div()
            .absolute()
            .top_0()
            .left(u(SUGGEST_JOIN))
            .w(u(g.body.size.width))
            .h_full()
            .child(bar);
        let list = bulge(g, rows.into_any_element(), closing, key, agent);
        div()
            .relative()
            .on_scroll(move |_, _, cx| {
                scroll.follow_handle(k);
                cx.stop_propagation();
            })
            .child(list)
            .when(!closing, |d| d.child(beside))
    }
}

fn mono_w(text: &str, size: f32) -> f32 {
    text.chars().count() as f32 * size * 0.6
}

fn messages_w(rows: &[SuggestRow]) -> f32 {
    let width = |r: &SuggestRow| match &r.kind {
        SuggestKind::Session { messages } => mono_w(messages, SUGGEST_NOTE_SIZE),
        _ => 0.,
    };
    rows.iter().map(width).fold(SUGGEST_MESSAGES_W, f32::max)
}

pub fn suggest_content_w(rows: &[SuggestRow]) -> f32 {
    let (_, pr, _, pl) = SUGGEST_PAD;
    let row = |r: &SuggestRow| {
        if matches!(r.kind, SuggestKind::Session { .. }) {
            return SUGGEST_SESSIONS_W - pl - pr;
        }
        let note = |n: &SharedString| 14. + mono_w(n, SUGGEST_NOTE_SIZE);
        let note = r.note.as_ref().map_or(0., note);
        let short = match &r.kind {
            SuggestKind::Short { name, .. } => SUGGEST_SHORT_GAP + mono_w(name, 12.5),
            _ => 0.,
        };
        mono_w(&r.label, 12.5) + short + note + 2. * SUGGEST_ROW_PAD.1
    };
    rows.iter().map(row).fold(0., f32::max) + pl + pr
}

pub fn suggest_message_geom(composer: Bounds<f32>, text: &str) -> SuggestGeom {
    let (_, pr, _, pl) = SUGGEST_PAD;
    let (py, px_) = SUGGEST_MSG_PAD;
    let text_w = text.chars().count() as f32 * SUGGEST_MSG_SIZE * 0.55;
    let one = suggest_geom(composer, text_w + 2. * px_ + pl + pr, 1, 0., 1);
    let room = (one.body.size.width - pl - pr - 2. * px_).max(1.);
    let lines = (text_w / room).ceil().max(1.);
    let h = 2. * py + lines * SUGGEST_MSG_LINE;
    suggest_geom(composer, one.body.size.width, 1, h, 1)
}

pub fn suggest_message(
    g: SuggestGeom,
    text: impl Into<SharedString>,
    closing: bool,
    key: impl Into<ElementId>,
    agent: AgentLook,
) -> AnyElement {
    let (py, px_) = SUGGEST_MSG_PAD;
    let msg = div()
        .size_full()
        .py(u(py))
        .px(u(px_))
        .font_family(ui_font())
        .text_size(u(SUGGEST_MSG_SIZE))
        .line_height(u(SUGGEST_MSG_LINE))
        .text_color(color(TEXT_SECONDARY))
        .child(text.into());
    bulge(g, msg.into_any_element(), closing, key, agent)
}

fn bulge(
    g: SuggestGeom,
    inner: AnyElement,
    closing: bool,
    key: impl Into<ElementId>,
    agent: AgentLook,
) -> AnyElement {
    let (w, h) = (g.body.size.width, g.body.size.height);
    let shape = canvas(
        |_, _, _| {},
        move |b: Bounds<Pixels>, _, window, _| {
            let k = f32::from(window.rem_size()) / 16.;
            let j = SUGGEST_JOIN * k;
            let body = Bounds::new(
                point(f32::from(b.origin.x) + j, f32::from(b.origin.y)),
                size(f32::from(b.size.width) - 2. * j, f32::from(b.size.height)),
            );
            if let Some(path) = suggest_outline(body, k).to_path(None) {
                window.paint_path(path, color(agent.grey(SUGGEST_BG)));
            }
        },
    )
    .absolute()
    .size_full();
    let (pt, pr, _, pl) = SUGGEST_PAD;
    let body = div()
        .absolute()
        .left(u(SUGGEST_JOIN + pl))
        .top(u(pt))
        .w(u(w - pl - pr))
        .h(u(g.list_h))
        .overflow_hidden()
        .child(inner);
    let content = div()
        .absolute()
        .left_0()
        .bottom_0()
        .w(u(w + 2. * SUGGEST_JOIN))
        .h(u(h))
        .keeps_press()
        .child(shape)
        .child(body);
    let clip = div()
        .absolute()
        .left_0()
        .bottom_0()
        .w_full()
        .overflow_hidden()
        .child(content);
    let clip = if closing {
        motion::play(clip, key, motion::SUGGEST_OUT, move |d, t| {
            d.h(u(h * (1. - t)))
        })
    } else {
        motion::play(clip, key, motion::SUGGEST_IN, move |d, t| d.h(u(h * t)))
    };
    div()
        .relative()
        .w(u(w + 2. * SUGGEST_JOIN))
        .h(u(h))
        .child(clip)
        .into_any_element()
}

fn session_title(r: &SuggestRow, on: bool) -> Div {
    let lit = HighlightStyle {
        color: Some(color(ACCENT_TEXT)),
        font_weight: Some(WEIGHT_MEDIUM),
        ..Default::default()
    };
    let matched = match_in(&r.matched, r.label.len());
    text(SUGGEST_TITLE_SIZE, suggest_text_color(on, false))
        .flex_1()
        .min_w_0()
        .truncate()
        .child(StyledText::new(r.label.clone()).with_highlights([(matched, lit)]))
}

fn session_column(width: f32) -> Div {
    mono(SUGGEST_NOTE_SIZE, TEXT_HINT)
        .flex_none()
        .w(u(width))
        .text_right()
}

fn suggest_row(
    i: usize,
    r: &SuggestRow,
    on: bool,
    row_h: f32,
    messages_w: f32,
    agent: AgentLook,
    on_pick: PickHandler,
) -> AnyElement {
    let lit = color(agent.grey(SUGGEST_ROW_ON));
    let (py, px_) = SUGGEST_ROW_PAD;
    let id = match r.chat {
        Some(chat) => ElementId::NamedInteger("suggest-chat".into(), chat as u64),
        None => ElementId::NamedInteger("suggest-row".into(), i as u64),
    };
    let line = div()
        .id(id)
        .debug_selector(move || format!("suggest-row-{i}"))
        .h(u(row_h))
        .flex_none()
        .flex()
        .items_center()
        .gap(u(14.))
        .py(u(py))
        .px(u(px_));
    if r.kind == SuggestKind::Note {
        return line
            .font_family(ui_font())
            .text_size(u(SUGGEST_MSG_SIZE))
            .text_color(color(TEXT_HINT))
            .child(r.label.clone())
            .into_any_element();
    }
    let over = on_pick.clone();
    let pick = r.chat.map_or(SuggestHit::Row(i), SuggestHit::Chat);
    let is_chat = r.chat.is_some();
    let line = line
        .rounded(u(SUGGEST_ROW_RADIUS))
        .cursor_pointer()
        .when(on, |d| d.bg(lit))
        .hover(|st| st.bg(lit))
        .when_some(r.chat.filter(|_| !on), |d, chat| {
            d.on_mouse_move(move |_, w, cx| over(SuggestHit::OverChat(chat), w, cx))
        })
        .on_click(move |e, w, cx| {
            cx.stop_propagation();
            if is_chat && e.click_count() > 1 {
                return;
            }
            on_pick(pick, w, cx);
        });
    let label_name = move || format!("suggest-label-{i}");
    let note_name = move || format!("suggest-note-{i}");
    if let SuggestKind::Session { messages } = &r.kind {
        return line
            .child(session_title(r, on).debug_selector(label_name))
            .child(
                session_column(SUGGEST_USED_W)
                    .debug_selector(note_name)
                    .children(r.note.clone()),
            )
            .child(
                session_column(messages_w)
                    .debug_selector(move || format!("suggest-messages-{i}"))
                    .child(messages.clone()),
            )
            .into_any_element();
    }
    let label = div()
        .debug_selector(label_name)
        .flex()
        .min_w_0()
        .child(super::path_text::PathText {
            text: r.label.clone(),
            size: 12.5,
            ink: color(suggest_text_color(on, r.kind == SuggestKind::Dimmed)),
            lit: match_in(&r.matched, r.label.len()),
            lit_ink: color(ACCENT_TEXT),
        })
        .children(match &r.kind {
            SuggestKind::Short { name, typed } => Some(short_name(name, *typed)),
            _ => None,
        });
    line.child(label)
        .children(r.note.as_ref().map(|n| {
            mono(SUGGEST_NOTE_SIZE, TEXT_HINT)
                .debug_selector(note_name)
                .flex_1()
                .min_w_0()
                .text_right()
                .truncate()
                .child(n.clone())
        }))
        .into_any_element()
}

fn short_name(name: &SharedString, typed: bool) -> Div {
    let slash = '/'.len_utf8();
    let lit = if typed { slash..name.len() } else { 0..0 };
    div()
        .flex_none()
        .ml(u(SUGGEST_SHORT_GAP))
        .child(super::path_text::PathText {
            text: name.clone(),
            size: 12.5,
            ink: color(TEXT_SECONDARY),
            lit,
            lit_ink: color(ACCENT_TEXT),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn composer() -> Bounds<f32> {
        Bounds::new(point(100., 600.), size(760., 120.))
    }

    fn g(rows: usize) -> SuggestGeom {
        suggest_geom(composer(), 420., rows, 27., 6)
    }

    #[test]
    fn the_list_sits_on_the_composer_edge_34_in_from_its_right() {
        let b = g(3).body;
        assert_eq!(b.origin.x + b.size.width, 826.);
        assert_eq!(b.origin.y + b.size.height, 600.);
        assert_eq!(b.size.width, 420.);
        assert_eq!(b.size.height, 6. + 83. + 4.);
    }

    #[test]
    fn its_width_stays_between_300_and_the_composer_less_110() {
        let w = |content: f32, composer_w: f32| {
            let c = Bounds::new(point(0., 0.), size(composer_w, 100.));
            suggest_geom(c, content, 1, 27., 6).body.size.width
        };
        assert_eq!(w(120., 760.), 300.);
        assert_eq!(w(900., 760.), 650.);
        assert_eq!(w(900., 380.), 300.);
    }

    #[test]
    fn at_most_six_rows_show_then_it_scrolls() {
        let six = g(6);
        assert_eq!((six.visible, six.list_h), (6, 167.));
        let many = g(40);
        assert_eq!((many.visible, many.list_h), (6, 167.));
        assert_eq!(g(0).list_h, 0.);
    }

    #[test]
    fn the_element_starts_one_join_left_of_the_body() {
        let geom = g(2);
        assert_eq!(geom.origin().x, geom.body.origin.x - 14.);
        assert_eq!(geom.origin().y, geom.body.origin.y);
    }

    #[test]
    fn the_outline_joins_out_14_px_each_side_along_the_edge() {
        let b = g(2).body;
        let (lo, hi) = suggest_outline(b, 1.).extent();
        assert!((lo.x - (b.origin.x - 14.)).abs() < 0.01);
        assert!((hi.x - (b.origin.x + b.size.width + 14.)).abs() < 0.01);
        assert!((hi.y - 600.).abs() < 0.01);
    }

    #[test]
    fn scrolling_keeps_the_cursor_row_whole_moving_the_least() {
        let geom = g(40);
        assert_eq!(suggest_scroll(0, 0., &geom), 0.);
        assert_eq!(
            suggest_scroll(5, 0., &geom),
            0.,
            "row 5 ends at 167: still whole"
        );
        assert_eq!(
            suggest_scroll(6, 0., &geom),
            28.,
            "row 6 pulls the list up one row"
        );
        assert_eq!(suggest_scroll(20, 0., &geom), 20. * 28. + 27. - 167.);
        assert_eq!(
            suggest_scroll(3, 200., &geom),
            84.,
            "a row above the view comes to the top"
        );
        assert_eq!(
            suggest_scroll(8, 100., &geom),
            100.,
            "a row in view leaves it alone"
        );
    }

    #[test]
    fn the_cursor_row_is_cream_a_terminal_only_row_dim_whatever_the_cursor() {
        assert_eq!(suggest_text_color(false, false), SUGGEST_TEXT);
        assert_eq!(suggest_text_color(true, false), CREAM);
        assert_eq!(suggest_text_color(false, true), TEXT_HINT);
        assert_eq!(suggest_text_color(true, true), TEXT_HINT);
    }

    #[test]
    fn the_match_range_is_clamped_to_the_label_and_never_reversed() {
        assert_eq!(match_in(&(1..3), 6), 1..3);
        assert_eq!(match_in(&(4..9), 6), 4..6);
        assert_eq!(match_in(&(8..9), 6), 6..6);
        let reversed = Range { start: 4, end: 2 };
        assert_eq!(match_in(&reversed, 6), 4..4);
    }

    #[test]
    fn a_scroll_left_from_a_longer_list_clamps_to_the_shorter_one() {
        assert_eq!(suggest_scroll(2, 28., &g(3)), 0.);
        assert_eq!(g(8).max_scroll(), 56.);
        assert_eq!(suggest_scroll(7, 300., &g(8)), 56.);
        assert_eq!(suggest_scroll(0, -5., &g(8)), 0.);
        assert_eq!(g(0).max_scroll(), 0.);
    }

    #[test]
    fn the_content_width_is_the_widest_row_with_its_note_and_padding() {
        let row = |label: &str, note: Option<&str>| SuggestRow {
            chat: None,
            label: label.to_string().into(),
            matched: 0..0,
            note: note.map(|n| n.to_string().into()),
            kind: SuggestKind::Choice,
        };
        let rows = [row("/plan", Some("switches Plan mode")), row("/x", None)];
        let w = suggest_content_w(&rows);
        assert!((w - (37.5 + 14. + 118.8 + 18. + 12.)).abs() < 0.01, "{w}");
        assert_eq!(suggest_content_w(&[]), 12.);
    }

    fn session(messages: &str) -> SuggestRow {
        SuggestRow {
            chat: None,
            label: "Fix the parser".into(),
            matched: 0..0,
            note: Some("5 min ago".into()),
            kind: SuggestKind::Session {
                messages: messages.to_string().into(),
            },
        }
    }

    #[test]
    fn a_list_of_sessions_is_480_wide_and_never_wider_than_the_text_box_allows() {
        let mut long = session("4294967295 messages");
        long.label = "a very long title ".repeat(20).into();
        let w = |rows: &[SuggestRow], composer_w: f32| {
            let c = Bounds::new(point(0., 0.), size(composer_w, 100.));
            let content_w = suggest_content_w(rows);
            suggest_geom(c, content_w, rows.len(), 27., 6)
                .body
                .size
                .width
        };
        for rows in [
            vec![session("1 message")],
            vec![session("2 messages"), long],
        ] {
            assert_eq!(w(&rows, 760.), 480.);
            assert_eq!(w(&rows, 590.), 480.);
            assert_eq!(w(&rows, 589.), 479.);
            assert_eq!(w(&rows, 380.), 300.);
        }
    }

    #[test]
    fn the_column_of_the_messages_grows_with_a_number_that_needs_more() {
        assert_eq!(
            messages_w(&[session("1 message"), session("12 messages")]),
            76.
        );
        let w = messages_w(&[session("1 message"), session("1234 messages")]);
        assert!((w - 85.8).abs() < 0.01, "{w}");
    }

    #[test]
    fn a_message_box_is_one_line_when_it_fits_and_wraps_taller_when_not() {
        let text = "/vim is not supported in Clerse (it only works in the terminal)";
        let wide = suggest_message_geom(composer(), text);
        assert_eq!(wide.body.origin.y + wide.body.size.height, 600.);
        assert_eq!(wide.list_h, 2. * SUGGEST_MSG_PAD.0 + SUGGEST_MSG_LINE);
        let narrow_c = Bounds::new(point(0., 600.), size(380., 100.));
        let narrow = suggest_message_geom(narrow_c, text);
        assert_eq!(narrow.body.size.width, SUGGEST_MIN_W);
        assert_eq!(
            narrow.list_h,
            2. * SUGGEST_MSG_PAD.0 + 2. * SUGGEST_MSG_LINE
        );
    }

    #[test]
    fn visible_range_only_includes_rows_intersecting_the_viewport() {
        let big = g(150);
        assert_eq!(suggest_visible_range(&big, 0.), 0..6);
        assert_eq!(suggest_visible_range(&big, 28.), 1..7);
        assert_eq!(suggest_visible_range(&big, 14.), 0..7);
        assert_eq!(suggest_visible_range(&big, big.max_scroll()), 144..150);
        assert_eq!(suggest_visible_range(&big, -10.), 0..6);
        assert_eq!(suggest_visible_range(&big, 99_999.), 144..150);
        assert_eq!(suggest_visible_range(&g(3), 0.), 0..3);
        assert_eq!(suggest_visible_range(&g(0), 0.), 0..0);
    }
}
