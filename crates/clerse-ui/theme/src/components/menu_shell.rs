//! Menu additions: the workspace table header whose first column starts at the row icon (menu-1,
//! menu-4), not at the name text like [`table_header`].

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, Bounds, InteractiveElement, IntoElement, ParentElement, PathBuilder, Pixels,
    SharedString, Styled, canvas, div, point, prelude::FluentBuilder, px,
};
use std::{cell::Cell as StdCell, rc::Rc};

/// Like [`table_header`] without the icon spacer: the first column is widened by the icon box and
/// gap (16 + 12 px) so every later column still lines up with [`table_row`].
const LEAD_W: f32 = 16.;

/// Apply a column's sizing to a cell box.
fn sized_cell(c: &Column, d: Div) -> AnyElement {
    let d = match c.width {
        Some(w) => d.w(u(w)).flex_none(),
        None => d.flex_1().min_w_0(),
    };
    let d = if c.align_end {
        d.flex().justify_end()
    } else {
        d
    };
    d.overflow_hidden().into_any_element()
}

/// How a Hub list row looks (menu.css `.cm-tr`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowLook {
    /// The list's cursor: the accent fill, cursor-coloured text.
    pub cursor: bool,
    /// The cursor goes quiet while the sidebar has the keys: the grey pill, not the accent
    /// (menu.css `.sbfoc .cm-tr.cur`).
    pub quiet: bool,
    /// Marked: the grey pill and a 5 px dot at the row's left edge.
    pub marked: bool,
    /// Cut, waiting for its paste: faded.
    pub cut: bool,
}

/// A row's fill (menu.css `.cm-tr`): the accent under the cursor (the pill while the sidebar has
/// the keys), the pill when marked. `.cm-tr.marked` comes after `.cm-tr.cur`, so a marked
/// cursor row keeps the pill; its text and dot stay cursor-coloured. None: no fill.
fn row_fill(look: RowLook) -> Option<u32> {
    match (look.marked, look.cursor) {
        (true, _) => Some(PILL),
        (false, true) if look.quiet => Some(PILL),
        (false, true) => Some(ACCENT),
        (false, false) => None,
    }
}

/// The agent mark's colour at rest and under the pointer (preview `.cm-ag`): lighter than a
/// plain icon and brighter on hover; near-white on the cursor row, where hover changes nothing
/// (`.cm-tr.cur .cm-ag` wins).
fn mark_colors(cursor: bool) -> (u32, Option<u32>) {
    if cursor {
        (AGENT_MARK_ON_ACCENT, None)
    } else {
        (TEXT_SECONDARY, Some(TEXT_PROSE))
    }
}

