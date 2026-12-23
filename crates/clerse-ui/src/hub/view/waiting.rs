//! The Waiting sheet (docs/artifact/menu.js `makeWaiting`, menu.css 259-344 `.wtsheet`): a header,
//! one list of rows (the selected one open in place: countdown bar, why, the code box, the
//! buttons, the reply box), the say line, and the `?` keys sheet over it all.
//!
//! Motion: the sheet fades in (170 ms), the selected row opens in place (380 ms), the bar drains
//! with its clock ([`motion::drain`]), and an answered row collapses over 520 ms
//! ([`motion::wait_leave`]). Keys and clicks act on the model's state at once.
use super::shell::icon_of;
use super::{Tx, sh};
use crate::hub::live::{Click, KeyBtn};
use crate::hub::model::*;
use clerse_theme::components::{kbd, mono, text, text_tip, text_w, thin_scroll};
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon, motion};
use gpui::{
    AnyElement, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Stateful, StatefulInteractiveElement, Styled, StyledText, TextRun, Window, div,
    prelude::FluentBuilder,
};
use std::rc::Rc;

/// An answered Waiting row collapsing out of the list over 520 ms (`ux-menu.js` `leave`).
#[derive(Debug, Clone, PartialEq)]
pub struct WaitLeaving {
    pub index: usize,
    pub row: WaitRow,
    pub serial: u64,
}

/// What the view keeps showing for a while (see `MenuView::wait_ui`): the say line's text,
/// whether the open row's Copy reads "Copied", an opening row's animation serial (only when
/// switching rows while Waiting is already open), and an answered row while it collapses.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WaitUi {
    pub say: Option<String>,
    pub copied: bool,
    pub opening: Option<(String, u64)>,
    pub leaving: Option<WaitLeaving>,
}

/// A numbered line's column: the number's 26 px and its 12 px gap.
const CODE_NUMBER_W: f32 = 38.;
/// Rows the capped code box shows (menu.css `.full pre` max-height 160 with 10 px padding).
const CAP_ROWS: usize = 7;

/// The sheet's width in a window `w` wide (menu.css: min(800, 100% - 48)).
pub fn width(w: f32) -> f32 {
    WAIT_W.min(w - 48.).max(0.)
}

/// The code box's text width: the sheet less its border, the open body's padding (20 a side),
/// the box's border and its padding (14 left, 84 right, where Copy sits).
pub fn code_w(sheet_w: f32) -> f32 {
    sheet_w - 2. - 40. - 2. - 14. - 84.
}

/// What an open row is laid out from.
#[derive(Debug, Clone, PartialEq)]
struct Of {
    lines: Vec<Vec<Tok>>,
    numbered: bool,
    details: Vec<String>,
    reason: Option<String>,
    sheet_w: f32,
    rem: Pixels,
}

impl Of {
    fn is(&self, o: &WaitOpen, sheet_w: f32, rem: Pixels) -> bool {
        (self.sheet_w, self.rem, self.numbered) == (sheet_w, rem, o.code.numbered)
            && self.reason == o.reason
            && self.details == o.details
            && self.lines == o.code.lines
    }
}

/// How the open rows on screen are laid out: measured once, and again when the text, the sheet's
/// width or the size of the letters is another.
#[derive(Default)]
pub struct Kept(Vec<(Of, Rc<Laid>)>);

impl Kept {
    fn laid(&mut self, o: &WaitOpen, sheet_w: f32, window: &Window) -> Rc<Laid> {
        let rem = window.rem_size();
        if let Some((_, laid)) = self.0.iter().find(|(of, _)| of.is(o, sheet_w, rem)) {
            return laid.clone();
        }
        let of = Of {
            lines: o.code.lines.clone(),
            numbered: o.code.numbered,
            details: o.details.clone(),
            reason: o.reason.clone(),
            sheet_w,
            rem,
        };
        let laid = Rc::new(Laid::new(o, sheet_w, window));
        self.0.push((of, laid.clone()));
        laid
    }

    /// Those that nobody holds are let go: this draw did not take them.
    fn drop_unused(&mut self) {
        self.0.retain(|(_, laid)| Rc::strong_count(laid) > 1);
    }

    #[cfg(test)]
    pub fn all(&self) -> Vec<Rc<Laid>> {
        self.0.iter().map(|(_, laid)| laid.clone()).collect()
    }
}

