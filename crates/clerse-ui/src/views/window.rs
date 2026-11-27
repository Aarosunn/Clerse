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

use super::input::TextInput;
use crate::scene::{Body, Composer, DiffKind, Dot, Item, Span, Win, WinId, WinKind};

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

/// Messages of the selected window sit in a column this wide; attachment buttons go right of it.
const COLUMN: f32 = 432.;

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
    /// Items a branch line leaves from (they get a probe).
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
    pub fn new(win: Win, anchors: Anchors) -> Self {
        let follow_tail = streaming(&win.body);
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
        WinKind::File => Some(Icon::ListTree),
        WinKind::Pdf => Some(Icon::FileText),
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
    // ponytail: the writing cursor is a bar glyph in the text colour run; a painted 1.5 px bar
    // needs a Prose API for trailing elements.
    if streaming { p.text("|") } else { p }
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
            let z = f32::from(w.rem_size()) / 16.;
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
    /// One thread item, with its probe, cursor marker and margin buttons.
    fn item(&self, i: usize, it: &Item, full: bool) -> AnyElement {
        let id = self.win.id;
        let size = if full { TYPE_BODY } else { TYPE_SMALL_WINDOW };
        let mut attachments: &[crate::scene::Attachment] = &[];
        let content: AnyElement = match it {
            Item::User(spans) => {
                let b = ui::bubble(&plain(spans), size);
                b.into_any_element()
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
                let n = p.options.len();
                let options = p
                    .options
                    .iter()
                    .enumerate()
                    .map(|(k, o)| ui::PermOption {
                        key: o.key.clone().into(),
                        label: o.label.clone().into(),
                        kind: if o.primary {
                            ButtonKind::Warm
                        } else if k + 1 == n {
                            ButtonKind::Ghost
                        } else {
                            ButtonKind::Secondary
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
        main = if full {
            main.w(u(COLUMN)).flex_none()
        } else {
            main.flex_1().min_w_0()
        };
        if self.anchored.contains(&i) {
            // Covers the first text line: branch lines leave level with its middle (canvas-1).
            main = main.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(u(size * 1.62))
                    .child(probe(&self.anchors, Anchor::Msg(id, i))),
            );
        }
        if self.cursor == Some(i) {
            main = main.child(
                div()
                    .absolute()
                    .left(u(if full { -11. } else { -9. }))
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
        let column = div().flex().flex_col().gap(u(2.));
        let column = if full {
            column.absolute().top_0().left(u(COLUMN + 11.))
        } else {
            column.flex_none().ml(u(11.))
        };
        let buttons = attachments.iter().enumerate().map(|(k, a)| {
            div()
                .relative()
                .child(ui::attach_button(attach_kind(a.kind), a.active))
                .child(probe(&self.anchors, Anchor::Icon(id, i, k)))
        });
        row.child(column.children(buttons)).into_any_element()
    }

    /// The scroll container holding `children`, with the Body clamp probe outside it.
    fn scroll_area(&self, children: Vec<AnyElement>, full: bool) -> gpui::Div {
        let id = self.win.id;
        let list = div()
            .id(("scroll", id as usize))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col();
        let list = if full {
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
        let content: Vec<AnyElement> = if lod {
            vec![lod_body(bar_rows(items, if full { 60 } else { 90 })).into_any_element()]
        } else {
            items
                .iter()
                .enumerate()
                .map(|(i, it)| self.item(i, it, full))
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
            Composer::Compact { placeholder } => div()
                .size_full()
                .relative()
                .child(
                    self.scroll_area(content, false)
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom(u(47.)),
                )
                .child(
                    div()
                        .absolute()
                        .left(u(10.))
                        .right(u(10.))
                        .bottom(u(9.))
                        .child(ui::Composer::compact(
                            ui::text(TYPE_SMALL_WINDOW, TEXT_HINT)
                                .child(SharedString::from(placeholder.clone())),
                        )),
                )
                .into_any_element(),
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
                    div().flex().items_center().gap(u(8.)).child(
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
                    .child(div().flex_1().min_h_0().overflow_hidden().child(prose(
                        TYPE_SMALL_WINDOW,
                        spans,
                        *streaming,
                    )))
                    .child(footer)
                    .into_any_element()
            }
            Body::Empty => div().into_any_element(),
        }
    }
}

impl Render for ThreadWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Rendered inside the zoom scope, so the rem size carries the canvas zoom.
        let zoom = f32::from(window.rem_size()) / 16.;
        let lod = zoom < LOD_ZOOM;
        let id = self.win.id;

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
            .when(self.win.dimmed, |d| d.opacity(0.35))
            // Wheel over a window scrolls only its body: the scroll div does not stop
            // propagation (gpui div.rs:2417), so stop it here, above the body.
            .on_scroll_wheel(cx.listener(|t, _, _, cx| {
                t.follow_tail = false;
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(SelectWindow(id));
                }),
            );

        let w = &self.win;
        if w.folded {
            return outer.child(ui::folded(
                lead(w),
                &w.title,
                w.meta.as_deref().unwrap_or(""),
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
            // the height left under the tabs (theme TabStack: 34 px tabs, 38 px steps).
            let top = self.stack_back.first().map_or(w.rect.y, |b| b.rect.y);
            let left = w.rect.y + w.rect.h - top - 34. - 38. * self.stack_back.len() as f32;
            return outer.child(ui::tab_stack(tabs).child(div().h(u(left.max(0.))).child(body)));
        }

        let tab_h = if self.selected { 42. } else { 31. };
        let mut frame = ui::window_frame(self.selected, w.title.clone()).id(("frame", id as usize));
        frame = match lead(w) {
            TabLead::Icon(i) => frame.icon(i),
            TabLead::Dot(d) => frame.dot(d),
        };
        if let Some(m) = &w.meta {
            frame = frame.meta(m.clone());
        }
        // Scrollbar thumb from the scroll handle (one frame late; fine for a thumb).
        let b = f32::from(self.scroll.bounds().size.height);
        if max > px(0.) && b > 0. {
            let content = b + f32::from(max);
            let r = (b / zoom) / (w.rect.h - tab_h).max(1.);
            let off = -f32::from(self.scroll.offset().y);
            frame = frame.scrolled(r * off / content, r * b / content);
        }
        outer.child(frame.child(body))
    }
}