/// A Hub list row (menu.js `wsRow`): 40 px, the agent mark centred in its 16 px lead, then the
/// cells at their columns' widths (the name medium 13.8, the collection 14, counts and times
/// mono 12, the status pill). `beside`: what stands right of the name (the other agents' pill),
/// which gives way to it; without a name column it is not drawn. The hover fill is the caller's
/// ([`hit`]); a cursor row covers it.
pub fn hub_row(
    look: RowLook,
    lead: Icon,
    mut beside: Option<AnyElement>,
    columns: &[Column],
    cells: Vec<Cell>,
) -> Div {
    use gpui::InteractiveElement;
    let cursor = look.cursor;
    let fg = |c: u32| if cursor { CURSOR_TEXT } else { c };
    let mut r = div()
        .relative()
        .w_full()
        .h(u(40.))
        .flex_none()
        .px(u(14.))
        .flex()
        .items_center()
        .gap(u(12.))
        .border_b_1()
        .border_color(color(ROW_DIVIDER));
    if cursor {
        r = r.border_color(gpui::transparent_black());
    }
    if let Some(fill) = row_fill(look) {
        r = r.rounded(u(8.)).bg(color(fill));
    }
    if look.cut {
        r = r.opacity(CUT_OPACITY);
    }
    if look.marked {
        r = r.child(
            div()
                .absolute()
                .left(u(MARK_DOT_LEFT))
                .top(u((40. - 1. - MARK_DOT) / 2.))
                .size(u(MARK_DOT))
                .rounded_full()
                .bg(color(fg(ACCENT))),
        );
    }
    let (mark, hover) = mark_colors(cursor);
    let mut mark = icon(lead, u(14.), color(mark));
    if let Some(h) = hover {
        mark = mark.hover(move |s| s.text_color(color(h)));
    }
    r = r.child(
        div()
            .w(u(LEAD_W))
            .flex_none()
            .flex()
            .justify_center()
            .child(mark),
    );
    for (c, cell) in columns.iter().zip(cells) {
        let body = match cell {
            Cell::Text(t) if c.strong => text_w(TYPE_TABLE_NAME, fg(TEXT), WEIGHT_MEDIUM)
                .flex()
                .items_center()
                .child(ellipsis(t))
                .children(beside.take()),
            Cell::Text(t) => text(TYPE_TABLE_ROW, fg(TEXT_SECONDARY))
                .flex()
                .items_center()
                .child(ellipsis(t)),
            Cell::Mono(t) => mono(TYPE_META, fg(TEXT_HINT))
                .flex()
                .items_center()
                .child(ellipsis(t)),
            // The pill is never cut short (menu.css `.cm-pill`): the column keeps room for it.
            Cell::Status(d, t) => div().flex().child(
                status_pill(
                    if d == DotState::Waiting {
                        Pill::Waiting
                    } else {
                        Pill::Live
                    },
                    &t,
                    if cursor {
                        PillSize::RowCursor
                    } else {
                        PillSize::Row
                    },
                )
                .debug_selector(|| "ws-pill".into()),
            ),
            Cell::TwoLine(..) | Cell::Empty => div(),
        };
        r = r.child(sized_cell(c, body));
    }
    r
}

/// The Hub list's column names (menu.css `.cm-th`): 36 px over the brighter rule, 12 px hint,
/// 2 px above the first row. The name's cell also spans the rows' mark lead (16 + 12 px), so
/// every later column lines up with [`hub_row`]. The list is not sortable: the names are labels.
pub fn hub_head(columns: &[Column]) -> Div {
    let mut r = div()
        .w_full()
        .h(u(36.))
        .flex_none()
        .mb(u(2.))
        .px(u(14.))
        .flex()
        .items_center()
        .gap(u(12.))
        .border_b_1()
        .border_color(color(STATUS_RULE));
    for (i, c) in columns.iter().enumerate() {
        let d = text(TYPE_META, TEXT_HINT)
            .flex()
            .items_center()
            .overflow_hidden()
            .child(ellipsis(c.name.clone()));
        r = r.child(match c.width {
            Some(w) => d
                .w(u(w + if i == 0 { LEAD_W + 12. } else { 0. }))
                .flex_none(),
            None => d.flex_1().min_w_0(),
        });
    }
    r
}

/// An empty Hub list (menu.css `.cm-empty`): the message, its quieter line, and a button
/// (the caller's, e.g. "New canvas") centred under the column names.
pub fn hub_empty(message: &str, sub: Option<&str>, button: Option<AnyElement>) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    div()
        .w_full()
        .py(u(56.))
        .px(u(24.))
        .flex()
        .flex_col()
        .items_center()
        .gap(u(8.))
        .child(
            text(TYPE_BODY, TEXT_SECONDARY)
                .line_height(gpui::relative(HUB_LINE_HEIGHT))
                .child(sh(message)),
        )
        .children(sub.map(|s| {
            text(TYPE_EMPTY_SUB, TEXT_HINT)
                .line_height(gpui::relative(HUB_LINE_HEIGHT))
                .whitespace_normal() // a reason can be several lines
                .w_full()
                .text_center()
                .mb(u(10.))
                .child(sh(s))
        }))
        .children(button)
}

