use super::shell::icon_of;
use super::{Tx, sh};
use crate::hub::live::{Click, KeyBtn};
use crate::hub::model::*;
use clerse_theme::components::{kbd, mono, text, text_w, thin_scroll};
use clerse_theme::tokens::*;
use clerse_theme::{Icon, icon, motion};
use gpui::{
    AnyElement, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, StyledText, TextRun, div, prelude::FluentBuilder,
};

#[derive(Debug, Clone, PartialEq)]
pub struct WaitLeaving {
    pub index: usize,
    pub row: WaitRow,
    pub serial: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WaitUi {
    pub say: Option<String>,
    pub copied: bool,
    pub opening: Option<(String, u64)>,
    pub leaving: Option<WaitLeaving>,
}

const CODE_CHAR_W: f32 = 7.5;
const CODE_NUMBER_W: f32 = 38.;
const CAP_ROWS: usize = 7;

pub fn width(w: f32) -> f32 {
    WAIT_W.min(w - 48.).max(0.)
}

pub fn code_w(sheet_w: f32) -> f32 {
    sheet_w - 2. - 40. - 2. - 14. - 84.
}

pub fn break_line(line: &[Tok], per: usize) -> Vec<Vec<Tok>> {
    let mut rows = vec![vec![]];
    let mut room = per.max(1);
    for t in line {
        let mut rest = t.text.as_str();
        while !rest.is_empty() {
            if room == 0 {
                rows.push(vec![]);
                room = per.max(1);
            }
            let mut end = 0;
            for c in rest.chars() {
                let columns = if c.is_ascii() { 1 } else { 2 };
                if columns > room {
                    // One that no row has room for still goes on.
                    if end > 0 || room < per {
                        room = 0;
                        break;
                    }
                }
                end += c.len_utf8();
                room = room.saturating_sub(columns);
            }
            let (head, tail) = rest.split_at(end);
            if head.is_empty() {
                continue;
            }
            rows.last_mut().expect("one row at least").push(Tok {
                text: head.into(),
                tone: t.tone,
            });
            rest = tail;
        }
    }
    rows
}

fn per_row(c: &Code, w: f32) -> usize {
    let number = if c.numbered { CODE_NUMBER_W } else { 0. };
    ((w - number) / CODE_CHAR_W).floor().max(1.) as usize
}

pub fn code_rows(c: &Code, w: f32) -> usize {
    let per = per_row(c, w);
    c.lines.iter().map(|l| break_line(l, per).len()).sum()
}

pub fn long(c: &Code, w: f32) -> bool {
    code_rows(c, w) > CAP_ROWS
}

fn detail_rows(o: &WaitOpen, sheet_w: f32) -> Vec<Vec<Tok>> {
    let per = ((sheet_w - 2. - 40.) / CODE_CHAR_W).floor().max(1.) as usize;
    let line = |d: &String| {
        let tok = Tok {
            text: d.clone(),
            tone: Tone::Dim,
        };
        break_line(&[tok], per)
    };
    o.details.iter().flat_map(line).collect()
}

fn reason_rows(reason: &str, sheet_w: f32) -> usize {
    let per = ((sheet_w - 2. - 40.) / (TYPE_WAIT_REASON * 0.5)).max(1.) as usize;
    (reason.lines())
        .map(|l| l.chars().count().div_ceil(per).max(1))
        .sum()
}

fn folds(c: &Code, w: f32) -> bool {
    c.change || long(c, w)
}

pub fn open_h(o: &WaitOpen, sheet_w: f32, first: bool) -> f32 {
    let w = code_w(sheet_w);
    let rows = if o.code.expanded || !long(&o.code, w) {
        code_rows(&o.code, w)
    } else {
        CAP_ROWS
    };
    let more = if folds(&o.code, w) { 32. } else { 0. };
    let code = rows as f32 * WAIT_CODE_LINE + 20. + 2. + more;
    let divider = if first { 0. } else { 1. };
    let bar = if o.bar.is_some() { 2. } else { 0. };
    let reason = o.reason.as_ref().map_or(0., |r| {
        reason_rows(r, sheet_w) as f32 * WAIT_CODE_LINE + 16.
    });
    let reply = o.reply.as_ref().map_or(0., |_| 16. + 38. + 8. + 14.);
    let details = match detail_rows(o, sheet_w).len() {
        0 => 0.,
        n => 16. + n as f32 * WAIT_CODE_LINE,
    };
    divider + WAIT_ROW_H + bar + 16. + reason + code + details + 16. + 28. + reply + 20.
}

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
        // Geist Mono has no italic face.
        Tone::Comment => (WAIT_COMMENT, WEIGHT_REGULAR),
        Tone::Op => (WAIT_COUNTDOWN, WEIGHT_REGULAR),
        Tone::Dim => (TEXT_HINT, WEIGHT_REGULAR),
        Tone::Lit => (WAIT_LIT, WEIGHT_REGULAR),
        Tone::Added => (PERM_DIFF_ADD, WEIGHT_REGULAR),
        Tone::Removed => (PERM_DIFF_DEL, WEIGHT_REGULAR),
    }
}

