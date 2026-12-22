//! A window's body: items, their arrival and the thread body.

use super::*;
use std::sync::Arc;

/// How far below its place a queued message starts its slide to the thread (design px).
const QUEUE_SLIDE_FROM: f32 = 44.;

/// Size of the first-prompt question (artifact `.chello`: 27 px regular).
const FIRST_PROMPT_TYPE: f32 = 27.;
/// Space from the mark to the question, and from the question to the composer card
/// (`.cwin.empty .cwin-msgs`: `gap: 16px`, `padding-bottom: 26px`).
const FIRST_PROMPT_GAP: f32 = 16.;
const FIRST_PROMPT_BELOW: f32 = 26.;

/// An empty thread's middle: the idling mark (the page's brick and cream) and the question,
/// centred in the space the messages will fill.
fn first_prompt(mark: clerse_theme::mark::Mark) -> gpui::Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(u(FIRST_PROMPT_GAP))
        .pb(u(FIRST_PROMPT_BELOW))
        .child(mark)
        .child(
            ui::text(FIRST_PROMPT_TYPE, TEXT)
                .line_height(gpui::relative(1.25))
                .child("What are we working on?"),
        )
}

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

impl ThreadWindow {
    /// An item that arrived while the window was open bumps in once (keyed by item, so a
    /// re-render never restarts it). A message you sent rises 12 px into place and fades in
    /// (page `bump`, 600 ms); a reply glides up from .4 em (the page's `wordup` of its first
    /// words; the words fade in by themselves, `chat::reveal`).
    pub(super) fn arriving(&self, i: usize, it: &Item, big: bool, el: AnyElement) -> AnyElement {
        use clerse_theme::motion;
        let Some(k) = self.keys.get(i) else { return el };
        if self.settled.as_ref().is_none_or(|s| s.contains(k)) {
            return el;
        }
        let key =
            gpui::ElementId::Name(format!("bump-{}-{}-{}-{}", self.win.id, k.0, k.1, k.2).into());
        let rises = matches!(it, Item::User { .. });
        let handoff = rises && self.queue_slide > 0 && i + 1 >= self.keys.len().saturating_sub(1);
        if handoff {
            return motion::animate_eased(
                div().relative().child(el),
                gpui::ElementId::Name(
                    format!("qslide-{}-{}-{}", self.win.id, self.queue_slide, k.0).into(),
                ),
                motion::dur(motion::QUEUE_SLIDE_MS),
                motion::ease_lift,
                move |d, e| d.top(u(QUEUE_SLIDE_FROM * (1. - e))),
            );
        }
        if !rises {
            let em = if big { TYPE_BODY } else { TYPE_SMALL_WINDOW };
            return motion::animate_eased(
                div().relative().child(el),
                key,
                motion::dur(motion::WORD_UP_MS),
                motion::ease_bump,
                move |d, e| d.top(u(motion::WORD_UP_EM * em * (1. - e))),
            );
        }
        motion::animate_eased(
            div().relative().child(el),
            key,
            motion::dur(motion::BUMP_MS),
            motion::ease_bump,
            move |d, e| {
                let (y, o) = motion::bump(e);
                d.top(u(y)).opacity(o)
            },
        )
    }

    /// How message `i` is marked as the one j / k picked, if it is (the workbench passes the
    /// cursor only after a j / k): a bar beside a chat's bubble of yours, an outline round a
    /// branch's message or reply; a chat's reply, a tool line or a card has no mark.
    pub(crate) fn mark(&self, i: usize) -> Option<ui::MessageMark> {
        if self.cursor != Some(i) || self.msg_edit.as_ref().is_some_and(|(at, _, _)| *at == i) {
            return None;
        }
        let Body::Thread { items, .. } = &self.win.body else {
            return None;
        };
        match (items.get(i)?, self.win.chat) {
            (Item::User { .. }, true) => Some(ui::MessageMark::Bar),
            (Item::User { .. } | Item::Assistant { .. }, false) => Some(ui::MessageMark::Outline),
            _ => None,
        }
    }