/// What is wrong, above a Hub list that has rows: the words of [`hub_empty`] in a box, the button at
/// its right.
pub fn hub_notice(message: &str, sub: Option<&str>, button: Option<AnyElement>) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    let line = |size, tint, s: &str| {
        text(size, tint)
            .line_height(gpui::relative(HUB_LINE_HEIGHT))
            .whitespace_normal()
            .child(sh(s))
    };
    div()
        .w_full()
        .py(u(12.))
        .px(u(14.))
        .flex()
        .items_center()
        .gap(u(16.))
        .rounded(u(10.))
        .border_1()
        .border_color(color(STATUS_RULE))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(u(2.))
                .child(line(TYPE_BODY, TEXT, message))
                .children(sub.map(|s| line(TYPE_EMPTY_SUB, TEXT_SECONDARY, s))),
        )
        .children(button.map(|b| div().flex_none().child(b)))
}

/// A one-line text that ends in an ellipsis when its cell is narrower than it.
fn ellipsis(t: impl Into<SharedString>) -> Div {
    div().min_w_0().truncate().child(t.into())
}

/// Top-bar search field: 36 px grey pill, as wide as its box up to 560 (menu top bar).
pub fn top_search(placeholder: &str, key: Option<&str>) -> Div {
    search_bar(search_field_sized(placeholder, key, 560., TYPE_SEARCH_HINT))
        .hover(|s| s.border_color(color(KEYCAP_BORDER)))
}

fn search_bar(d: Div) -> Div {
    d.w_full()
        .max_w(u(560.))
        .h(u(36.))
        .pl(u(12.))
        .pr(u(10.))
        .gap(u(10.))
        .border_color(gpui::transparent_black())
        .min_w_0()
        .overflow_hidden()
}

/// The top bar's search box while the filter is open (menu.js `.cm-sinput`): the text typed in
/// 14 px, the caret after it while it has the keys, or the placeholder "Filter" when empty.
pub fn top_filter(typed: &str, typing: bool) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    let field = div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .children((!typed.is_empty()).then(|| text(TYPE_BODY, TEXT).child(sh(typed))))
        // Like an input's caret the bar takes no room: the placeholder starts under it.
        .children(typing.then(|| {
            div()
                .w(u(0.))
                .flex_none()
                .child(div().w(u(1.5)).h(u(17.)).bg(color(SEARCH_CARET)))
        }))
        // The input's placeholder (Chrome's own grey, #757575): the hint grey is nearest.
        .children(
            typed
                .is_empty()
                .then(|| text(TYPE_BODY, TEXT_HINT).child(sh("Filter"))),
        );
    search_bar(
        div()
            .flex()
            .items_center()
            .cursor_text()
            .rounded(u(10.))
            .bg(color(PILL))
            .border_1()
            .child(icon(Icon::Search, u(15.), color(TEXT_HINT)))
            .child(field),
    )
}

/// The menu dim: the whole window. `alone`: the sheet shows over the canvas, with no Hub behind.
pub fn menu_scrim(alone: bool) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .bg(color_a(if alone { SCRIM_ONLY_A } else { SCRIM_MENU_A }))
}

/// Group header inside a table ("Today 6"): a 38 px band with the rule at its foot.
pub fn menu_group_header(label: &str, count: u32) -> Div {
    div()
        .w_full()
        .h(u(38.))
        .flex_none()
        .pl(u(14.))
        .flex()
        .items_center()
        .gap(u(8.))
        .border_b_1()
        .border_color(color(ROW_DIVIDER))
        .child(text(TYPE_META, TEXT_HINT).child(SharedString::from(label.to_string())))
        .child(mono(TYPE_MONO_TINY, TEXT_FAINT).child(SharedString::from(count.to_string())))
}

/// How a sidebar row is lit: plain, the grey pill (the location, the keyboard's row), or the
/// accent a dragged canvas will drop on (menu.css `.cm-nav.drop>div`: the label takes the cursor
/// text colour, the icon and the count keep theirs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SideLit {
    #[default]
    Off,
    Pill,
    Drop,
}