/// The text of an open row, broken into the rows it is drawn as.
pub struct Laid {
    /// The code box's rows, for each of its lines.
    code: Vec<Vec<Vec<Tok>>>,
    /// What else an allow covers.
    details: Vec<Vec<Tok>>,
    /// How many rows the reason takes; it wraps by itself.
    reason: usize,
}

impl Laid {
    /// `o` in a sheet `sheet_w` wide, by the text as it is drawn.
    pub fn new(o: &WaitOpen, sheet_w: f32, window: &Window) -> Laid {
        let number = if o.code.numbered { CODE_NUMBER_W } else { 0. };
        let (code, open) = (code_w(sheet_w) - number, sheet_w - 2. - 40.);
        let detail = |d: &String| {
            let tok = Tok {
                text: d.clone(),
                tone: Tone::Dim,
            };
            break_line(&[tok], open, window)
        };
        Laid {
            code: (o.code.lines.iter())
                .map(|l| break_line(l, code, window))
                .collect(),
            details: o.details.iter().flat_map(detail).collect(),
            reason: (o.reason.as_ref()).map_or(0, |r| reason_rows(r, open, window)),
        }
    }

    fn code_rows(&self) -> usize {
        self.code.iter().map(Vec::len).sum()
    }

    /// Taller than the cap (menu.js `capAll`: scrollHeight over 162).
    pub fn long(&self) -> bool {
        self.code_rows() > CAP_ROWS
    }
}

/// `design_px` as the window draws it.
fn drawn_px(design_px: f32, window: &Window) -> Pixels {
    u(design_px).to_pixels(window.rem_size())
}

/// A line of code in rows at most `w` wide (menu.css `.full pre`: pre-wrap, `break-all`, so a row is
/// broken where it fills, inside a word too). An empty line is one row.
fn break_line(line: &[Tok], w: f32, window: &Window) -> Vec<Vec<Tok>> {
    let (text, runs) = code_runs(line);
    let size = drawn_px(TYPE_MONO_CODE, window);
    let layout = window.text_system().layout_line(&text, size, &runs, None);
    let starts: Vec<(usize, f32)> = (layout.graphemes(&text))
        .map(|(at, _, x)| (layout.runs[at.run_ix].glyphs[at.glyph_ix].index, x.into()))
        .collect();
    let ends = (starts.iter().skip(1).map(|(_, x)| *x)).chain([layout.width.into()]);
    let mut chars: Vec<(usize, f32)> = (starts.iter().zip(ends))
        .map(|((i, x), end)| (*i, end - x))
        .collect();
    // They stand as they are drawn, which for right-to-left text is not the order of the text.
    chars.sort_by_key(|(i, _)| *i);
    split(line, &breaks(&chars, drawn_px(w, window).into()))
}

/// Where the rows after the first start: each takes the characters (where it is, how wide) that `room`
/// holds, and one at least.
fn breaks(chars: &[(usize, f32)], room: f32) -> Vec<usize> {
    // The sum of many widths is not exact.
    let room = room + 0.01;
    let mut starts = vec![];
    let mut used = 0.;
    for (n, (i, w)) in chars.iter().enumerate() {
        if n > 0 && used + w > room {
            starts.push(*i);
            used = 0.;
        }
        used += w;
    }
    starts
}

/// `line` cut at these places in its text.
fn split(line: &[Tok], starts: &[usize]) -> Vec<Vec<Tok>> {
    let mut rows = vec![vec![]];
    let mut starts = starts.iter().copied().peekable();
    let mut at = 0;
    for t in line {
        let end = at + t.text.len();
        while at < end {
            if starts.next_if_eq(&at).is_some() {
                rows.push(vec![]);
            }
            let to = starts.peek().map_or(end, |s| end.min(*s));
            rows.last_mut().expect("one row at least").push(Tok {
                text: t.text[t.text.len() - (end - at)..t.text.len() - (end - to)].into(),
                tone: t.tone,
            });
            at = to;
        }
    }
    rows
}

