//! One canvas window: an entity per scene window (keyed by `WinId` in the workbench), so its
//! scroll state survives scene changes. Draws the scene's `Win` with the theme components and
//! records line anchors (probes) during prepaint.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use clerse_theme::{
    Icon,
    components::{self as ui, AttachKind, ButtonKind, DotState, FullComposer, StackTab, TabLead},
    tokens::*,
};
use gpui::{
    AnyElement, Bounds, Context, Entity, EventEmitter, IntoElement, MouseButton, Pixels, Render,
    ScrollHandle, SharedString, Window, canvas, div, point, prelude::*, px,
};

use super::canvas::{ZoomScope, scale_of};
use super::input::TextInput;
use crate::scene::{Body, Composer, DiffKind, Dot, Item, Span, Win, WinId, WinKind};
use crate::select::{OptionRole, WinView, option_role};

/// Where a line can attach, recorded in screen space each frame.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Anchor {
    /// A message that a branch leaves from: its bounds (the line uses the top).
    Msg(WinId, usize),
    /// A margin attachment button: (window, item, attachment index).
    Icon(WinId, usize, usize),
    /// The visible scroll area of a window (outside the scroll container): the clamp rect.
    Body(WinId),
}

/// Screen-space bounds of every probe painted this frame. Cleared by the workbench each render.
pub type Anchors = Rc<RefCell<HashMap<Anchor, Bounds<Pixels>>>>;

/// Below this zoom a window body is one painted element of grey bars (PLAN §3 perf).
pub const LOD_ZOOM: f32 = 0.6;

/// The selected window's message column is its width minus this: 20 px left padding plus the
/// margin-icon gutter (11 gap + 26 icon + ~22 to the edge). canvas-1 511 → 432, canvas-4 599 → 520.
const GUTTER: f32 = 79.;