impl SideLit {
    /// The row's fill, if it has one.
    fn fill(self) -> Option<u32> {
        match self {
            SideLit::Off => None,
            SideLit::Pill => Some(PILL),
            SideLit::Drop => Some(ACCENT),
        }
    }
}

/// What motion does to a labelled sidebar row: the label's and count's opacity (they fade in as
/// the sidebar expands) and how far into its swell a count that just grew is
/// ([`crate::motion::count_bump`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowFx {
    pub ink: f32,
    pub bump: f32,
}

impl Default for RowFx {
    fn default() -> Self {
        Self { ink: 1., bump: 0. }
    }
}

/// Sidebar item: [`side_row`] with the menu mockups' text offset, count position and
/// the folder-closed glyph left to the caller.
pub fn menu_side_row(
    i: Icon,
    label: &str,
    count: Option<u32>,
    alert: bool,
    lit: SideLit,
    fx: RowFx,
) -> Div {
    menu_side_row_lead(
        icon(
            i,
            u(15.),
            color(if lit == SideLit::Pill {
                TEXT
            } else {
                TEXT_HINT
            }),
        ),
        label,
        count,
        alert,
        lit,
        fx,
    )
}

/// A 16 px pill with the count: the sidebar's "needs you" badge (a warm orange, never the accent).
pub fn side_badge(n: u32) -> Div {
    let digits = n.to_string();
    div()
        .h(u(16.))
        .min_w(u(16.))
        .px(u(if digits.len() == 1 { 0. } else { 4.5 }))
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .rounded(u(8.))
        .bg(color(PRIMARY_WARM))
        .child(text_w(10., BADGE_TEXT, WEIGHT_SEMIBOLD).child(SharedString::from(digits)))
}

/// [`menu_side_row`] with any leading element (the Canvas row leads with the clerse mark). A
/// count on an `alert` row is the [`side_badge`]; otherwise grey mono text.
pub fn menu_side_row_lead(
    lead: impl IntoElement,
    label: &str,
    count: Option<u32>,
    alert: bool,
    lit: SideLit,
    fx: RowFx,
) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    let label_color = match lit {
        SideLit::Off => TEXT_SECONDARY,
        SideLit::Pill => TEXT,
        SideLit::Drop => CURSOR_TEXT,
    };
    let mut r = div()
        .w_full()
        .h(u(36.))
        .pl(u(14.))
        .pr(u(11.))
        .flex()
        .items_center()
        .rounded(u(8.))
        .child(lead)
        .child(
            text(TYPE_BODY, label_color)
                .ml(u(13.))
                .opacity(fx.ink)
                .child(sh(label)),
        )
        .child(div().flex_1());
    if let Some(fill) = lit.fill() {
        r = r.bg(color(fill));
    }
    if let Some(n) = count {
        r = r.child(if alert {
            side_badge(n).opacity(fx.ink).into_any_element()
        } else {
            let grow = 1. + (crate::motion::COUNT_BUMP_SCALE - 1.) * fx.bump;
            mono(TYPE_META * grow, TEXT_HINT)
                .text_color(color(TEXT_HINT).blend(color(ACCENT).opacity(fx.bump)))
                .relative()
                .top(u(1.5))
                .opacity(fx.ink)
                .child(sh(&n.to_string()))
                .into_any_element()
        });
    }
    div().w_full().h(u(38.)).flex().items_center().child(r)
}

/// Sidebar section header ("Collections"), 34 px tall, "+" at the mockup's x.
pub fn menu_sidebar_header(label: &str, add: bool) -> Div {
    let d = div()
        .w_full()
        .h(u(29.))
        .pl(u(14.))
        .pr(u(11.))
        .flex()
        .items_center()
        .justify_between()
        .child(text(TYPE_META, TEXT_HINT).child(SharedString::from(label.to_string())));
    if add {
        d.child(icon(Icon::Plus, u(14.), color(TEXT_HINT)))
    } else {
        d
    }
}