fn code_line(toks: &[Tok]) -> StyledText {
    let mut whole = String::new();
    let mut runs = vec![];
    for t in toks.iter().filter(|t| !t.text.is_empty()) {
        whole.push_str(&t.text);
        let (c, weight) = tone(t.tone);
        runs.push(TextRun {
            len: t.text.len(),
            font: gpui::Font {
                weight,
                ..gpui::font(mono_font())
            },
            color: color(c),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    if whole.is_empty() {
        whole.push(' ');
        runs.push(TextRun {
            len: 1,
            font: gpui::font(mono_font()),
            color: color(TEXT),
            background_color: None,
            underline: None,
            strikethrough: None,
        });
    }
    StyledText::new(whole).with_runs(runs)
}

fn code_box(c: &Code, sheet_w: f32, copied: bool, tx: &Tx) -> Div {
    let capped = !c.expanded && long(c, code_w(sheet_w));
    let per = per_row(c, code_w(sheet_w));
    let lines = c.lines.iter().enumerate().map(|(i, l)| {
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
                .children(break_line(l, per).iter().map(|r| code_line(r))),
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
    if folds(c, code_w(sheet_w)) {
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

pub fn drain_id(c: &Countdown) -> gpui::ElementId {
    gpui::ElementId::NamedInteger(sh(&format!("wait-bar-{}", c.request)), c.left_ms)
}

pub fn bar_w(full: f32, fraction: f32, t: f32) -> f32 {
    full * fraction * (1. - t)
}

fn text_inherit(size: f32) -> Div {
    div()
        .font_family(ui_font())
        .text_size(u(size))
        .line_height(gpui::relative(1.25))
        .whitespace_nowrap()
}

fn button(b: &Btn, tx: &Tx) -> AnyElement {
    let go = b.style == BtnStyle::Raised;
    let (cap_bg, cap_c) = if go {
        (MODE_REQUEST, MODE_REQUEST_TEXT)
    } else {
        (WAIT_KBD, WAIT_REASON)
    };
    let cap = mono(TYPE_KEYCAP, cap_c)
        .font_weight(WEIGHT_SEMIBOLD)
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
        .flex_none()
        .items_center()
        .rounded(u(7.))
        .text_color(color(WAIT_MUTED))
        .cursor_pointer()
        .hover(|d| d.bg(color_a(WAIT_TRACK_A)).text_color(color(CREAM)))
        .child(cap)
        .child(text_inherit(TYPE_MONO_CODE).child(sh(&b.label)));
    let el = if b.key == "↵" { el.mr(u(-10.)) } else { el };
    match key {
        Some(k) => el.on_click(tx.on(Click::Key(k))).into_any_element(),
        None => el.into_any_element(),
    }
}

fn open_body(o: &WaitOpen, sheet_w: f32, ui_: &WaitUi, tx: &Tx) -> Div {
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
    div().flex().flex_col().children(bar).child(
        div()
            .pt(u(16.))
            .px(u(20.))
            .pb(u(20.))
            .flex()
            .flex_col()
            .gap(u(16.))
            .children(reason)
            .child(code_box(&o.code, sheet_w, ui_.copied, tx))
            .children((!o.details.is_empty()).then(|| {
                mono(TYPE_MONO_CODE, TEXT_HINT)
                    .debug_selector(|| "wait-details".into())
                    .line_height(u(WAIT_CODE_LINE))
                    .flex()
                    .flex_col()
                    .children(detail_rows(o, sheet_w).iter().map(|r| code_line(r)))
            }))
            .child(
                // taffy 0.9.0 drops the gaps of a row that holds an auto margin
                // (`distribute_remaining_free_space`): a spacer instead of `ml_auto`.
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

fn row(i: usize, r: &WaitRow, sheet_w: f32, ui_: &WaitUi, tx: &Tx) -> AnyElement {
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
    head = head.child(place).child(
        mono(TYPE_META, clock_c)
            .min_w(u(36.))
            .flex_none()
            .flex()
            .justify_end()
            .child(sh(&r.clock)),
    );
    let mut el = div().flex().flex_col().child(head);
    if i > 0 {
        el = el.border_t_1().border_color(color(ROW_DIVIDER));
    }
    if let Some(o) = &r.open {
        let body = open_body(o, sheet_w, ui_, tx);
        let divider = if i == 0 { 0. } else { 1. };
        let body_h = (open_h(o, sheet_w, i == 0) - divider - WAIT_ROW_H).max(0.);
        let req_id = o.bar.as_ref().map(|c| c.request.as_str());
        let child = match (&ui_.opening, req_id) {
            (Some((id, serial)), Some(cur)) if id == cur => motion::play(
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

fn leaving_row(l: &WaitLeaving, sheet_w: f32) -> AnyElement {
    let full_h = match &l.row.open {
        Some(o) => open_h(o, sheet_w, l.index == 0),
        None => WAIT_ROW_H + if l.index == 0 { 0. } else { 1. },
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
        .child(
            mono(TYPE_META, clock_c)
                .min_w(u(36.))
                .flex_none()
                .flex()
                .justify_end()
                .child(sh(&l.row.clock)),
        );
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

pub fn sheet(s: &Waiting, (w, h): (f32, f32), tx: &Tx, ui_: &WaitUi) -> AnyElement {
    let sheet_w = width(w);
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
        // A spacer, not `ml_auto`: see `open_body`.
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
        .enumerate()
        .map(|(i, r)| row(i, r, sheet_w, ui_, tx))
        .collect();
    if let Some(l) = &ui_.leaving {
        let at = l.index.min(items.len());
        items.insert(at, leaving_row(l, sheet_w));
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
        assert_eq!(
            break_line(&line, 8),
            vec![
                vec![tok("cargo", Tone::Command), tok(" cl", Tone::Plain)],
                vec![tok("ippy", Tone::Plain)],
            ]
        );
        assert_eq!(break_line(&line, 12).len(), 1);
        let wide = |per| {
            let rows = break_line(&[tok("a\u{4e00}\u{4e00}b", Tone::Plain)], per);
            let text = |r: Vec<Tok>| r.iter().map(|t| t.text.as_str()).collect::<String>();
            rows.into_iter().map(text).collect::<Vec<_>>()
        };
        assert_eq!(wide(4), ["a\u{4e00}", "\u{4e00}b"]);
        assert_eq!(wide(1), ["a", "\u{4e00}", "\u{4e00}", "b"]);
        assert_eq!(break_line(&[], 8), vec![Vec::<Tok>::new()]);
    }
}