fn reason_rows(reason: &str, w: f32, window: &Window) -> usize {
    let run = TextRun {
        len: reason.len(),
        font: gpui::font(ui_font()),
        color: color(WAIT_REASON),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let (size, w) = (drawn_px(TYPE_WAIT_REASON, window), drawn_px(w, window));
    let lines = (window.text_system()).shape_text(sh(reason), size, &[run], Some(w), None);
    lines.map_or(1, |lines| {
        lines.iter().map(|l| l.wrap_boundaries().len() + 1).sum()
    })
}

/// The box has a line under it that opens and closes it.
fn folds(c: &Code, laid: &Laid) -> bool {
    c.change || laid.long()
}

/// The open row's height in the sheet, from its parts (design px): the 1 px divider above every
/// row but the first, its 48 header, the 2 px bar when it has one, the body's padding (16 top,
/// 20 bottom) and gaps of 16 between why, the code box, what else is covered and the buttons (28),
/// the reply box when it is open. Used by the geometry test.
pub fn open_h(o: &WaitOpen, laid: &Laid, first: bool) -> f32 {
    let rows = if o.code.expanded || !laid.long() {
        laid.code_rows()
    } else {
        CAP_ROWS
    };
    // "Show all" / "Show less": 32 tall, its top border inside it.
    let more = if folds(&o.code, laid) { 32. } else { 0. };
    let code = rows as f32 * WAIT_CODE_LINE + 20. + 2. + more;
    let divider = if first { 0. } else { 1. };
    let bar = if o.bar.is_some() { 2. } else { 0. };
    let reason = match laid.reason {
        0 => 0.,
        n => n as f32 * WAIT_CODE_LINE + 16.,
    };
    let reply = o.reply.as_ref().map_or(0., |_| 16. + 38. + 8. + 14.);
    let details = match laid.details.len() {
        0 => 0.,
        n => 16. + n as f32 * WAIT_CODE_LINE,
    };
    divider + WAIT_ROW_H + bar + 16. + reason + code + details + 16. + 28. + reply + 20.
}

/// Hover groups of the open row: the code box, its Copy button, its "Show all" line.
const CODE: &str = "wait-code";
const COPY: &str = "wait-copy";
const MORE: &str = "wait-more";

fn tone(t: Tone) -> (u32, FontWeight) {
    match t {
        Tone::Plain => (TEXT, WEIGHT_REGULAR),
        Tone::Command => (CREAM, WEIGHT_MEDIUM),
        Tone::Flag => (WAIT_FLAG, WEIGHT_REGULAR),
        Tone::Str => (WAIT_STRING, WEIGHT_REGULAR),
        Tone::Var => (WAIT_VAR, WEIGHT_REGULAR),
        Tone::Keyword => (ACCENT_TEXT, WEIGHT_REGULAR),
        // Geist Mono has no italic face (menu.css draws comments italic).
        Tone::Comment => (WAIT_COMMENT, WEIGHT_REGULAR),
        Tone::Op => (WAIT_COUNTDOWN, WEIGHT_REGULAR),
        Tone::Dim => (TEXT_HINT, WEIGHT_REGULAR),
        Tone::Lit => (WAIT_LIT, WEIGHT_REGULAR),
        Tone::Added => (PERM_DIFF_ADD, WEIGHT_REGULAR),
        Tone::Removed => (PERM_DIFF_DEL, WEIGHT_REGULAR),
    }
}

/// One row of a code line as coloured runs. An empty one keeps its height.
fn code_line(toks: &[Tok]) -> StyledText {
    let (text, runs) = code_runs(toks);
    StyledText::new(text).with_runs(runs)
}

fn code_runs(toks: &[Tok]) -> (String, Vec<TextRun>) {
    let run = |len, t| {
        let (c, weight) = tone(t);
        TextRun {
            len,
            font: gpui::Font {
                weight,
                ..gpui::font(mono_font())
            },
            color: color(c),
            background_color: None,
            underline: None,
            strikethrough: None,
        }
    };
    let toks = || toks.iter().filter(|t| !t.text.is_empty());
    let text: String = toks().map(|t| t.text.as_str()).collect();
    match text.is_empty() {
        true => (" ".into(), vec![run(1, Tone::Plain)]),
        false => (text, toks().map(|t| run(t.text.len(), t.tone)).collect()),
    }
}

/// The code box (menu.js `wtFull`): the lines, Copy at the top right, and when it is long its
/// fade and the "Show all" / "Show less" line.
fn code_box(c: &Code, laid: &Laid, copied: bool, tx: &Tx) -> Div {
    let capped = !c.expanded && laid.long();
    let lines = (c.lines.iter().zip(&laid.code).enumerate()).map(|(i, (l, rows))| {
        let tint = match l.first().map(|t| t.tone) {
            Some(Tone::Added) => Some(PERM_DIFF_ADD_BG),
            Some(Tone::Removed) => Some(PERM_DIFF_DEL_BG),
            _ => None,
        };
        let row = div()
            .flex()
            .items_start()
            .when_some(tint, |d, tint| d.bg(color_a(tint)));
        let row = if c.numbered {
            row.child(
                mono(TYPE_MONO_CODE, TEXT_FAINT)
                    .debug_selector(move || format!("wait-number-{}", i + 1))
                    .line_height(u(WAIT_CODE_LINE))
                    .w(u(26.))
                    .mr(u(12.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(sh(&(i + 1).to_string())),
            )
        } else {
            row
        };
        row.child(
            div()
                .flex_1()
                .min_w_0()
                .children(rows.iter().map(|r| code_line(r))),
        )
    });
    let pre = mono(TYPE_MONO_CODE, TEXT)
        .line_height(u(WAIT_CODE_LINE))
        .pt(u(10.))
        .pb(u(10.))
        .pl(u(14.))
        .pr(u(84.))
        .flex()
        .flex_col()
        .overflow_hidden()
        .children(lines);
    // Capped: its first rows, the last ones under a 40 px fade at its own bottom (menu.css
    // `.full.cap pre::after`).
    let pre = if capped {
        div()
            .relative()
            .child(pre.max_h(u(CAP_ROWS as f32 * WAIT_CODE_LINE + 20.)))
            .child(
                div()
                    .debug_selector(|| "wait-fade".into())
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(u(40.))
                    .bg(gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(color_a(WAIT_CODE << 8), 0.),
                        gpui::linear_color_stop(color(WAIT_CODE), 1.),
                    )),
            )
    } else {
        div().child(pre)
    };
    let (copy_c, copy_label) = if copied {
        (SUCCESS, "Copied")
    } else {
        (TEXT_HINT, "Copy")
    };
    let copy = div()
        .id("wait-copy")
        .debug_selector(|| "wait-copy".into())
        .absolute()
        .top(u(7.))
        .right(u(8.))
        .h(u(24.))
        .px(u(8.))
        .flex()
        .items_center()
        .gap(u(6.))
        .rounded(u(6.))
        .bg(color(WAIT_COPY))
        .border_1()
        .border_color(color(STATUS_RULE))
        .opacity(if copied { 1. } else { 0.75 })
        // Full over the code box; lit under the pointer (`.full:hover .cp`, `.cp:hover`).
        .group(COPY)
        .group_hover(CODE, |d| d.opacity(1.))
        .cursor_pointer()
        .hover(|d| d.bg(color(WAIT_COPY_HOVER)))
        .on_click(tx.on(Click::Key(KeyBtn::Copy)))
        .child(icon(Icon::Copy, u(13.), color(copy_c)).when(!copied, |i| {
            i.group_hover(COPY, |s| s.text_color(color(TEXT)))
        }))
        .child(
            text(11.5, copy_c)
                .when(!copied, |t| {
                    t.group_hover(COPY, |s| s.text_color(color(TEXT)))
                })
                .child(copy_label),
        );
    let mut b = div()
        .relative()
        .group(CODE)
        .rounded(u(8.))
        .bg(color(WAIT_CODE))
        .border_1()
        .border_color(color(STATUS_RULE))
        .overflow_hidden()
        .child(pre.debug_selector(|| "wait-pre".into()))
        .child(copy);
    if folds(c, laid) {
        let label = match (c.change, c.expanded) {
            (true, false) => "Show changes".to_string(),
            (true, true) => "Hide changes".to_string(),
            (false, true) => "Show less".to_string(),
            (false, false) => format!("Show all {} lines", c.lines.len()),
        };
        b = b.child(
            div()
                .id("wait-more")
                .group(MORE)
                .debug_selector(|| "wait-more".into())
                .h(u(32.))
                .px(u(14.))
                .flex()
                .items_center()
                .gap(u(8.))
                .border_t_1()
                .border_color(color(STATUS_RULE))
                .cursor_pointer()
                .on_click(tx.on(Click::Key(KeyBtn::Expand)))
                .child(
                    mono(TYPE_KEYCAP, WAIT_REASON)
                        .font_weight(WEIGHT_SEMIBOLD)
                        .size(u(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(u(4.))
                        .bg(color(WAIT_KBD))
                        .child("e"),
                )
                .child(
                    text(TYPE_META, TEXT_HINT)
                        .group_hover(MORE, |s| s.text_color(color(TEXT_SECONDARY)))
                        .child(label),
                ),
        );
    }
    b
}

/// The countdown's drain: one per scene, keyed by its request and its time left, so a scene
/// drawn mid-second starts its own drain from its own value (no time taken off twice, no snap
/// back at the next tick) and two requests never share one.
pub fn drain_id(c: &Countdown) -> gpui::ElementId {
    gpui::ElementId::NamedInteger(sh(&format!("wait-bar-{}", c.request)), c.left_ms)
}

/// The bar's fill `t` of the way through its drain: from the scene's share of the `full` track
/// to empty, over the time left (menu.js `drain`).
pub fn bar_w(full: f32, fraction: f32, t: f32) -> f32 {
    full * fraction * (1. - t)
}

/// Text at `size` in the UI face that takes its colour from its parent.
fn text_inherit(size: f32) -> Div {
    div()
        .font_family(ui_font())
        .text_size(u(size))
        .line_height(gpui::relative(1.25))
        .whitespace_nowrap()
}

/// A decision button (menu.css `.ch button`): its keycap, then its label; the primary's keycap
/// is the request colour.
fn button(b: &Btn, tx: &Tx) -> AnyElement {
    let go = b.style == BtnStyle::Raised;
    let (cap_bg, cap_c) = if go {
        (MODE_REQUEST, MODE_REQUEST_TEXT)
    } else {
        (WAIT_KBD, WAIT_REASON)
    };
    let cap = mono(TYPE_KEYCAP, cap_c)
        .font_weight(WEIGHT_SEMIBOLD)
        .flex_none()
        .min_w(u(20.))
        .h(u(20.))
        .px(u(5.))
        .mr(u(8.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(5.))
        .bg(color(cap_bg));
    let cap = if b.key == "↵" {
        cap.child(icon(Icon::CornerDownLeft, u(12.), color(cap_c)))
    } else {
        cap.child(sh(&b.key))
    };
    let key = KeyBtn::of(&b.key);
    // What an "always" names can be too long for the row: its end is cut, and the tooltip has all.
    let long = b.key == "a";
    let el = div()
        .id(SharedString::from(format!("wait-btn-{}", b.key)))
        .debug_selector({
            let k = b.key.clone();
            move || format!("wait-btn-{k}")
        })
        .h(u(28.))
        .pl(u(4.))
        .pr(u(10.))
        .flex()
        .map(|d| if long { d.min_w_0() } else { d.flex_none() })
        .items_center()
        .rounded(u(7.))
        .text_color(color(WAIT_MUTED))
        .cursor_pointer()
        .hover(|d| d.bg(color_a(WAIT_TRACK_A)).text_color(color(CREAM)))
        .child(cap)
        // The label takes the button's colour, so it lights with the hover (menu.css 294).
        .child(
            text_inherit(TYPE_MONO_CODE)
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .child(sh(&b.label)),
        )
        .when(long, |d| {
            d.tooltip(text_tip(sh(b.tip.as_ref().unwrap_or(&b.label))))
        });
    // "open thread" sits at the right end (menu.css `.ch button:last-child`; the row puts a
    // spacer before it, see `open_body`).
    let el = if b.key == "↵" { el.mr(u(-10.)) } else { el };
    match key {
        Some(k) => el.on_click(tx.on(Click::Key(k))).into_any_element(),
        None => el.into_any_element(),
    }
}

/// The selected row's body (menu.js `.wr-x`): the bar, then why, the code box, the buttons and
/// the reply box.
fn open_body(o: &WaitOpen, laid: &Laid, sheet_w: f32, ui_: &WaitUi, tx: &Tx) -> Stateful<Div> {
    let bar = o.bar.as_ref().map(|c| {
        let full = sheet_w - 2.;
        let fraction = c.fraction;
        let fill = motion::drain(
            div()
                .debug_selector(|| "wait-bar-fill".into())
                .h_full()
                .bg(color(WAIT_COUNTDOWN)),
            drain_id(c),
            c.left_ms,
            move |el, t| el.w(u(bar_w(full, fraction, t))),
        );
        div()
            .debug_selector(|| "wait-bar".into())
            .h(u(2.))
            .w_full()
            .bg(color_a(WAIT_TRACK_A))
            .child(fill)
    });
    let reason = o.reason.as_ref().map(|r| {
        text(TYPE_WAIT_REASON, WAIT_REASON)
            .debug_selector(|| "wait-reason".into())
            .line_height(u(WAIT_CODE_LINE))
            .whitespace_normal()
            .child(sh(r))
    });
    let reply = o.reply.as_ref().map(|t| {
        let shown = if t.is_empty() {
            text(TYPE_LABEL, TEXT_HINT).child(SharedString::from(format!("Tell {} why", o.agent)))
        } else {
            text(TYPE_LABEL, TEXT).child(sh(t))
        };
        div()
            .debug_selector(|| "wait-reply".into())
            .child(
                div()
                    .min_h(u(38.))
                    .px(u(12.))
                    .py(u(9.))
                    .rounded(u(8.))
                    .bg(color_a(WAIT_REPLY_A))
                    .line_height(u(18.))
                    .child(shown),
            )
            .child(
                mono(11., WAIT_CAPTION)
                    .mt(u(8.))
                    .child("Enter sends and denies · Esc goes back"),
            )
    });
    // A press on a button is for the request it was pressed on.
    let body = div().id(SharedString::from(o.request.clone()));
    body.flex().flex_col().children(bar).child(
        div()
            .pt(u(16.))
            .px(u(20.))
            .pb(u(20.))
            .flex()
            .flex_col()
            .gap(u(16.))
            .children(reason)
            .child(code_box(&o.code, laid, ui_.copied, tx))
            .children((!o.details.is_empty()).then(|| {
                mono(TYPE_MONO_CODE, TEXT_HINT)
                    .debug_selector(|| "wait-details".into())
                    .line_height(u(WAIT_CODE_LINE))
                    .flex()
                    .flex_col()
                    .children(laid.details.iter().map(|r| code_line(r)))
            }))
            .child(
                // A spacer, not `ml_auto`, puts "open thread" at the end: taffy drops a row's
                // gaps when a child has an auto margin (they went to the free space instead).
                div()
                    .flex()
                    .gap(u(8.))
                    .ml(u(-4.))
                    .children(o.buttons.iter().flat_map(|b| {
                        let spacer = (b.key == "↵").then(|| div().flex_1().into_any_element());
                        spacer.into_iter().chain([button(b, tx)])
                    })),
            )
            .children(reply),
    )
}

/// A row's right end: since when it waits, and the time it has left.
fn times(r: &WaitRow, since_c: u32, clock_c: u32) -> impl Iterator<Item = Div> {
    let time = |c: u32, t: &String| mono(TYPE_META, c).flex_none().child(sh(t));
    let since = (r.since.as_ref()).map(|t| time(since_c, t).debug_selector(|| "wait-since".into()));
    let clock = r.clock.as_ref().map(|t| {
        time(clock_c, t)
            .debug_selector(|| "wait-clock".into())
            .min_w(u(36.))
            .flex()
            .justify_end()
    });
    since.into_iter().chain(clock)
}

/// One request row (menu.js `row`); the open one has the accent header and its body.
fn row(
    i: usize,
    r: &WaitRow,
    laid: Option<&Laid>,
    sheet_w: f32,
    ui_: &WaitUi,
    tx: &Tx,
) -> AnyElement {
    let open = r.open.is_some();
    let (glyph_c, place_c, clock_c) = if open {
        (CURSOR_TEXT, WAIT_PLACE_ON_ACCENT, WAIT_LIT)
    } else if r.soon {
        (TEXT_HINT, TEXT_HINT, WAIT_COUNTDOWN)
    } else {
        (TEXT_HINT, TEXT_HINT, WAIT_MUTED)
    };
    let mut head = div()
        .id(("wait-row", i))
        .debug_selector(move || format!("wait-row-{i}"))
        .h(u(WAIT_ROW_H))
        .px(u(20.))
        .flex()
        .items_center()
        .gap(u(14.))
        .cursor_pointer()
        .on_click(tx.on(Click::Row(i)))
        .child(icon(icon_of(r.glyph), u(14.), color(glyph_c)));
    if open {
        head = head.bg(color(ACCENT));
    } else {
        head = head
            .hover(|d| d.bg(color(WAIT_ROW_HOVER)))
            .child(
                mono(TYPE_LABEL, TEXT)
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(sh(&r.text)),
            )
            .children(
                r.tag
                    .as_ref()
                    .map(|t| mono(11.5, TEXT_FAINT).flex_none().child(sh(t))),
            );
    }
    let place = text(TYPE_MONO_CODE, place_c)
        .whitespace_nowrap()
        .mr(u(8.))
        .overflow_hidden()
        .text_ellipsis()
        .child(sh(&r.place));
    let place = if open {
        place.flex_1().min_w_0()
    } else {
        place.flex_none()
    };
    head = head.child(place).children(times(r, place_c, clock_c));
    let mut el = div().flex().flex_col().child(head);
    if i > 0 {
        el = el.border_t_1().border_color(color(ROW_DIVIDER));
    }
    if let (Some(o), Some(laid)) = (&r.open, laid) {
        let body = open_body(o, laid, sheet_w, ui_, tx);
        let divider = if i == 0 { 0. } else { 1. };
        let body_h = (open_h(o, laid, i == 0) - divider - WAIT_ROW_H).max(0.);
        let child = match &ui_.opening {
            Some((id, serial)) if *id == o.request => motion::play(
                div().overflow_hidden().child(body),
                ("wait-open-body", *serial as usize),
                motion::WAIT_OPEN,
                move |d, k| {
                    if k >= 1. {
                        d.opacity(1.)
                    } else {
                        d.max_h(u(body_h * k)).opacity(k)
                    }
                },
            ),
            _ => body.into_any_element(),
        };
        el = el
            .bg(color(WAIT_ROW_OPEN))
            .debug_selector(|| "wait-open".into())
            .child(child);
    }
    el.into_any_element()
}

/// An answered row collapsing out of the list over 520 ms (`ux-menu.css` `.wr.out`). Non-interactive
/// and without the live row's debug selectors so clicks and queries target the new open row.
fn leaving_row(l: &WaitLeaving, laid: Option<&Laid>) -> AnyElement {
    let full_h = match (&l.row.open, laid) {
        (Some(o), Some(laid)) => open_h(o, laid, l.index == 0),
        _ => WAIT_ROW_H + if l.index == 0 { 0. } else { 1. },
    };
    let open = l.row.open.is_some();
    let (glyph_c, place_c, clock_c) = if open {
        (CURSOR_TEXT, WAIT_PLACE_ON_ACCENT, WAIT_LIT)
    } else if l.row.soon {
        (TEXT_HINT, TEXT_HINT, WAIT_COUNTDOWN)
    } else {
        (TEXT_HINT, TEXT_HINT, WAIT_MUTED)
    };
    let mut head = div()
        .h(u(WAIT_ROW_H))
        .px(u(20.))
        .flex()
        .items_center()
        .gap(u(14.))
        .child(icon(icon_of(l.row.glyph), u(14.), color(glyph_c)));
    if open {
        head = head.bg(color(ACCENT));
    } else {
        head = head.child(
            mono(TYPE_LABEL, TEXT)
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(sh(&l.row.text)),
        );
    }
    head = head
        .child(
            text(TYPE_MONO_CODE, place_c)
                .whitespace_nowrap()
                .mr(u(8.))
                .overflow_hidden()
                .text_ellipsis()
                .child(sh(&l.row.place)),
        )
        .children(times(&l.row, place_c, clock_c));
    let mut inner = div().flex().flex_col().h(u(full_h)).child(head);
    if open {
        inner = inner.bg(color(WAIT_ROW_OPEN));
    }
    motion::timeline(
        div()
            .debug_selector(|| "wait-row-leaving".into())
            .overflow_hidden()
            .child(inner),
        ("wait-row-leaving", l.serial as usize),
        motion::WAIT_LEAVE_FOLD.total_ms(),
        move |d, ms| {
            let (o, h) = motion::wait_leave(ms);
            d.max_h(u(full_h * h)).opacity(o)
        },
    )
}

/// The sheet in a `w` x `h` window, with its keys sheet over everything when it is up.
pub fn sheet(
    s: &Waiting,
    (w, h): (f32, f32),
    tx: &Tx,
    ui_: &WaitUi,
    kept: &mut Kept,
    window: &Window,
) -> AnyElement {
    let sheet_w = width(w);
    let mut laid = |r: &WaitRow| (r.open.as_ref()).map(|o| kept.laid(o, sheet_w, window));
    let rows_laid: Vec<_> = s.rows.iter().map(&mut laid).collect();
    let leaving_laid = ui_.leaving.as_ref().and_then(|l| laid(&l.row));
    kept.drop_unused();
    let header = div()
        .h(u(56.))
        .flex_none()
        .px(u(20.))
        .flex()
        .items_center()
        .gap(u(10.))
        .border_b_1()
        .border_color(color(STATUS_RULE))
        .child(text_w(15., TEXT, WEIGHT_MEDIUM).child(sh(&s.title)))
        .children(
            s.count
                .map(|n| mono(TYPE_META, TEXT_FAINT).child(sh(&n.to_string()))),
        )
        // (A spacer, not `ml_auto`: see the buttons in `open_body`.)
        .child(div().flex_1())
        .child(
            div()
                .id("wait-keys")
                .debug_selector(|| "wait-keys".into())
                .flex()
                .items_center()
                .gap(u(6.))
                .cursor_pointer()
                .on_click(tx.on(Click::Key(KeyBtn::Keys)))
                .child(kbd(sh(&s.keys_hint.keys)).soft())
                .child(text(TYPE_META, TEXT_HINT).child(sh(&s.keys_hint.label))),
        );
    let mut items: Vec<AnyElement> = s
        .rows
        .iter()
        .zip(&rows_laid)
        .enumerate()
        .map(|(i, (r, laid))| row(i, r, laid.as_deref(), sheet_w, ui_, tx))
        .collect();
    if let Some(l) = &ui_.leaving {
        let at = l.index.min(items.len());
        items.insert(at, leaving_row(l, leaving_laid.as_deref()));
    }
    let body = div()
        .id("wait-list")
        .track_scroll(&tx.wait_scroll)
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .children(items)
        .children(s.empty.as_ref().filter(|_| ui_.leaving.is_none()).map(|e| {
            text(TYPE_LABEL, TEXT_HINT)
                .debug_selector(|| "wait-empty".into())
                .py(u(40.))
                .flex()
                .justify_center()
                .child(sh(e))
        }));
    let say = ui_.say.as_ref().map(|t| {
        text(TYPE_META, TEXT_HINT)
            .debug_selector(|| "wait-say".into())
            .flex_none()
            .h(u(32.))
            .px(u(20.))
            .flex()
            .items_center()
            .border_t_1()
            .border_color(color(STATUS_RULE))
            .child(sh(t))
    });
    let card = div()
        .debug_selector(|| "wait-sheet".into())
        .w(u(sheet_w))
        .max_h(u((h - 160.).max(WAIT_ROW_H * 2.)))
        .flex()
        .flex_col()
        .rounded(u(12.))
        .bg(color(MENU_CARD))
        .border_1()
        .border_color(color(CONTROL_BORDER))
        .shadow(vec![gpui::BoxShadow {
            color: color_a(WAIT_SHADOW_A),
            offset: gpui::point(gpui::px(0.), gpui::px(24.)),
            blur_radius: gpui::px(60.),
            spread_radius: gpui::px(-12.),
        }])
        .overflow_hidden()
        .occlude()
        .child(header)
        .child(thin_scroll(
            "wait-list-thumb",
            tx.wait_scroll.clone(),
            div().flex_1().min_h_0().flex().flex_col(),
            body,
        ))
        .children(say);
    // `wtPop`: it rises and grows to its place while it fades in.
    let card = motion::play(card, "wait-sheet", motion::WAIT_IN, move |c, t| {
        let k = motion::WAIT_POP_SCALE + (1. - motion::WAIT_POP_SCALE) * t;
        c.relative()
            .top(u((1. - t) * motion::WAIT_POP_RISE))
            .left(u(sheet_w * (1. - k) / 2.))
            .w(u(sheet_w * k))
            .opacity(t)
    });
    let placed = div()
        .absolute()
        .top(u(WAIT_TOP))
        .left(u(((w - sheet_w) / 2.).max(0.)))
        .child(card);
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(placed)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_line_breaks_where_it_fills_inside_words_too() {
        let tok = |text: &str, tone| Tok {
            text: text.into(),
            tone,
        };
        let line = [tok("cargo", Tone::Command), tok(" clippy", Tone::Plain)];
        // What is not ASCII is as wide as two.
        let chars = |text: &str| -> Vec<(usize, f32)> {
            let w = |c: char| if c.is_ascii() { 1. } else { 2. };
            text.char_indices().map(|(i, c)| (i, w(c))).collect()
        };
        assert_eq!(
            split(&line, &breaks(&chars("cargo clippy"), 8.)),
            vec![
                vec![tok("cargo", Tone::Command), tok(" cl", Tone::Plain)],
                vec![tok("ippy", Tone::Plain)],
            ]
        );
        let whole = split(&line, &breaks(&chars("cargo clippy"), 12.));
        assert_eq!(whole, [line.to_vec()]);
        // One that no row has room for gets a row.
        let wide = |room| {
            let text = "a\u{4e00}\u{4e00}b";
            let rows = split(&[tok(text, Tone::Plain)], &breaks(&chars(text), room));
            let text = |r: Vec<Tok>| r.iter().map(|t| t.text.as_str()).collect::<String>();
            rows.into_iter().map(text).collect::<Vec<_>>()
        };
        assert_eq!(wide(4.), ["a\u{4e00}", "\u{4e00}b"]);
        assert_eq!(wide(1.), ["a", "\u{4e00}", "\u{4e00}", "b"]);
        assert_eq!(split(&[], &[]), vec![Vec::<Tok>::new()]);
    }
}