/// Sidebar item as an icon only (a narrow window): the row's pill when current, a small accent
/// dot when it needs you.
/// `grow`: how far (0..1) the row's bulge has taken it over: the icon grows (x1.18) and
/// brightens, the badge fades out (the bulge carries it).
pub fn menu_side_icon(i: Icon, count: Option<u32>, alert: bool, lit: SideLit, grow: f32) -> Div {
    let rest = color(if lit == SideLit::Pill {
        TEXT
    } else {
        TEXT_HINT
    });
    menu_side_icon_lead(
        icon(
            i,
            u(15. * (1. + 0.18 * grow)),
            rest.blend(color(TEXT).opacity(grow)),
        ),
        count,
        alert,
        lit,
        grow,
    )
}

/// [`menu_side_icon`] with any leading element. An `alert` with a count is the badge at the
/// icon's top right; without a count, the small dot.
pub fn menu_side_icon_lead(
    lead: impl IntoElement,
    count: Option<u32>,
    alert: bool,
    lit: SideLit,
    grow: f32,
) -> Div {
    let r = div()
        .relative()
        .size(u(44.))
        .h(u(36.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(8.))
        .child(lead)
        .children((alert && grow < 1.).then(|| {
            match count {
                Some(n) => div()
                    .opacity(1. - grow)
                    .absolute()
                    .top(u(2.))
                    .left(u(21.))
                    .child(side_badge(n)),
                None => div()
                    .opacity(1. - grow)
                    .absolute()
                    .top(u(7.))
                    .right(u(9.))
                    .size(u(5.))
                    .rounded_full()
                    .bg(color(ACCENT_TEXT)),
            }
        }));
    let r = match lit.fill() {
        Some(fill) => r.bg(color(fill)),
        None => r,
    };
    div().w_full().h(u(38.)).flex().items_center().child(r)
}

/// A status line's key hint (`.cm-status .h`): its soft keycaps, then what they do.
pub fn menu_key_hint(keys: &str, label: &str) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    div()
        .flex()
        .items_center()
        .gap(u(7.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(6.))
                .children(keys.split_whitespace().map(|k| kbd(sh(k)).soft())),
        )
        .child(
            text(TYPE_META, TEXT_HINT)
                .line_height(gpui::relative(HUB_LINE_HEIGHT))
                .child(sh(label)),
        )
}

/// The canvas rail's vertical "clerse" at the Hub's 16.4 px (menu.css
/// `.cm-sidebar.ic::before`).
pub fn menu_side_wordmark() -> Div {
    div().child(
        gpui::svg()
            .path(crate::icons::WORDMARK_PATH)
            .w(u(16.4))
            .h(u(49.5))
            .text_color(color(TEXT_SECONDARY)),
    )
}

/// Status line (menu mockups): wider gaps between the position, the sort and the hint groups.
/// The caller passes only the hints that fit (`hints` drop from the right); the left texts end
/// in an ellipsis rather than run under them.
pub fn menu_status_line(
    location: &str,
    position: &str,
    sort: &str,
    hints: impl IntoIterator<Item = gpui::AnyElement>,
) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    div()
        .w_full()
        .h(u(36.))
        .flex_none()
        .px(u(20.))
        .flex()
        .items_center()
        .justify_between()
        .border_t_1()
        .border_color(color(STATUS_RULE))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .items_center()
                .gap(u(22.))
                .child(
                    text_w(TYPE_META, TEXT, WEIGHT_MEDIUM)
                        .flex_none()
                        .child(sh(location)),
                )
                .child(text(TYPE_META, TEXT_HINT).flex_none().child(sh(position)))
                .child(
                    text(TYPE_META, TEXT_HINT)
                        .debug_selector(|| "menu-status-extra".into())
                        .min_w_0()
                        .truncate()
                        .child(sh(sort)),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(u(22.))
                .children(hints),
        )
}

