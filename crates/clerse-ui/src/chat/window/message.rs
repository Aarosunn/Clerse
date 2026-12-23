//! One row of a thread: a message, a reply, a tool line or a card, with its marks, buttons and
//! margin icons, and how it arrives.

use super::*;

/// How far below its place a queued message starts its slide to the thread (design px).
const QUEUE_SLIDE_FROM: f32 = 44.;

impl ThreadWindow {
    /// An item that arrived while the window was open bumps in once (keyed by item, so a
    /// re-render never restarts it). A message you sent rises 12 px into place and fades in
    /// (page `bump`, 600 ms); a reply glides up from .4 em (the page's `wordup` of its first
    /// words; the words fade in by themselves, `chat::reveal`).
    pub(super) fn arriving(&self, i: usize, it: &Item, big: bool, el: AnyElement) -> AnyElement {
        use clerse_theme::motion;
        // It comes many lines at a time.
        if matches!(it, Item::Output { .. }) {
            return el;
        }
        let Some(k) = self.rows.ids().get(i) else {
            return el;
        };
        if self.settled.as_ref().is_none_or(|s| s.contains(k)) {
            return el;
        }
        let key =
            gpui::ElementId::Name(format!("bump-{}-{}-{}-{}", self.win.id, k.0, k.1, k.2).into());
        let rises = matches!(it, Item::User { .. });
        let handoff =
            rises && self.queue_slide > 0 && i + 1 >= self.rows.ids().len().saturating_sub(1);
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

    /// Every row is in its place from the next draw on, as in a window just opened: a row that
    /// arrives rises first, so a test that presses one lands it first.
    #[cfg(test)]
    pub(crate) fn land_rows(&mut self) {
        self.settled = None;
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
        match items.get(i)? {
            Item::User { .. } => self.look()?.message_mark,
            Item::Assistant { .. } => self.look()?.reply_mark,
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
        let row = self.row(i);
        let on = self.on_event.clone();
        let handler: ToolHandler =
            Rc::new(move |c, w, cx| on(WinEvent::Row(id, row, RowHit::Tool(c)), w, cx));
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
                        move |w, cx| on(WinEvent::Row(id, row, RowHit::ReplyToggleOriginal), w, cx),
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
        drawn: bool,
    ) -> AnyElement {
        let it = &items[i];
        let last = i + 1 == items.len();
        let after_reply = i > 0 && matches!(items[i - 1], Item::Assistant { .. });
        let (id, row_key) = (self.win.id, self.row(i));
        let size = if big { TYPE_BODY } else { TYPE_SMALL_WINDOW };
        let mut attachments: &[crate::canvas::scene::Attachment] = &[];
        let content: AnyElement = match it {
            Item::User {
                blocks,
                files,
                attempts,
                unsent,
            } => {
                let bsize = size * TYPE_BUBBLE / TYPE_BODY;
                let pill = self.attempts_beside(i, attempts);
                let bubble = self.msg_editor(i, size).unwrap_or_else(|| {
                    let md = ui::markdown_shared(blocks.clone(), bsize)
                        .color(if *unsent { UNSENT_TEXT } else { TEXT })
                        .line(BUBBLE_LINE)
                        .id(("md", i));
                    let said = match files.is_empty() {
                        true => md.into_any_element(),
                        false => {
                            let pictures = self.pictures.as_ref();
                            let files = crate::chat::pictures::sent_files(files, pictures, drawn);
                            div().child(files).child(md).into_any_element()
                        }
                    };
                    let fit = match (&pill, column) {
                        // Beside its switcher the bubble keeps 118 px of the column clear (UX
                        // page `.bubble.hasatt { max-width: calc(100% - 118px) }`).
                        (Some(_), Some(c)) => ui::bubble_capped(
                            said,
                            bsize,
                            self.mark(i),
                            (c - ATTEMPTS_ROOM).max(40.),
                        ),
                        _ => ui::bubble_fit(said, bsize, self.mark(i)),
                    }
                    .child(self.drawn_probe(i));
                    let bubble = match unsent {
                        true => ui::bubble_unsent(fit).into_any_element(),
                        false => fit.into_any_element(),
                    };
                    match (&pill, column) {
                        (Some(_), Some(_)) => bubble,
                        _ => (div().w_full().flex().justify_end())
                            .child(bubble)
                            .into_any_element(),
                    }
                });
                if let Some(pill) = pill {
                    // 6 px left of the bubble (UX page `forkPlace`).
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .gap(u(ATTEMPTS_BESIDE_GAP))
                        .child(pill)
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
                streaming,
            } => {
                let meta = self.reply_meta.get(i).copied().unwrap_or_default();
                if meta.hidden {
                    let on = self.on_event.clone();
                    let after_bubble = i > 0 && matches!(items[i - 1], Item::User { .. });
                    // As wide as the text column, like every other row: in full screen the line's
                    // own "as wide as the list" comes out as nothing.
                    return ui::hidden_reply_line(i, after_bubble, move |w, cx| {
                        on(WinEvent::Row(id, row_key, RowHit::ReplyUnhide), w, cx)
                    })
                    .when_some(column, |d, c| d.w(u(c)))
                    // Its time keeps the room it has under a reply that shows.
                    .when(rows::time_of(&self.turn_times, i).is_some(), |d| {
                        let [_, below] = ui::hidden_reply_margins(after_bubble);
                        d.mb(u(below + turn_time_room(big).0))
                    })
                    .into_any_element();
                }
                if let Some(ed) = self.msg_editor(i, size) {
                    ed
                } else {
                    attachments = a;
                    // The newest words fade in as they land (no caret: the page has none).
                    let mut md_el = ui::markdown_shared(blocks.clone(), size)
                        .fade(self.fade_of(i))
                        .kept(column.unwrap_or(self.body_width()), *streaming)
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
            | Item::Quiet(_)
            | Item::Failed { .. }
            | Item::Woken(_)
            | Item::NowOn(_)
            | Item::Compacted(_)
            | Item::ShellEnded { .. }
            | Item::ShellRights { .. }
            | Item::AgentRights { .. } => {
                let on = self.on_event.clone();
                let handler: ToolHandler =
                    Rc::new(move |c, w, cx| on(WinEvent::Row(id, row_key, RowHit::Tool(c)), w, cx));
                tool_view(
                    it,
                    if big { TYPE_TOOL_ROW } else { TYPE_TOOL_LINE },
                    &format!("{id}-{i}"),
                    Some(handler),
                    true,
                    self.lit_line == Some(i),
                )
            }
            Item::Output { line, .. } => ui::output_row(&syntax_runs(
                crate::viewer::highlight::shell_output(line),
                SHELL_TEXT,
            ))
            .into_any_element(),
            Item::Question { question, options } => {
                let rows = (options.iter().enumerate())
                    .map(|(k, label)| {
                        let n = k + 1;
                        // The keys go to 9; what is past them is clicked.
                        let key = if n < 10 { n.to_string() } else { String::new() };
                        let click = self.emit_click(WinEvent::Row(id, row_key, RowHit::Answer(k)));
                        div()
                            .debug_selector(move || format!("answer-{id}-{i}-{n}"))
                            .child(ui::question_option(
                                ("answer", k),
                                key,
                                label.clone(),
                                k == 0,
                                false,
                                None,
                                click,
                            ))
                            .into_any_element()
                    })
                    .collect();
                ui::question_card(question, None, "", false, rows).into_any_element()
            }
            Item::Folder(f, later) => {
                use clerse_protocol::{
                    Driver,
                    FolderChoice::{No, Yes},
                };
                let later_answer = ("Not now", "later", None);
                let (title, answers, note) = match f.driver {
                    Driver::Antigravity => (
                        "This folder has files that Antigravity reads by itself",
                        vec![("Start anyway", "yes", Some(Yes)), later_answer],
                        "What you sent waits for the answer. Not now sends nothing and puts it back in \
                         its text box. Asked again only when one of these files is new or changed; an \
                         AGENTS.md or GEMINI.md, only when it is new.",
                    ),
                    _ => (
                        "This folder has its own Claude settings",
                        vec![
                            ("Yes, use them", "yes", Some(Yes)),
                            ("No, leave them out", "no", Some(No)),
                            later_answer,
                        ],
                        "What you sent, or the agent, waits for the answer. No keeps CLAUDE.md, and \
                         leaves out the folder's hooks, MCP servers, allow rules, skills and commands, \
                         CLAUDE.local.md and the CLAUDE.md of folders above. Asked again only when one \
                         of these files is new or changed. The answer can be changed in Settings.",
                    ),
                };
                let driver = f.driver;
                // An agent waits as long as its reply runs: nothing to take back.
                let given = answers.into_iter().filter(|a| *later || a.2.is_some());
                let buttons = given.map(|(label, name, choice)| {
                    ui::perm_button(label, choice == Some(Yes))
                        .id(("folder", name.len()))
                        .debug_selector(move || format!("folder-{name}-{id}"))
                        .on_click(self.emit_click(WinEvent::Folder(id, driver, choice)))
                        .into_any_element()
                });
                let parts = f.parts.iter().map(|p| (p.label.clone(), p.texts.clone()));
                ui::folder_card(title, parts, f.question.clone(), buttons, note).into_any_element()
            }
            Item::Permission(p) if p.is_question() => {
                // Claude asks (UX page `.tq`): the answers stacked, a click is the answer's key. Only
                // the card with the keys has the open field of "Other…", the last row with a number.
                let field = (self.perm_reply.as_ref()).filter(|_| p.active);
                let keys = self.card_keys(p);
                let other = p.options.iter().rposition(|o| o.key.parse::<u32>().is_ok());
                let rows = p
                    .options
                    .iter()
                    .enumerate()
                    .map(|(k, o)| {
                        if let Some(input) = field.filter(|_| Some(k) == other) {
                            let input = input.clone().into_any_element();
                            return ui::question_field(o.key.clone(), input).into_any_element();
                        }
                        // The open field is what the keys are for.
                        let primary = field.is_none() && option_role(o) == OptionRole::Primary;
                        let on = decision_key(p, o).map(|key| {
                            let on = WinEvent::Decide(id, p.request_id.clone(), key);
                            (key, self.emit_click(on))
                        });
                        let sel = on.as_ref().map(|(key, _)| format!("decide-{id}-{i}-{key}"));
                        let row = ui::question_option(
                            ("decide", k),
                            o.key.clone(),
                            o.label.clone(),
                            primary,
                            !p.active,
                            o.picked,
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
                    p.takes_several().then_some(keys),
                    &ui::perm_timeout_label(p.seconds_left, keys),
                    ui::perm_timeout_soon(p.seconds_left),
                    rows,
                )
                .into_any_element()
            }
            Item::Permission(p) => {
                let command = if p.whole { "" } else { &p.command };
                let time_left = ui::perm_timeout_label(p.seconds_left, self.card_keys(p));
                let on_more = Rc::new(self.emit_ring(WinEvent::AskMore(id, p.request_id.clone())));
                let facts = perm_preview(p, &format!("{id}-{i}"), on_more);
                let room = self.row_width(big, column);
                // A click on a decision is its key (`WinEvent::Decide`), for this card whichever one
                // the keyboard answers.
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
                                !p.active,
                                |_, _, _| {},
                            )
                            .into_any_element();
                        };
                        let short = o.short.as_ref();
                        let short = short.filter(|_| !ui::perm_key_fits(&o.label, room));
                        let button = ui::perm_key_button(
                            ("decide", k),
                            o.key.clone(),
                            short.unwrap_or(&o.label).clone(),
                            primary,
                            !p.active,
                            self.emit_click(WinEvent::Decide(id, p.request_id.clone(), key)),
                        )
                        .when_some(o.tip.as_ref().or(short.map(|_| &o.label)), |b, tip| {
                            b.tooltip(ui::text_tip(tip.clone()))
                        });
                        div()
                            .debug_selector(move || format!("decide-{id}-{i}-{key}"))
                            .max_w_full()
                            .child(button)
                            .into_any_element()
                    })
                    .collect();
                if let Some(input) = &self.perm_reply
                    && p.active
                    && p.options.iter().any(|o| o.key == "r")
                {
                    let on_back = self.on_event.clone();
                    let on_send = self.on_event.clone();
                    ui::permission_card_reply(
                        &p.title,
                        command,
                        &time_left,
                        ui::perm_timeout_soon(p.seconds_left),
                        facts,
                        input.clone().into_any_element(),
                        move |w, cx| on_back(WinEvent::PermReplyBack(id), w, cx),
                        move |w, cx| on_send(WinEvent::PermReplySend(id), w, cx),
                    )
                    .into_any_element()
                } else {
                    ui::permission_card_with_soon(
                        &p.title,
                        command,
                        &time_left,
                        ui::perm_timeout_soon(p.seconds_left),
                        buttons,
                        facts,
                    )
                    .into_any_element()
                }
            }
        };
        // A press on an answer is for what it was pressed on: a card that comes into the place of
        // another one has other buttons.
        let content = match it {
            Item::Permission(p) => {
                let asked = ElementId::NamedInteger(p.request_id.clone().into(), p.question as u64);
                div().id(asked).child(content).into_any_element()
            }
            Item::Folder(f, _) => {
                let asked = ElementId::Name(format!("{:?} {}", f.driver, f.seen).into());
                div().id(asked).child(content).into_any_element()
            }
            _ => content,
        };
        let mut main = div().relative().child(content);
        if matches!(it, Item::Permission(_)) {
            main = main.child(self.card_probe(i));
        }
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
        if let Some(t) = rows::time_of(&self.turn_times, i) {
            let hover = match self.rows.ids().get(i).copied() {
                Some(k) if self.hover.shown() == Some(k) => TurnHover::On,
                Some(k) if self.hover.leaving() == Some(k) => TurnHover::Leaving,
                _ => TurnHover::Off,
            };
            main = main.child(turn_time(t, big, hover));
        }
        if matches!(it, Item::User { .. }) {
            main = main.children(self.under_message(i));
        }
        if matches!(
            it,
            Item::Assistant {
                streaming: false,
                ..
            }
        ) {
            main = (main.relative().child(self.drawn_probe(i))).children(self.under_reply(i));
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
        let grabbable = self.look().is_some_and(|l| l.gives_messages)
            && !self.msg_edit.as_ref().is_some_and(|(at, _, _)| *at == i)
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
            on(WinEvent::Row(id, row_key, RowHit::Press), w, cx);
            if grabbable && e.modifiers.control {
                on(WinEvent::Row(id, row_key, RowHit::Grab(e.position)), w, cx);
            }
        });
        let mut row = div()
            .id(rows::element_id(row_key))
            .relative()
            .w_full()
            .flex_none()
            .flex()
            .items_start()
            .when(
                after_reply
                    && matches!(
                        it,
                        Item::Tool(_) | Item::ToolGroup(_) | Item::ToolsFolded(_)
                    ),
                |d| d.pt(u(TOOL_AFTER_REPLY_ROOM)),
            )
            // A request stands right under the tool line it stops.
            .when(
                matches!(it, Item::Permission(_))
                    && i > 0
                    && matches!(items[i - 1], Item::Tool(_) | Item::ToolGroup(_)),
                |d| d.mt(u(PERM_UNDER_TOOL - item_gap(big))),
            )
            // A finished turn's time keeps its room under the reply.
            .when(rows::time_of(&self.turn_times, i).is_some(), |d| {
                d.pb(u(turn_time_room(big).0))
            })
            .when(self.pulled == Some(i), |d| d.opacity(PULLED_OPACITY))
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
                on(WinEvent::Row(id, row_key, RowHit::Press), w, cx);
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
                .on_click(self.emit_click(WinEvent::Row(id, row_key, RowHit::Attachment(k))))
        });
        row.child(icons.children(buttons)).into_any_element()
    }
}