    /// A reply's text with what follows its last word (UX page: inline after a `.prose`'s words):
    /// the Progress note (`.tplan-in`), the edit toggle (`.rmark`) and the wrenches of its
    /// minimised tool lines (`.twrs`), in that order; the wrenches' time and mark sit at the
    /// text's right end, which keeps clear of them (`.ptail`, `paddingRight`).
    fn reply_after(
        &self,
        md: ui::Markdown,
        after: &crate::canvas::scene::After,
        meta: ReplyMeta,
        i: usize,
        big: bool,
    ) -> AnyElement {
        let id = self.win.id;
        let size = if big { TYPE_TOOL_ROW } else { TYPE_TOOL_LINE };
        let k = size / TOOL_ROW_TYPE;
        let key = format!("{id}-{i}");
        let on = self.on_event.clone();
        let handler: ToolHandler = Rc::new(move |c, w, cx| on(WinEvent::Tool(id, i, c), w, cx));
        let mut parts: Vec<AnyElement> = vec![];
        let mut w = 0.;
        if let Some((done, total)) = after.plan {
            let on = handler.clone();
            parts.push(
                ui::plan_note_inline(size, done, total)
                    .id(SharedString::from(format!("plan-note-{key}")))
                    .debug_selector(|| "plan-note".to_string())
                    .cursor_pointer()
                    .hover(|s| s.bg(color(TOOL_WRENCH_HOVER)))
                    .on_click(move |_, w, cx| on(ToolClick::Plan, w, cx))
                    .into_any_element(),
            );
            w += ui::plan_note_inline_w(size, done, total);
        }
        if meta.edited {
            let on = self.on_event.clone();
            parts.push(
                div()
                    .ml(u(RMARK_GAP))
                    .child(ui::reply_edit_mark(
                        i,
                        !meta.showing_original,
                        move |w, cx| on(WinEvent::ReplyToggleOriginal(id, i), w, cx),
                    ))
                    .into_any_element(),
            );
            w += RMARK_GAP + 20.;
        }
        if !after.tools.is_empty() {
            let (wrenches, ww) = wrenches(&after.tools, size, &key, Some(handler.clone()), true);
            parts.push(wrenches);
            w += ww;
        }
        let trail = (!parts.is_empty())
            .then(|| ui::Trail::new(div().flex().items_center().children(parts), w));
        let md = md.trail(trail);
        if after.tools.is_empty() {
            return md.into_any_element();
        }
        let (tail, tw) = tools_tail(&after.tools, size, &key, Some(handler));
        div()
            .relative()
            .pr(u(tw + TOOL_TAIL_ROOM * k))
            .child(md)
            .child(div().absolute().right_0().bottom_0().child(tail))
            .into_any_element()
    }

