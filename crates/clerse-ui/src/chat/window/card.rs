//! The body of a View card: a diff, code, output, a picture, a checklist or a note.

use super::*;
use crate::canvas::scene::CodeLang;
use crate::viewer::highlight;
use std::sync::Arc;

/// gpui's format for a View image's `image/*` type (the four the attachment rules allow).
fn image_format(media_type: &str) -> Option<gpui::ImageFormat> {
    use gpui::ImageFormat as F;
    match media_type {
        "image/png" => Some(F::Png),
        "image/jpeg" => Some(F::Jpeg),
        "image/gif" => Some(F::Gif),
        "image/webp" => Some(F::Webp),
        _ => None,
    }
}

/// Where Shift + wheel takes a body scrolled to `offset` (0 at the origin, negative once scrolled):
/// the wheel's vertical travel moves it sideways, within `max` (the furthest it can scroll).
/// `None` when the wheel is not a plain vertical one (a sideways delta, or no Shift): the body's
/// own scrolling handles those.
fn shift_wheel_offset(
    offset: gpui::Point<Pixels>,
    delta: gpui::Point<Pixels>,
    shift: bool,
    max: gpui::Size<Pixels>,
) -> Option<gpui::Point<Pixels>> {
    if !shift || delta.y == Pixels::ZERO || delta.x != Pixels::ZERO {
        return None;
    }
    let x = (offset.x + delta.y).clamp(-max.width, Pixels::ZERO);
    Some(point(x, offset.y))
}