/// The sidebar's name field for a new collection (menu.css `.cm-addc` in a 38 px row): a grey
/// pill with an outline, the folder, the name typed so far and the caret, or the placeholder.
pub fn menu_name_field(typed: &str, placeholder: &str) -> Div {
    let sh = |s: &str| SharedString::from(s.to_string());
    let caret = div().w(u(1.5)).h(u(17.)).flex_none().bg(color(ACCENT_TEXT));
    let body = div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .children((!typed.is_empty()).then(|| text(TYPE_BODY, TEXT).child(sh(typed))))
        .child(caret)
        .children(
            typed
                .is_empty()
                .then(|| text(TYPE_BODY, TEXT_HINT).child(sh(placeholder))),
        );
    div().w_full().h(u(38.)).flex().items_center().child(
        div()
            .w_full()
            .h(u(36.))
            .pl(u(14.))
            .pr(u(11.))
            .flex()
            .items_center()
            .gap(u(13.))
            .rounded(u(8.))
            .bg(color(PILL))
            .border_1()
            .border_color(color(KEYCAP_BORDER))
            .child(icon(Icon::FolderClosed, u(15.), color(TEXT_HINT)))
            .child(body),
    )
}

/// The Hub's toast (menu.css `.cm-toast`): one line, 600 13 px, on the window fill with the
/// popout outline and a soft drop. The caller places it (centred, [`TOAST_BOTTOM`] up).
pub fn menu_toast(msg: &str) -> Div {
    text_w(TYPE_LABEL, TEXT, WEIGHT_SEMIBOLD)
        .px(u(14.))
        .py(u(7.))
        .rounded(u(10.))
        .bg(color(WINDOW))
        .border(u(POPOUT_LINE_W))
        .border_color(color(POPOUT_LINE))
        // `BoxShadow` takes `Pixels` only (no rems, so not `u()`); the Hub is never zoomed.
        .shadow(vec![gpui::BoxShadow {
            color: color_a(TOAST_SHADOW_A),
            offset: point(px(0.), px(10.)),
            blur_radius: px(24.),
            spread_radius: px(0.),
        }])
        .child(SharedString::from(msg.to_string()))
}

/// The keyboard focus ring (menu.css `.cm-new.kfoc`): a 2 px gap in the app's dark, then 2 px of
/// the text colour, outside the positioned element it is put in: one with a `border` (design px)
/// and corners of `radius`.
pub fn focus_ring(border: f32, radius: f32) -> [Div; 2] {
    // What an element holds is placed from the inside of its border.
    let ring = |gap| ring(border + gap, 2., radius - border);
    [
        ring(0.).border_color(color(FOCUS_RING_GAP)),
        ring(2.)
            .debug_selector(|| "focus-ring".into())
            .border_color(color(TEXT)),
    ]
}

/// Bulge body height and fillet radius (design px).
pub const BULGE_H: f32 = 52.;
pub const BULGE_FILLET: f32 = 12.;
/// Transparent strip left of the body, as wide as the sidebar's side padding: the element reaches
/// back to the icon's edge, so the pointer never crosses a gap from the icon onto the bulge.
pub const BULGE_LEAD: f32 = 12.;