    /// One thread item, with its probe, cursor marker and margin buttons. `big`: main-thread
    /// type; `column`: the message column width when attachments hang in a margin beside it.
    pub(super) fn item(
        &self,
        items: &[Item],
        i: usize,
        big: bool,
        column: Option<f32>,
        md: Option<super::list::MdSpan>,
    ) -> AnyElement {
        let it = &items[i];
        let last = i + 1 == items.len();
        let after_reply = i > 0 && matches!(items[i - 1], Item::Assistant { .. });
        let id = self.win.id;
        let size = if big { TYPE_BODY } else { TYPE_SMALL_WINDOW };
        let mut attachments: &[crate::canvas::scene::Attachment] = &[];
        let content: AnyElement = match it {
            Item::User { blocks, attempts } => {
                let bsize = size * TYPE_BUBBLE / TYPE_BODY;
                let pill = self.attempts_beside(i, *attempts);
                let bubble = self.msg_editor(i, size).unwrap_or_else(|| {
                    let md = ui::markdown_arc(blocks.as_arc(), bsize)
                        .color(TEXT)
                        .line(BUBBLE_LINE)
                        .id(("md", i));
                    match (&pill, column) {
                        // Beside its switcher the bubble keeps 118 px of the column clear (UX
                        // page `.bubble.hasatt { max-width: calc(100% - 118px) }`).
                        (Some(_), Some(c)) => {
                            ui::bubble_capped(md, bsize, self.mark(i), (c - ATTEMPTS_ROOM).max(40.))
                                .into_any_element()
                        }
                        _ => ui::bubble_marked(md, bsize, self.mark(i)).into_any_element(),
                    }
                });
                if let Some(pill) = pill {
                    // The switcher sits 6 px left of the bubble, centred on its first 44 px
                    // (UX page `attPos`: top + (min(height, 44) - 26) / 2).
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .gap(u(ATTEMPTS_BESIDE_GAP))
                        .child(
                            div()
                                .flex_none()
                                .max_h(u(ATTEMPTS_ALIGN_H))
                                .flex()
                                .flex_col()
                                .justify_center()
                                .child(pill),
                        )
                        .child(bubble)
                        .into_any_element()
                } else {
                    bubble
                }
            }
            Item::Assistant {
                blocks,
                attachments: a,
                after,
                ..
            } => {
                let meta = self.reply_meta.get(i).copied().unwrap_or_default();
                if meta.hidden {
                    let on = self.on_event.clone();
                    let after_bubble = i > 0 && matches!(items[i - 1], Item::User { .. });
                    return ui::hidden_reply_line(i, after_bubble, move |w, cx| {
                        on(WinEvent::ReplyUnhide(id, i), w, cx)
                    })
                    .into_any_element();
                }
                if let Some(ed) = self.msg_editor(i, size) {
                    ed
                } else {
                    attachments = a;
                    // The newest words fade in as they land (no caret: the page has none).
                    let mut md_el = ui::markdown_arc(blocks.as_arc(), size)
                        .fade(self.fade_of(i))
                        .id(("md", i));
                    if let Some(m) = md {
                        md_el = md_el.span(m.span).on_block_height(m.seen);
                    }
                    self.reply_after(md_el, after, meta, i, big)
                }
            }
            Item::Tool(_)
            | Item::ToolGroup(_)
            | Item::ToolsFolded(_)
            | Item::Plan(_)
            | Item::PlanNote { .. }
            | Item::Stopped(_)
            | Item::Failed(_) => {
                let on = self.on_event.clone();
                let handler: ToolHandler =
                    Rc::new(move |c, w, cx| on(WinEvent::Tool(id, i, c), w, cx));
                tool_view(
                    it,
                    if big { TYPE_TOOL_ROW } else { TYPE_TOOL_LINE },
                    &format!("{id}-{i}"),
                    Some(handler),
                    true,
                )
            }
            Item::Permission(p) if p.is_question() => {
                // Claude asks (UX page `.tq`): the answers stacked, a click is the answer's key.
                let rows = p
                    .options
                    .iter()
                    .enumerate()
                    .map(|(k, o)| {
                        let primary = option_role(o) == OptionRole::Primary;
                        let on = decision_key(p, o)
                            .map(|key| (key, self.emit_click(WinEvent::Decide(id, i, key))));
                        let sel = on.as_ref().map(|(key, _)| format!("decide-{id}-{i}-{key}"));
                        let row = ui::question_option(
                            ("decide", k),
                            o.key.clone(),
                            o.label.clone(),
                            primary,
                            move |e, w, cx| {
                                if let Some((_, f)) = &on {
                                    f(e, w, cx)
                                }
                            },
                        );
                        match sel {
                            Some(sel) => div().debug_selector(move || sel.clone()).child(row),
                            None => div().child(row),
                        }
                        .into_any_element()
                    })
                    .collect();
                ui::question_card(
                    &p.title,
                    &ui::perm_timeout_label(p.seconds_left),
                    ui::perm_timeout_soon(p.seconds_left),
                    rows,
                )
                .into_any_element()
            }
            Item::Permission(p) => {
                // A click on a decision is its key (`WinEvent::Decide`): the workbench sends it
                // through the same grace period and "card on screen" rule as the keyboard.
                let buttons = p
                    .options
                    .iter()
                    .enumerate()
                    .map(|(k, o)| {
                        let primary = option_role(o) == OptionRole::Primary;
                        let Some(key) = decision_key(p, o) else {
                            return ui::perm_key_button(
                                ("decide", k),
                                o.key.clone(),
                                o.label.clone(),
                                primary,
                                |_, _, _| {},
                            )
                            .into_any_element();
                        };
                        div()
                            .debug_selector(move || format!("decide-{id}-{i}-{key}"))
                            .child(ui::perm_key_button(
                                ("decide", k),
                                o.key.clone(),
                                o.label.clone(),
                                primary,
                                self.emit_click(WinEvent::Decide(id, i, key)),
                            ))
                            .into_any_element()
                    })
                    .collect();
                if let Some(input) = &self.perm_reply
                    && p.options.iter().any(|o| o.key == "r")
                {
                    let on_back = self.on_event.clone();
                    let on_send = self.on_event.clone();
                    ui::permission_card_reply(
                        &p.title,
                        &p.command,
                        &ui::perm_timeout_label(p.seconds_left),
                        ui::perm_timeout_soon(p.seconds_left),
                        perm_preview(p),
                        input.clone().into_any_element(),
                        move |w, cx| on_back(WinEvent::PermReplyBack(id), w, cx),
                        move |w, cx| on_send(WinEvent::PermReplySend(id), w, cx),
                    )
                    .into_any_element()
                } else {
                    ui::permission_card_with_soon(
                        &p.title,
                        &p.command,
                        &ui::perm_timeout_label(p.seconds_left),
                        ui::perm_timeout_soon(p.seconds_left),
                        buttons,
                        perm_preview(p),
                    )
                    .into_any_element()
                }
            }
        };
        let mut main = div().relative().child(content);
        // A request card sits in the text column, 19 px in (UX page `.tperm`).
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
        if let Some(t) = self.turn_times.iter().find(|t| t.item == i) {
            let hover = match self.keys.get(i).copied() {
                Some(k) if self.hover.shown() == Some(k) => TurnHover::On,
                Some(k) if self.hover.leaving() == Some(k) => TurnHover::Leaving,
                _ => TurnHover::Off,
            };
            main = main.child(turn_time(t, big, hover));
        }
        if let Item::User { attempts, .. } = it {
            main = main.children(self.under_message(i, *attempts));
        }
        if matches!(
            it,
            Item::Assistant {
                streaming: false,
                ..
            }
        ) {
            main = main.children(self.under_reply(i));
        }
        // A branch's reply j / k picked is outlined (a chat's reply has no mark; a message of
        // yours carries its mark on the bubble).
        if let (Item::Assistant { .. }, Some(m)) = (it, self.mark(i)) {
            main = main.child(ui::message_mark(m));
        }
        // Mouse down on a message puts the cursor there (it selects the window too). The press is
        // the text column's, not the row's: the row runs under the margin icons of the messages
        // above, and taking their press would leave them dead.
        // Ctrl + press on a message of yours or a finished reply may start pulling it out.
        let grabbable = !self.msg_edit.as_ref().is_some_and(|(at, _, _)| *at == i)
            && matches!(
                it,
                Item::User { .. }
                    | Item::Assistant {
                        streaming: false,
                        ..
                    }
            );
        let on = self.on_event.clone();
        main = main.on_mouse_down(MouseButton::Left, move |e, w, cx| {
            cx.stop_propagation();
            on(WinEvent::Message(id, i), w, cx);
            if grabbable && e.modifiers.control {
                on(WinEvent::MessageGrab(id, i, e.position), w, cx);
            }
        });
        let mut row = div()
            .id(("msg", i))
            .relative()
            .w_full()
            .flex_none()
            .flex()
            .items_start()
            // Padding, not margin: the list measures each row by its bounds.
            .when(
                after_reply
                    && matches!(
                        it,
                        Item::Tool(_) | Item::ToolGroup(_) | Item::ToolsFolded(_)
                    ),
                |d| d.pt(u(TOOL_AFTER_REPLY_ROOM)),
            )
            // A finished turn's time keeps its room under the reply.
            .when(self.turn_times.iter().any(|t| t.item == i), |d| {
                d.pb(u(turn_time_room(big).0))
            })
            .when(self.flash == Some(i), |d| {
                d.bg(color(MESSAGE_FLASH)).rounded(u(8.))
            })
            .child(main);
        // A message of yours keeps room under it for its buttons and pill (`.bubble
        // { margin-bottom: 12px }`), and shows the buttons while the pointer is on it.
        if matches!(it, Item::User { .. }) {
            row = row
                .debug_selector(move || format!("msg-{id}-{i}"))
                .mb(u(MSG_BUBBLE_MB))
                .on_hover(self.hover_listener(i, HoverPart::Message));
        } else if matches!(
            it,
            Item::Assistant {
                streaming: false,
                ..
            }
        ) {
            row = row
                .debug_selector(move || format!("reply-{id}-{i}"))
                .on_hover(self.hover_listener(i, HoverPart::Message));
        }
        if attachments.is_empty() {
            return row.into_any_element();
        }
        // In the selected window the margin buttons hang beside the message without changing its
        // height (canvas-1); small windows have no margin column, so there they take space.
        // A press on an icon is a press on its message.
        let on = self.on_event.clone();
        let icons = div().flex().flex_col().gap(u(ATTACH_GAP)).on_mouse_down(
            MouseButton::Left,
            move |_, w, cx| {
                cx.stop_propagation();
                on(WinEvent::Message(id, i), w, cx);
            },
        );
        let n = attachments.len() as f32;
        let (icons, row) = match column {
            // The margin icons overhang the following rows (canvas-5); only the last message's
            // icons count for the scroll height (canvas-4: they reach below its text).
            Some(c) => (
                icons.absolute().top_0().left(u(c + 11.)),
                if last {
                    row.min_h(u(n * ATTACH_SIZE + (n - 1.) * ATTACH_GAP))
                } else {
                    row
                },
            ),
            None => (icons.flex_none().ml(u(11.)), row),
        };
        let buttons = attachments.iter().enumerate().map(|(k, a)| {
            let open = match a.opens {
                Some(t) => !self.closed.contains(&t),
                None => a.active,
            };
            let base = if open { ATTACH_OPEN } else { WINDOW_RAISED };
            div()
                .id(("attach", k))
                .debug_selector(move || format!("attach-{id}-{i}-{k}"))
                .relative()
                .cursor_pointer()
                .child(
                    ui::attach_button(attach_kind(a.kind), open)
                        .hover(move |s| s.bg(color(ui::hover_fill(base)))),
                )
                .child(probe(&self.anchors, Anchor::Icon(id, i, k)))
                .on_click(self.emit_click(WinEvent::Attachment(id, i, k)))
        });
        row.child(icons.children(buttons)).into_any_element()
    }