/// An invisible element filling its parent that makes Shift + wheel scroll `scroll` sideways, as a
/// browser does for the page's `overflow: auto` Views (gpui turns a vertical wheel into a
/// horizontal one only for a body that cannot scroll vertically). Runs in the capture phase and
/// takes the event, so the body does not also scroll down.
fn shift_wheel_sideways(scroll: ScrollHandle) -> impl IntoElement {
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let seen = bounds.clone();
    canvas(
        move |b, _, _| seen.set(b),
        move |_, _, window, _| {
            let area = bounds.get();
            let scroll = scroll.clone();
            let view = window.current_view();
            window.on_mouse_event(move |e: &gpui::ScrollWheelEvent, phase, window, cx| {
                if phase != gpui::DispatchPhase::Capture || !area.contains(&e.position) {
                    return;
                }
                let delta = e.delta.pixel_delta(window.line_height());
                if let Some(to) = shift_wheel_offset(
                    scroll.offset(),
                    delta,
                    e.modifiers.shift,
                    scroll.max_offset(),
                ) {
                    scroll.set_offset(to);
                    cx.notify(view);
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The rows of an edit in the colours of its file's language.
struct EditRows {
    rows: Arc<[crate::canvas::scene::DiffLine]>,
    lang: CodeLang,
}

impl ui::Lines for EditRows {
    fn count(&self) -> usize {
        self.rows.len()
    }
    fn text(&self, i: usize) -> &str {
        &self.rows[i].text
    }
    fn runs(&self, i: usize) -> Vec<ui::CodeRun> {
        let runs = highlight::highlight(&self.rows[i].text, self.lang);
        syntax_runs(runs, CODE_TEXT)
    }
    fn same(&self, was: &Self) -> bool {
        // The same `Arc` is equal at once.
        self.lang == was.lang && self.rows == was.rows
    }
}

impl ui::DiffLines for EditRows {
    fn kind(&self, i: usize) -> ui::DiffKind {
        self.rows[i].kind.into()
    }
    fn number(&self, i: usize) -> (u32, Option<u32>) {
        (self.rows[i].number, self.rows[i].new_number)
    }
}

/// What the lines of a text are coloured as.
#[derive(Clone, Copy, PartialEq)]
enum Colours {
    Code(CodeLang),
    Output,
}

struct TextRows {
    lines: Arc<[String]>,
    colours: Colours,
}

impl ui::Lines for TextRows {
    fn count(&self) -> usize {
        self.lines.len()
    }
    fn text(&self, i: usize) -> &str {
        &self.lines[i]
    }
    fn runs(&self, i: usize) -> Vec<ui::CodeRun> {
        let runs = match self.colours {
            Colours::Code(lang) => highlight::highlight(&self.lines[i], lang),
            Colours::Output => highlight::output(&self.lines[i]),
        };
        syntax_runs(runs, CODE_TEXT)
    }
    fn same(&self, was: &Self) -> bool {
        self.colours == was.colours && self.lines == was.lines
    }
}

impl ThreadWindow {
    /// The picture of an image tab, decoded once per `bytes`; `None` for a type gpui cannot draw.
    fn picture(&self, media_type: &str, bytes: &Arc<[u8]>) -> Option<Arc<gpui::Image>> {
        let mut cached = self.image.borrow_mut();
        if let Some((b, img)) = cached.as_ref()
            && Arc::ptr_eq(b, bytes)
        {
            return Some(img.clone());
        }
        let img = Arc::new(gpui::Image::from_bytes(
            image_format(media_type)?,
            bytes.to_vec(),
        ));
        *cached = Some((bytes.clone(), img.clone()));
        Some(img)
    }

    /// What a View card shows.
    pub(super) fn card_body(&self) -> AnyElement {
        match &self.win.body {
            Body::Diff { before, after } => {
                ui::diff_block(diff_lines(before), diff_lines(after)).into_any_element()
            }
            Body::Unified {
                path,
                rows,
                banner,
                new_file,
                hunks,
            } => {
                let count = |k| rows.iter().filter(|r| r.kind == k).count();
                let head = ui::diff_head(
                    path,
                    self.win.rect.w,
                    *new_file,
                    count(DiffKind::Added),
                    count(DiffKind::Removed),
                    *hunks,
                );
                let mut v: Vec<AnyElement> = banner
                    .iter()
                    .map(|b| ui::diff_banner(&b.text, b.failed).into_any_element())
                    .collect();
                // Side by side from 480 px wide, stacked below that.
                let rows = EditRows {
                    rows: rows.clone(),
                    lang: crate::canvas::scene::CodeLang::of_path(path),
                };
                v.push(if diff_stacked(self.win.rect.w) {
                    ui::diff_stacked("rows", rows)
                        .pad_top(6.)
                        .into_any_element()
                } else {
                    ui::diff_split("rows", rows).pad_top(6.).into_any_element()
                });
                // The head stays put; the rows scroll under it.
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(head.debug_selector(|| "diff-head".into()))
                    .child(
                        div()
                            .id(("scroll", self.win.id as usize))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .flex()
                            .flex_col()
                            .pb(u(12.))
                            .children(v),
                    )
                    .into_any_element()
            }
            Body::Code {
                lines,
                lang,
                first,
                footer,
            } => {
                let lines = TextRows {
                    lines: lines.clone(),
                    colours: Colours::Code(*lang),
                };
                let footer = footer.iter().map(|f| {
                    ui::mono(TYPE_MONO_TINY, TEXT_HINT)
                        .px(u(CODE_PAD_X))
                        .mt(u(6.))
                        .child(SharedString::from(f.clone()))
                });
                // Long lines are not wrapped (the page's `white-space: pre`): the card scrolls
                // sideways, by two-finger swipe or Shift + wheel.
                div()
                    .size_full()
                    .relative()
                    .child(
                        div()
                            .id(("scroll", self.win.id as usize))
                            .size_full()
                            .overflow_scroll()
                            .track_scroll(&self.scroll)
                            // A row, so the column inside takes its own width (a block parent
                            // would stretch it to the card's), and its own height: stretched to
                            // the card's, it could not be scrolled down.
                            .flex()
                            .items_start()
                            .child(
                                // As wide as its longest line, at least as wide as the card
                                // (rows stretch to this, so the scroll range is the line's).
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_none()
                                    .min_w_full()
                                    .pb(u(CODE_PAD_Y))
                                    .child(ui::code_rows("rows", *first, lines).pad_top(CODE_PAD_Y))
                                    .children(footer),
                            ),
                    )
                    .child(shift_wheel_sideways(self.scroll.clone()))
                    .into_any_element()
            }
            Body::Blank { want } => {
                let win = self.win.id;
                let on = self.on_event.clone();
                let words = match want {
                    Want::Image => "Drop an image",
                    Want::File => "Drop a file",
                };
                ui::blank_card(
                    win as usize,
                    words,
                    Rc::new(move |w, cx| on(WinEvent::Choose(win), w, cx)),
                )
            }
            Body::Terminal { lines, footer } => {
                let lines = TextRows {
                    lines: lines.clone(),
                    colours: Colours::Output,
                };
                let footer = footer.iter().map(|f| {
                    ui::mono(TYPE_MONO_TINY, TEXT_HINT)
                        .mt(u(6.))
                        .child(SharedString::from(f.clone()))
                });
                div()
                    .id(("scroll", self.win.id as usize))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .px(u(OUTPUT_PAD_X))
                    .pb(u(OUTPUT_PAD_Y))
                    .child(ui::output_rows("rows", lines).pad_top(OUTPUT_PAD_Y))
                    .children(footer)
                    .into_any_element()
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
            Body::Progress { plan, mine } => {
                let size = TYPE_LABEL;
                let id = self.win.id;
                let plan_rows = plan
                    .iter()
                    .map(|s| (s.text.clone(), s.state.into()))
                    .collect();
                let on = self.on_event.clone();
                let input_el: AnyElement = match &self.step_input {
                    Some(slot) => {
                        let focus = slot.focus.clone();
                        div()
                            .id(("progress-step", id as usize))
                            .debug_selector(|| "progress-step-input".to_string())
                            .w_full()
                            .font_family(ui_font())
                            .text_size(u(size))
                            .line_height(gpui::relative(1.4))
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                cx.stop_propagation();
                                w.focus(&focus);
                            })
                            .child(slot.input.clone())
                            .into_any_element()
                    }
                    None => ui::text(size, TEXT_PLACEHOLDER)
                        .child("Add a step")
                        .into_any_element(),
                };
                let list = ui::progress_list(
                    size,
                    plan_rows,
                    mine.clone(),
                    id as usize,
                    Rc::new(move |i, w, cx| on(WinEvent::ProgressItem(id, i), w, cx)),
                    input_el,
                )
                .into_any_element();
                div()
                    .id(("progress", id as usize))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(list)
                    .into_any_element()
            }
            Body::Image {
                name,
                media_type,
                bytes,
            } => {
                let win = self.win.id;
                let on = self.on_event.clone();
                let label = crate::viewer::image_bar_label(name, &bytes.0);
                let natural = crate::viewer::image_dimensions(&bytes.0);
                let content = match self.picture(media_type, &bytes.0) {
                    // Contain (gpui's default): the whole picture, aspect kept, inside the tab.
                    // A small picture stays its own size.
                    Some(p) => gpui::img(p)
                        .size_full()
                        .when_some(natural, |i, (w, h)| i.max_w(u(w as f32)).max_h(u(h as f32)))
                        .rounded(u(4.))
                        .overflow_hidden()
                        .into_any_element(),
                    None => ui::text(TYPE_BODY, TEXT_HINT)
                        .p(u(16.))
                        .child(format!("image ({media_type}) cannot be drawn"))
                        .into_any_element(),
                };
                ui::image_view(
                    win as usize,
                    content,
                    natural,
                    label.into(),
                    Rc::new(move |w, cx| on(WinEvent::ReplaceImage(win), w, cx)),
                )
                .into_any_element()
            }
            Body::Note { .. } => self.note_body(),
            Body::Thread { .. } | Body::Empty => div().into_any_element(),
        }
    }
}

/// A diff card narrower than 480 px stacks its rows (old line, then new line); from 480 px it
/// shows old and new side by side (V22).
fn diff_stacked(width: f32) -> bool {
    width < VIEW_DIFF_STACK_W
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_card_is_side_by_side_from_480_px() {
        assert!(diff_stacked(479.));
        assert!(!diff_stacked(480.));
        assert!(!diff_stacked(clerse_theme::tokens::DIFF_WIN_W));
    }

    #[test]
    fn the_four_attachment_image_types_have_a_format() {
        for t in ["image/png", "image/jpeg", "image/gif", "image/webp"] {
            assert!(image_format(t).is_some(), "{t}");
        }
        assert!(image_format("image/tiff").is_none());
    }

    fn at(x: f32, y: f32) -> gpui::Point<Pixels> {
        point(px(x), px(y))
    }

    #[test]
    fn shift_and_a_vertical_wheel_scroll_a_body_sideways_within_its_range() {
        let max = gpui::size(px(300.), px(900.));
        // Wheel down (negative y) scrolls right: the offset goes more negative.
        assert_eq!(
            shift_wheel_offset(at(0., -40.), at(0., -50.), true, max),
            Some(at(-50., -40.)),
            "the vertical offset stays"
        );
        assert_eq!(
            shift_wheel_offset(at(-280., 0.), at(0., -50.), true, max),
            Some(at(-300., 0.)),
            "stops at the far edge"
        );
        assert_eq!(
            shift_wheel_offset(at(-20., 0.), at(0., 50.), true, max),
            Some(at(0., 0.)),
            "and at the start"
        );
        assert_eq!(
            shift_wheel_offset(at(0., 0.), at(0., -50.), true, gpui::size(px(0.), px(900.))),
            Some(at(0., 0.)),
            "nothing to scroll sideways: taken, goes nowhere"
        );
    }

    #[test]
    fn a_wheel_without_shift_or_with_its_own_sideways_travel_is_left_alone() {
        let max = gpui::size(px(300.), px(900.));
        assert_eq!(
            shift_wheel_offset(at(0., 0.), at(0., -50.), false, max),
            None
        );
        assert_eq!(
            shift_wheel_offset(at(0., 0.), at(-30., 0.), true, max),
            None
        );
        assert_eq!(
            shift_wheel_offset(at(0., 0.), at(-30., -50.), true, max),
            None
        );
    }
}