/// An invisible element filling its parent that records the parent's screen bounds in prepaint.
fn probe(anchors: &Anchors, key: Anchor) -> impl IntoElement {
    let anchors = anchors.clone();
    canvas(
        move |b, _, _| {
            anchors.borrow_mut().insert(key, b);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Mouse-down on a window asks the workbench to select it.
pub struct SelectWindow(pub WinId);

pub struct ThreadWindow {
    pub win: Win,
    pub selected: bool,
    /// Message cursor (j/k), drawn as a light grey marker. Never orange (PLAN D5).
    pub cursor: Option<usize>,
    /// The live text input, only on the window with the full composer.
    pub input: Option<Entity<TextInput>>,
    /// Items a line leaves from without a margin icon (they get a probe).
    pub anchored: Vec<usize>,
    /// Other members of this window's stack, back to front (only their tabs show).
    pub stack_back: Vec<Win>,
    pub scroll: ScrollHandle,
    anchors: Anchors,
    /// Streaming windows stick to the bottom until the user scrolls them.
    pub follow_tail: bool,
    laid_out: bool,
}

impl EventEmitter<SelectWindow> for ThreadWindow {}

impl ThreadWindow {
    /// Take the workbench's view of this window.
    pub fn apply(&mut self, v: WinView, selected: bool, cursor: Option<usize>) {
        self.win = v.win;
        self.anchored = v.anchored;
        self.stack_back = v.stack_back;
        self.selected = selected;
        self.cursor = cursor;
    }
    /// Drawn below the LOD threshold (one painted element instead of items).
    pub fn lod(&self, canvas_zoom: f32) -> bool {
        canvas_zoom * self.win.scale < LOD_ZOOM
    }
}

impl ThreadWindow {
    pub fn new(win: Win, anchors: Anchors) -> Self {
        let follow_tail = streaming(&win.body) || win.scroll_end;
        ThreadWindow {
            win,
            selected: false,
            cursor: None,
            input: None,
            anchored: vec![],
            stack_back: vec![],
            scroll: ScrollHandle::new(),
            anchors,
            follow_tail,
            laid_out: false,
        }
    }
}

/// The last item is still being written (the mockup's Per-tool window starts mid-scroll because
/// of this: the view follows the tail like a terminal).
fn streaming(b: &Body) -> bool {
    match b {
        Body::Thread { items, .. } => matches!(
            items.last(),
            Some(Item::Assistant {
                streaming: true,
                ..
            })
        ),
        Body::Summary { streaming, .. } => *streaming,
        _ => false,
    }
}

pub fn dot_state(d: Dot) -> DotState {
    match d {
        Dot::None => DotState::None,
        Dot::Waiting => DotState::Waiting,
        Dot::Running => DotState::Running,
        Dot::Idle => DotState::Idle,
        Dot::Done => DotState::Done,
    }
}

fn kind_icon(k: WinKind) -> Option<Icon> {
    match k {
        WinKind::Thread => None,
        WinKind::Diff => Some(Icon::Diff),
        WinKind::Terminal => Some(Icon::SquareTerminal),
        WinKind::File => Some(Icon::FolderTree),
        WinKind::Pdf => Some(Icon::File),
        WinKind::Note => Some(Icon::StickyNote),
    }
}

fn lead(w: &Win) -> TabLead {
    match kind_icon(w.kind) {
        Some(i) => TabLead::Icon(i),
        None => TabLead::Dot(dot_state(w.dot)),
    }
}

fn attach_kind(k: WinKind) -> AttachKind {
    match k {
        WinKind::Diff => AttachKind::Diff,
        WinKind::Terminal => AttachKind::Terminal,
        _ => AttachKind::File,
    }
}

fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

fn prose(size: f32, spans: &[Span], streaming: bool) -> ui::Prose {
    let mut p = ui::prose(size);
    for s in spans {
        p = if s.code {
            p.code(s.text.clone())
        } else {
            p.text(s.text.clone())
        };
    }
    p.caret(streaming)
}

fn diff_lines(v: &[crate::scene::DiffLine]) -> Vec<ui::DiffLine> {
    v.iter()
        .map(|l| {
            let k = match l.kind {
                DiffKind::Added => ui::DiffKind::Added,
                DiffKind::Removed => ui::DiffKind::Removed,
                DiffKind::Context => ui::DiffKind::Context,
            };
            ui::diff_line(l.number, l.text.clone(), k)
        })
        .collect()
}

/// Rough text lines per item, for the LOD bars.
fn bar_rows(items: &[Item], chars_per_line: usize) -> Vec<(usize, bool)> {
    items
        .iter()
        .map(|it| match it {
            Item::User(s) => (plain(s).len() / chars_per_line + 1, true),
            Item::Assistant { spans, .. } => (plain(spans).len() / chars_per_line + 1, false),
            Item::ToolLine { .. } => (1, false),
            Item::Permission(_) => (4, true),
        })
        .collect()
}

/// Low-zoom body: ONE element painting grey bars as quads instead of laying out text.
fn lod_body(rows: Vec<(usize, bool)>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, _, w, _| {
            let z = scale_of(w);
            let (x, mut y) = (b.left() + px(18. * z), b.top() + px(16. * z));
            let full = b.size.width - px(40. * z);
            for (lines, user) in &rows {
                for l in 0..*lines {
                    if y > b.bottom() - px(12. * z) {
                        return;
                    }
                    let wdt = if l + 1 == *lines { full * 0.55 } else { full };
                    let bar = Bounds::new(point(x, y), gpui::size(wdt, px(10. * z)));
                    let c = if *user { TAG_FILL } else { WINDOW_RAISED };
                    w.paint_quad(gpui::fill(bar, color(c)).corner_radii(px(4. * z)));
                    y += px(21. * z);
                }
                y += px(14. * z);
            }
        },
    )
    .size_full()
}

impl ThreadWindow {
    /// One thread item, with its probe, cursor marker and margin buttons. `big`: main-thread
    /// type; `column`: the message column width when attachments hang in a margin beside it.
    fn item(&self, i: usize, it: &Item, big: bool, column: Option<f32>) -> AnyElement {
        let id = self.win.id;
        let size = if big { TYPE_BODY } else { TYPE_SMALL_WINDOW };
        let mut attachments: &[crate::scene::Attachment] = &[];
        let content: AnyElement = match it {
            Item::User(spans) => {
                ui::bubble_with(prose(size, spans, false).color(TEXT), size).into_any_element()
            }
            Item::Assistant {
                spans,
                attachments: a,
                streaming,
            } => {
                attachments = a;
                prose(size, spans, *streaming).into_any_element()
            }
            Item::ToolLine { verb, target, stat } => {
                ui::tool_line(verb, target, stat.as_deref().unwrap_or("")).into_any_element()
            }
            Item::Permission(p) => {
                let options = p
                    .options
                    .iter()
                    .map(|o| ui::PermOption {
                        key: o.key.clone().into(),
                        label: o.label.clone().into(),
                        kind: match option_role(o) {
                            OptionRole::Primary => ButtonKind::Warm,
                            OptionRole::Secondary => ButtonKind::Secondary,
                            OptionRole::Deny => ButtonKind::Ghost,
                        },
                        muted: false,
                    })
                    .collect();
                ui::permission_card(
                    &p.title,
                    &p.command,
                    &format!("{} s left", p.seconds_left),
                    options,
                )
                .into_any_element()
            }
        };
        let mut main = div().relative().child(content);
        main = match column {
            Some(c) => main.w(u(c)).flex_none(),
            None => main.flex_1().min_w_0(),
        };
        if self.anchored.contains(&i) {
            // Covers the first text line: branch lines leave level with its middle (canvas-1).
            main = main.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(u(size * PROSE_LINE))
                    .child(probe(&self.anchors, Anchor::Msg(id, i))),
            );
        }
        if self.cursor == Some(i) {
            main = main.child(
                div()
                    .absolute()
                    .left(u(if big { -11. } else { -9. }))
                    .top(u(3.))
                    .bottom(u(3.))
                    .w(u(2.))
                    .rounded_full()
                    .bg(color(TEXT_HINT)),
            );
        }
        let row = div().relative().w_full().flex().items_start().child(main);
        if attachments.is_empty() {
            return row.into_any_element();
        }
        // In the selected window the margin buttons hang beside the message without changing its
        // height (canvas-1); small windows have no margin column, so there they take space.
        let icons = div().flex().flex_col().gap(u(ATTACH_GAP));
        let n = attachments.len() as f32;
        let (icons, row) = match column {
            // The margin icons hang beside the message but still count for the scroll height
            // (canvas-4: the last message's icons reach below its text).
            Some(c) => (
                icons.absolute().top_0().left(u(c + 11.)),
                row.min_h(u(n * ATTACH_SIZE + (n - 1.) * ATTACH_GAP)),
            ),
            None => (icons.flex_none().ml(u(11.)), row),
        };
        let buttons = attachments.iter().enumerate().map(|(k, a)| {
            div()
                .relative()
                .child(ui::attach_button(attach_kind(a.kind), a.active))
                .child(probe(&self.anchors, Anchor::Icon(id, i, k)))
        });
        row.child(icons.children(buttons)).into_any_element()
    }

    /// The scroll container holding `children`, with the Body clamp probe outside it.
    fn scroll_area(&self, children: Vec<AnyElement>, big: bool) -> gpui::Div {
        let id = self.win.id;
        let list = div()
            .id(("scroll", id as usize))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col();
        let list = if big {
            list.gap(u(17.)).pl(u(20.)).pr(u(18.)).pt(u(6.)).pb(u(4.))
        } else {
            // Small windows keep a lane free on the right (canvas-1 text stops 44 px short).
            list.gap(u(12.)).pl(u(15.)).pr(u(44.)).pt(u(12.)).pb(u(12.))
        };
        div()
            .relative()
            .child(probe(&self.anchors, Anchor::Body(id)))
            .child(list.children(children))
    }

    fn thread_body(&self, items: &[Item], composer: &Composer, lod: bool) -> AnyElement {
        let full = matches!(composer, Composer::Full { .. });
        // The front window of a stack reads at main-thread size too (canvas-2).
        let big = full || !self.stack_back.is_empty();
        let column = full.then(|| (self.win.rect.w / self.win.scale - GUTTER).max(40.));
        let content: Vec<AnyElement> = if lod {
            vec![lod_body(bar_rows(items, if big { 60 } else { 90 })).into_any_element()]
        } else {
            items
                .iter()
                .enumerate()
                .map(|(i, it)| self.item(i, it, big, column))
                .collect()
        };
        match composer {
            Composer::Full {
                branch,
                placeholder,
                mode,
                continue_selected,
                context_tokens,
                context_fill,
                model,
            } => {
                let slot: AnyElement = match &self.input {
                    Some(i) => i.clone().into_any_element(),
                    None => ui::text(TYPE_BODY, TEXT_HINT)
                        .child(SharedString::from(placeholder.clone()))
                        .into_any_element(),
                };
                let state = FullComposer {
                    branch: branch.clone().into(),
                    mode: mode.clone().into(),
                    branch_selected: !continue_selected,
                    context_filled: (context_fill.clamp(0., 1.) * 10.).round() as usize,
                    context_label: context_tokens.clone().into(),
                    model: model.clone().into(),
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .pb(u(15.))
                    .child(self.scroll_area(content, true).flex_1().min_h_0())
                    .child(div().px(u(15.)).child(ui::Composer::full(slot, state)))
                    .into_any_element()
            }
            Composer::Compact { placeholder } => {
                let (reserve, inset) = if big { (66., 15.) } else { (47., 10.) };
                let size = if big { TYPE_BODY } else { TYPE_SMALL_WINDOW };
                let mut c = ui::Composer::compact(
                    ui::text(size, TEXT_HINT).child(SharedString::from(placeholder.clone())),
                );
                if big {
                    c = c.large();
                }
                div()
                    .size_full()
                    .relative()
                    .child(
                        self.scroll_area(content, big)
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bottom(u(reserve)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(u(inset))
                            .right(u(inset))
                            .bottom(u(if big { 12. } else { 9. }))
                            .child(c),
                    )
                    .into_any_element()
            }
        }
    }

    fn body(&self, lod: bool) -> AnyElement {
        match &self.win.body {
            Body::Thread { items, composer } => self.thread_body(items, composer, lod),
            Body::Diff { before, after } => {
                ui::diff_block(diff_lines(before), diff_lines(after)).into_any_element()
            }
            Body::Terminal { lines, footer } => {
                let rows = lines.iter().map(|l| {
                    ui::mono(TYPE_MONO_DIFF, TEXT_SECONDARY)
                        .child(SharedString::from(l.replace(' ', "\u{a0}")))
                        .into_any_element()
                });
                let mut v: Vec<AnyElement> = rows.collect();
                if let Some(f) = footer {
                    v.push(
                        ui::mono(TYPE_MONO_TINY, TEXT_HINT)
                            .mt(u(6.))
                            .child(SharedString::from(f.clone()))
                            .into_any_element(),
                    );
                }
                self.scroll_area(v, false).size_full().into_any_element()
            }
            Body::Summary {
                spans,
                streaming,
                meta,
                note,
                added,
                removed,
            } => {
                let mut footer =
                    div().flex().items_center().gap(u(13.)).child(
                        ui::text(TYPE_META, TEXT_HINT).child(SharedString::from(meta.clone())),
                    );
                if let Some(n) = note {
                    footer = footer
                        .child(ui::text(TYPE_META, TEXT_HINT).child(SharedString::from(n.clone())));
                }
                if let Some(a) = added {
                    footer = footer
                        .child(ui::mono(TYPE_META, SUCCESS).child(SharedString::from(a.clone())));
                }
                if let Some(r) = removed {
                    footer = footer
                        .child(ui::mono(TYPE_META, DANGER).child(SharedString::from(r.clone())));
                }
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .px(u(15.))
                    .pt(u(12.))
                    .pb(u(12.))
                    .gap(u(10.))
                    // Board cards: plain mono for code, secondary text (canvas-3).
                    .child(
                        div().flex_1().min_h_0().overflow_hidden().child(
                            prose(TYPE_LABEL, spans, *streaming)
                                .plain_code()
                                .color(TEXT_SECONDARY),
                        ),
                    )
                    .child(footer)
                    .into_any_element()
            }
            Body::Empty => div().into_any_element(),
        }
    }
}

impl Render for ThreadWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Rendered inside the canvas zoom scope; the window's own scale applies below.
        let zoom = scale_of(window);
        let lod = self.lod(zoom);
        let id = self.win.id;
        let k = zoom * self.win.scale;

        // Follow the tail: the first frame has no layout yet, so ask for one more.
        let max = self.scroll.max_offset().height;
        if self.follow_tail && max > px(0.) {
            self.scroll.set_offset(point(px(0.), -max));
        }
        if !self.laid_out {
            self.laid_out = true;
            cx.on_next_frame(window, |_, _, cx| cx.notify());
        }

        let outer = div()
            .id(("win", id as usize))
            .size_full()
            .relative()
            .when(self.win.dimmed, |d| d.opacity(DIM_OPACITY))
            // Wheel over a window scrolls only its body: the scroll div does not stop
            // propagation (gpui div.rs:2417), so stop it here, above the body. The body has
            // already scrolled (bubble phase), so back at the bottom re-arms follow-tail.
            .on_scroll_wheel(cx.listener(|t, _, _, cx| {
                let max = t.scroll.max_offset().height;
                t.follow_tail = t.scroll.offset().y <= -max + px(1.);
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(SelectWindow(id));
                }),
            );

        // The window's content scale nests inside the canvas zoom (rem override).
        let scaled = |e: AnyElement| -> AnyElement {
            if self.win.scale == 1. {
                e
            } else {
                ZoomScope {
                    scale: self.win.scale,
                    child: Some(e),
                }
                .into_any_element()
            }
        };
        let w = &self.win;
        if w.folded {
            return outer.child(scaled(
                ui::folded(lead(w), &w.title, w.meta.as_deref().unwrap_or("")).into_any_element(),
            ));
        }
        let body = self.body(lod);

        if !self.stack_back.is_empty() {
            let tab = |w: &Win| StackTab {
                lead: lead(w),
                title: w.title.clone().into(),
                meta: w.meta.clone().map(Into::into),
            };
            let mut tabs: Vec<StackTab> = self.stack_back.iter().map(tab).collect();
            tabs.push(tab(w));
            // The stack's front body is absolutely placed without a bottom, so give its content
            // the height left under the tabs.
            let top = self.stack_back.first().map_or(w.rect.y, |b| b.rect.y);
            let left = (w.rect.y + w.rect.h - top) / w.scale
                - TAB_STACK
                - STACK_STEP * self.stack_back.len() as f32;
            let stack = ui::tab_stack(tabs).child(div().h(u(left.max(0.))).child(body));
            return outer.child(scaled(stack.into_any_element()));
        }

        let tab_h = if self.selected {
            TAB_SELECTED
        } else {
            TAB_WINDOW
        };
        let mut frame = ui::window_frame(self.selected, w.title.clone()).id(("frame", id as usize));
        frame = match lead(w) {
            TabLead::Icon(i) => frame.icon(i),
            TabLead::Dot(d) => frame.dot(d),
        };
        if let Some(m) = &w.meta {
            frame = frame.meta(m.clone());
        }
        // Scrollbar thumb from the scroll handle (one frame late; fine for a thumb), as fractions
        // of the body under the tab: the scroll viewport's share of it, inset 6 px at each end.
        let b = f32::from(self.scroll.bounds().size.height);
        let body_px = w.rect.h * zoom - tab_h * k;
        if max > px(0.) && b > 0. && body_px > 0. {
            let content = b + f32::from(max);
            let inset = 6. * k / body_px;
            let r = (b / body_px - 2. * inset).max(0.);
            let off = -f32::from(self.scroll.offset().y);
            frame = frame.scrolled(inset + r * off / content, r * b / content);
        }
        outer.child(scaled(frame.child(body).into_any_element()))
    }
}