    /// The body's colour: a branch's is a touch browner than its chat's.
    pub(super) fn fill(&self) -> u32 {
        if self.win.chat { WINDOW } else { BRANCH_WINDOW }
    }

    pub(super) fn thread_body(&self, items: &[Item], composer: &Composer) -> AnyElement {
        let items = &*self.revealed_items(items);
        let full = matches!(composer, Composer::Full { .. });
        // The front window of a stack reads at main-thread size too (canvas-2).
        let big = full || !self.stack_back.is_empty();
        let w = self.rect().w / self.win.scale;
        let column = full.then(|| self.reading(self.expanded.map(|r| r.w)).column);
        let list = self.thread_list(items, big, column);
        // The description row stands above the messages.
        let about = self.about();
        match composer {
            Composer::Full {
                branch,
                placeholder,
                mode,
                context_tokens,
                context_fill,
                context,
                model,
            } => {
                let slot: AnyElement = match &self.input {
                    Some(i) => i.clone().into_any_element(),
                    None => ui::text(TYPE_BODY, TEXT_PLACEHOLDER)
                        .child(SharedString::from(placeholder.clone()))
                        .into_any_element(),
                };
                let state = FullComposer {
                    busy: self.win.status.live() || self.win.status == TabStatus::Waiting,
                    branch: branch.clone().into(),
                    mode: mode.clone().into(),
                    context_filled: (context_fill.clamp(0., 1.) * 10.).round() as usize,
                    context_label: context_tokens.clone().into(),
                    model: model.clone().into(),
                    effort: "".into(),
                    status: self.status.clone().map(|(s, e)| (s.into(), e)),
                };
                let on = self.on_event.clone();
                // The box's width: 16 px in from the sides and at most 712 px (a new chat's card:
                // 540), or full screen's column.
                let new_chat = items.is_empty();
                let composer_w = match self.expanded {
                    Some(_) => expanded_composer(w),
                    None if new_chat => empty_composer_width(w),
                    None => composer_width(w),
                };
                let composer = full_composer(
                    slot,
                    state,
                    self.composer_drawn.as_ref(),
                    context,
                    composer_w,
                    move |h, w, cx| on(WinEvent::Composer(h), w, cx),
                );
                let composer = if new_chat { composer.empty() } else { composer }.queue(
                    self.queue
                        .iter()
                        .map(|l| SharedString::from(l.clone()))
                        .collect(),
                );
                let composer_el = match self.expanded {
                    // Full screen: centred, at most 1032 px wide.
                    Some(_) => div()
                        .flex()
                        .justify_center()
                        .child(div().w(u(expanded_composer(w))).child(composer)),
                    None => div()
                        .flex()
                        .justify_center()
                        .child(div().w(u(composer_w)).child(composer)),
                };
                let composer_el = if self.clear_glide > 0 && items.is_empty() {
                    clerse_theme::motion::animate_eased(
                        composer_el.relative(),
                        gpui::ElementId::Name(
                            format!("clear-glide-{}-{}", self.win.id, self.clear_glide).into(),
                        ),
                        clerse_theme::motion::dur(clerse_theme::motion::CLEAR_COMPOSER_MS),
                        clerse_theme::motion::ease_in_out,
                        |d, e| d.top(u(60. * (1. - e))).opacity(0.6 + 0.4 * e),
                    )
                } else if self.first_send_glide > 0 {
                    clerse_theme::motion::animate_eased(
                        composer_el.relative(),
                        gpui::ElementId::Name(
                            format!("cglide-{}-{}", self.win.id, self.first_send_glide).into(),
                        ),
                        clerse_theme::motion::dur(clerse_theme::motion::COMPOSER_GLIDE_MS),
                        clerse_theme::motion::ease_lift,
                        |d, e| d.top(u(-120. * (1. - e))),
                    )
                } else if self.send_recoil > 0 {
                    clerse_theme::motion::animate_eased(
                        composer_el.relative(),
                        gpui::ElementId::Name(
                            format!("csent-{}-{}", self.win.id, self.send_recoil).into(),
                        ),
                        clerse_theme::motion::dur(clerse_theme::motion::SEND_RECOIL_MS),
                        clerse_theme::motion::ease_lift,
                        |d, t| d.top(u(clerse_theme::motion::SEND_RECOIL_DROP * (1. - t))),
                    )
                } else {
                    composer_el.into_any_element()
                };
                // A thread with nothing in it yet asks what we are working on (owner's preview,
                // after Claude's first-prompt screen); the prompt and composer sit centred together.
                if items.is_empty() {
                    return div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .justify_center()
                        // `.cwin.empty .cwin-body { padding-bottom: 5% }`
                        .pb(u(self.rect().h / self.win.scale * 0.05))
                        .child(first_prompt(self.idle_mark()).flex_none())
                        .child(composer_el)
                        .into_any_element();
                }
                // The floating plan card at the top right while the thread has a plan (UX page
                // `.cprog`, M41/M42): its head folds and unfolds the steps.
                let plan_overlay = items.iter().enumerate().rev().find_map(|(i, it)| {
                    let Item::Plan(steps) = it else {
                        return None;
                    };
                    let (me, id) = (self.me.clone(), self.win.id);
                    let (on_pin, on_x) = (self.on_event.clone(), self.on_event.clone());
                    let card = ui::plan_float(
                        ("plan-float", self.win.id as usize),
                        ui::PlanFloat {
                            steps: steps
                                .iter()
                                .map(|s| (s.text.clone(), s.state.into()))
                                .collect(),
                            open: self.plan_open,
                            on_toggle: Rc::new(move |_, cx| {
                                if let Some(m) = me.as_ref().and_then(|m| m.upgrade()) {
                                    m.update(cx, |t, cx| {
                                        t.plan_open = !t.plan_open;
                                        cx.notify();
                                    });
                                }
                            }),
                            on_pin: Rc::new(move |w, cx| {
                                on_pin(WinEvent::Tool(id, i, ToolClick::PinPlan), w, cx)
                            }),
                            on_dismiss: Rc::new(move |w, cx| {
                                on_x(WinEvent::Tool(id, i, ToolClick::Plan), w, cx)
                            }),
                        },
                    );
                    Some(
                        div()
                            .absolute()
                            .top(u(10.))
                            .left(u(14.))
                            .right(u(14.))
                            .flex()
                            .justify_end()
                            .child(card),
                    )
                });
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .pb(u(16.))
                    .children(about)
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(list.size_full())
                            .child(ui::list_fade(self.fill()))
                            .children(plan_overlay),
                    )
                    .child(composer_el)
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
                // The row, then the messages, in the space above the box.
                div()
                    .size_full()
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bottom(u(reserve))
                            .flex()
                            .flex_col()
                            .children(about)
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_h_0()
                                    .child(list.size_full())
                                    .child(ui::list_fade(self.fill())),
                            ),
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

    pub(super) fn body(&self) -> AnyElement {
        match &self.win.body {
            Body::Thread { items, composer } => self.thread_body(items, composer),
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
                let lang = crate::canvas::scene::CodeLang::of_path(path);
                let mut rows = diff_lines(rows);
                for l in rows.iter_mut().filter(|l| l.kind != ui::DiffKind::Gap) {
                    let runs = crate::viewer::highlight::highlight(&l.text, lang);
                    l.runs = syntax_runs(runs, CODE_TEXT);
                }
                let rows = if diff_stacked(self.win.rect.w) {
                    ui::diff_stacked(rows)
                } else {
                    ui::diff_split(rows)
                };
                v.push(
                    div()
                        .flex()
                        .flex_col()
                        .pt(u(6.))
                        .children(rows)
                        .into_any_element(),
                );
                // The head stays put; the rows scroll under it.
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(head)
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
                let rows = lines.iter().enumerate().map(|(i, l)| {
                    let runs = crate::viewer::highlight::highlight(l, *lang);
                    ui::code_row(first + i as u32, &syntax_runs(runs, CODE_TEXT)).into_any_element()
                });
                let mut v: Vec<AnyElement> = rows.collect();
                v.extend(footer.iter().map(|f| {
                    ui::mono(TYPE_MONO_TINY, TEXT_HINT)
                        .px(u(CODE_PAD_X))
                        .mt(u(6.))
                        .child(SharedString::from(f.clone()))
                        .into_any_element()
                }));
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
                            // would stretch it to the card's).
                            .flex()
                            .child(
                                // As wide as its longest line, at least as wide as the card
                                // (rows stretch to this, so the scroll range is the line's).
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_none()
                                    .min_w_full()
                                    .py(u(CODE_PAD_Y))
                                    .children(v),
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
                let rows = lines.iter().map(|l| {
                    let runs = crate::viewer::highlight::output(l);
                    ui::output_row(&syntax_runs(runs, CODE_TEXT)).into_any_element()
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
                div()
                    .id(("scroll", self.win.id as usize))
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .px(u(OUTPUT_PAD_X))
                    .py(u(OUTPUT_PAD_Y))
                    .children(v)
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
            Body::Empty => div().into_any_element(),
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