/// The collapsed sidebar's hover bulge: the sidebar's own dark swelling out over the card from its
/// right edge (x = `BULGE_LEAD` here), `BULGE_H` tall, convex 12 px right corners and concave 12 px fillets
/// where it leaves the edge. The element is `BULGE_H + 2 * BULGE_FILLET` tall: the fillets stick
/// out above and below the body. Shows the label and the count; the caller places it.
/// `width`: the whole element's width while it glides from another row's (None: its own);
/// `ink`: the label's opacity; `natural` gets the element's own width in design px.
pub fn menu_bulge(
    label: &str,
    count: Option<u32>,
    alert: bool,
    width: Option<f32>,
    ink: f32,
    natural: Rc<StdCell<f32>>,
) -> Div {
    let shape = canvas(
        |_, _, _| {},
        |b: Bounds<Pixels>, _, window, _| {
            let k = b.size.height / (BULGE_H + 2. * BULGE_FILLET);
            let (f, r) = (BULGE_FILLET * k, BULGE_FILLET * k);
            let (x0, x1) = (b.origin.x, b.origin.x + b.size.width);
            let (y0, y1) = (b.origin.y + f, b.origin.y + b.size.height - f);
            let mut p = PathBuilder::fill();
            let rad = point(f, f);
            // Left edge up to the top fillet, the fillet, along the top, the convex corner,
            // down the right side, back along the bottom, the lower fillet, and shut.
            p.move_to(point(x0, y0 - f));
            p.arc_to(rad, px(0.), false, false, point(x0 + f, y0));
            p.line_to(point(x1 - r, y0));
            p.arc_to(point(r, r), px(0.), false, true, point(x1, y0 + r));
            p.line_to(point(x1, y1 - r));
            p.arc_to(point(r, r), px(0.), false, true, point(x1 - r, y1));
            p.line_to(point(x0 + f, y1));
            p.arc_to(rad, px(0.), false, false, point(x0, y1 + f));
            p.close();
            if let Ok(path) = p.build() {
                window.paint_path(path, color(MENU_APP));
            }
        },
    )
    .absolute()
    .top_0()
    .bottom_0()
    .right_0()
    .left(u(BULGE_LEAD));
    let sh = |s: &str| SharedString::from(s.to_string());
    // The label's box keeps its own width whatever the element's is, so it can be measured.
    let measure = canvas(
        move |b, window, _| {
            let scale = f32::from(window.rem_size()) / 16.;
            natural.set(f32::from(b.size.width) / scale + BULGE_LEAD);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full();
    div()
        .relative()
        .flex_none()
        .pl(u(BULGE_LEAD))
        .h(u(BULGE_H + 2. * BULGE_FILLET))
        .when_some(width, |d, w| d.w(u(w)))
        .flex()
        .items_center()
        .child(shape)
        .child(
            div()
                .relative()
                .flex_none()
                .pl(u(6.))
                .pr(u(18.))
                .flex()
                .items_center()
                .gap(u(12.))
                .opacity(ink)
                .child(measure)
                .child(text(TYPE_BODY, TEXT).child(sh(label)))
                .children(count.map(|n| {
                    if alert {
                        side_badge(n).into_any_element()
                    } else {
                        mono(TYPE_META, TEXT_HINT)
                            .child(sh(&n.to_string()))
                            .into_any_element()
                    }
                })),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// menu.css `.cm-tr .cm-ag:hover` brightens the mark, but `.cm-tr.cur .cm-ag` wins on the
    /// cursor row: there the pointer leaves it as it is.
    #[test]
    fn the_agent_mark_brightens_under_the_pointer_except_on_the_cursor_row() {
        assert_eq!(mark_colors(false), (TEXT_SECONDARY, Some(TEXT_PROSE)));
        assert_eq!(mark_colors(true), (AGENT_MARK_ON_ACCENT, None));
    }

    /// H4a: a marked row has the pill, under the cursor too (menu.css `.cm-tr.marked` follows
    /// `.cm-tr.cur`); a cut row fades whole, cursor fill and all (`.cm-tr.cut`).
    #[test]
    fn a_marked_row_keeps_the_pill_under_the_cursor_and_a_cut_row_fades() {
        let look = |cursor, quiet, marked, cut| RowLook {
            cursor,
            quiet,
            marked,
            cut,
        };
        assert_eq!(row_fill(look(false, false, false, false)), None);
        assert_eq!(row_fill(look(true, false, false, false)), Some(ACCENT));
        assert_eq!(row_fill(look(true, true, false, false)), Some(PILL));
        assert_eq!(row_fill(look(false, false, true, false)), Some(PILL));
        assert_eq!(row_fill(look(true, false, true, false)), Some(PILL));
        let opacity = |cut| {
            let mut r = hub_row(
                look(true, false, false, cut),
                Icon::AgentClaude,
                None,
                &[],
                vec![],
            );
            gpui::Styled::style(&mut r).opacity
        };
        assert_eq!((opacity(true), opacity(false)), (Some(CUT_OPACITY), None));
    }
}
