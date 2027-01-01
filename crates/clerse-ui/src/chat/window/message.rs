use super::*;

const QUEUE_SLIDE_FROM: f32 = 44.;

fn slide_up(el: AnyElement, key: gpui::ElementId) -> AnyElement {
    use clerse_theme::motion;
    motion::play(
        div().relative().child(el),
        key,
        motion::QUEUE_SLIDE,
        move |d, e| d.top(u(QUEUE_SLIDE_FROM * (1. - e))),
    )
}

impl ThreadWindow {
    pub(super) fn arriving(&self, i: usize, it: &Item, big: bool, el: AnyElement) -> AnyElement {
        use clerse_theme::motion;
        if matches!(it, Item::Output { .. }) {
            return el;
        }
        let Some(k) = self.rows.ids().get(i) else {
            return el;
        };
        if self.settled.as_ref().is_none_or(|s| s.contains(k)) {
            return el;
        }
        let key = gpui::ElementId::Name(format!("bump-{}-{k}", self.win.id).into());
        if matches!(it, Item::Repos { .. }) {
            return motion::play(div().child(el), key, motion::LINE_IN, gpui::Styled::opacity);
        }
        if matches!(it, Item::Note(_) | Item::Silent { .. }) {
            return motion::play(div().child(el), key, motion::WORD_IN, gpui::Styled::opacity);
        }
        let rises = matches!(it, Item::User { .. });
        if matches!(it, Item::User { from: Some(_), .. }) {
            return slide_up(el, key);
        }
        if rises && self.queue_slide > 0 && i + 1 >= self.rows.ids().len().saturating_sub(1) {
            let (win, slide) = (self.win.id, self.queue_slide);
            let key = format!("qslide-{win}-{slide}-{}", k.node);
            return slide_up(el, gpui::ElementId::Name(key.into()));
        }
        if !rises {
            let em = if big { TYPE_BODY } else { TYPE_SMALL_WINDOW };
            return motion::play(
                div().relative().child(el),
                key,
                motion::WORD_UP,
                move |d, e| d.top(u(motion::WORD_UP_EM * em * (1. - e))),
            );
        }
        motion::play(
            div().relative().child(el),
            key,
            motion::MESSAGE_IN,
            move |d, e| {
                let (y, o) = motion::bump(e);
                d.top(u(y)).opacity(o)
            },
        )
    }

    #[cfg(test)]
    pub(crate) fn land_rows(&mut self) {
        self.settled = None;
    }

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

    fn under_its_name(
        &self,
        i: usize,
        said: gpui::Div,
        by: crate::canvas::scene::ByChat,
        room: Option<f32>,
    ) -> AnyElement {
        let (chat, on) = (
            self.win.id as clerse_protocol::NodeId,
            self.on_event.clone(),
        );
        let node = self.nodes.get(i).copied().flatten().unwrap_or(chat);
        let sender = self.sender_of(by.chat);
        let who = ui::from_chat(
            node as u64,
            sender.drawn(),
            by.in_auto,
            self.shown_agent(),
            said,
        );
        let who = match room {
            Some(w) => who.max_w(w),
            None => who,
        };
        who.on(Rc::new(move |hit, w, cx| {
            on(WinEvent::Waits(chat, hit), w, cx);
        }))
        .draw()
    }

    fn on_tool(&self, row: RowId) -> ToolHandler {
        let (id, on) = (self.win.id, self.on_event.clone());
        Rc::new(move |click, w, cx| on(WinEvent::Row(id, row, RowHit::Tool(click)), w, cx))
    }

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
        let (row, agent) = (self.row(i), self.shown_agent());
        let handler = self.on_tool(row);
        let mut parts: Vec<AnyElement> = vec![];
        let mut w = 0.;
        if let Some((done, total)) = after.plan {
            let on = handler.clone();
            parts.push(
                ui::plan_note_inline(size, done, total)
                    .id(SharedString::from(format!("plan-note-{key}")))
                    .debug_selector(|| "plan-note".to_string())
                    .cursor_pointer()
                    .hover(move |s| s.bg(color(agent.grey(TOOL_WRENCH_HOVER))))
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
                        agent,
                        move |w, cx| on(WinEvent::Row(id, row, RowHit::ReplyToggleOriginal), w, cx),
                    ))
                    .into_any_element(),
            );
            w += RMARK_GAP + 20.;
        }
        if !after.tools.is_empty() {
            let (wrenches, ww) = wrenches(
                &after.tools,
                (size, agent),
                &key,
                Some(handler.clone()),
                true,
            );
            parts.push(wrenches);
            w += ww;
        }
        if let Some((icon, icon_w)) =
            self.trailing_icon(i, if big { TYPE_BODY } else { TYPE_SMALL_WINDOW })
        {
            parts.push(icon);
            w += icon_w;
        }
        let only_icon = parts.len() == 1 && self.icon_after_words(i);
        let trail = (!parts.is_empty()).then(|| {
            let parts = div().flex().items_center().children(parts);
            ui::Trail::new(parts, w).in_lists(only_icon)
        });
        let md = md.trail(trail);
        if after.tools.is_empty() {
            return md.into_any_element();
        }
        let (tail, tw) = tools_tail(&after.tools, (size, agent), &key, Some(handler));
        div()
            .relative()
            .pr(u(tw + TOOL_TAIL_ROOM * k))
            .child(md)
            .child(div().absolute().right_0().bottom_0().child(tail))
            .into_any_element()
    }

    fn on_sent_text(&self, row: RowId) -> crate::chat::pictures::OnSentText {
        let me = self.me.clone();
        Rc::new(move |id, _, cx| {
            if let Some(me) = me.as_ref().and_then(gpui::WeakEntity::upgrade) {
                me.update(cx, |t, cx| t.click_sent_text(row, id, cx));
            }
        })
    }

    fn click_sent_text(
        &mut self,
        row: RowId,
        id: clerse_protocol::AttachmentId,
        cx: &mut Context<Self>,
    ) {
        let Some(pictures) = self.pictures.clone() else {
            return;
        };
        self.sent_texts
            .entry(row)
            .or_default()
            .click(id, &pictures, cx);
        self.keep_place();
        cx.notify();
    }

    fn formula_buttons(
        &self,
        row: RowId,
        fixes: Option<&ui::FormulaFixes>,
    ) -> Option<ui::FormulaButtons> {
        let fixes = fixes?.clone();
        let mut clicks = self.formula_clicks.borrow_mut();
        let on_click = clicks.entry(row).or_insert_with(|| {
            let (id, on) = (self.win.id, self.on_event.clone());
            Rc::new(move |broken, w, cx| {
                on(WinEvent::Row(id, row, RowHit::Formula(broken)), w, cx);
            })
        });
        Some(ui::FormulaButtons {
            fixes,
            on_click: on_click.clone(),
        })
    }

    pub(super) fn draws_blocks(&self, i: usize) -> bool {
        let hidden = self.reply_meta.get(i).is_some_and(|m| m.hidden);
        let editing = self.msg_edit.as_ref().is_some_and(|(at, _, _)| *at == i);
        !hidden && !editing
    }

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
        let after_reply = i > 0 && matches!(items[i - 1], Item::Assistant { .. });
        let (id, row_key, agent) = (self.win.id, self.row(i), self.shown_agent());
        let size = if big { TYPE_BODY } else { TYPE_SMALL_WINDOW };
        let meta = self.reply_meta.get(i).copied().unwrap_or_default();
        let content: AnyElement = match it {
            Item::User {
                blocks,
                files,
                attempts,
                unsent,
                from,
            } => {
                let bsize = size * TYPE_BUBBLE / TYPE_BODY;
                let pill = self.attempts_beside(i, attempts);
                let bubble = self.msg_editor(i, size).unwrap_or_else(|| {
                    let ink = if *unsent { UNSENT_TEXT } else { TEXT };
                    let formulas = (from.is_none())
                        .then(|| {
                            ui::words_with_formulas(("formulas", i), blocks, bsize, ink, agent)
                        })
                        .flatten();
                    let md = formulas.map_or_else(
                        || {
                            (ui::markdown_shared(blocks.clone(), bsize).color(ink))
                                .agent(agent)
                                .line(BUBBLE_LINE)
                                .id(("md", i))
                                .into_any_element()
                        },
                        IntoElement::into_any_element,
                    );
                    let said = match files.is_empty() {
                        true => md,
                        false => {
                            let pictures = self.pictures.as_ref();
                            let words = (!blocks.is_empty()).then_some(md);
                            let texts = (self.sent_texts.get(&row_key), self.on_sent_text(row_key));
                            crate::chat::pictures::sent_files(
                                files, pictures, texts, agent, drawn, words,
                            )
                            .into_any_element()
                        }
                    };
                    let beside = column.filter(|_| pill.is_some());
                    let room = beside.map(|c| (c - ATTEMPTS_ROOM).max(40.));
                    let fit = |said| {
                        let mark = self.mark(i);
                        match room {
                            Some(w) => ui::bubble_capped(said, bsize, mark, agent, w),
                            None => ui::bubble_fit(said, bsize, mark, agent),
                        }
                        .child(self.drawn_probe(i))
                    };
                    let bubble = match (unsent, from) {
                        (true, _) => ui::bubble_unsent(fit(said), agent).into_any_element(),
                        (false, None) => fit(said).into_any_element(),
                        (false, Some(by)) if self.in_a_talk(i) => {
                            self.said_by_an_agent(i, *by, said, bsize, room)
                        }
                        (false, Some(by)) => self.under_its_name(i, fit(said), *by, room),
                    };
                    match (&pill, column) {
                        (Some(_), Some(_)) => bubble,
                        _ => (div().w_full().flex().flex_col().items_end())
                            .child(bubble)
                            .children(self.sent_at(i))
                            .into_any_element(),
                    }
                });
                if let Some(pill) = pill {
                    let row = div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .gap(u(ATTEMPTS_BESIDE_GAP))
                        .child(pill)
                        .child(bubble);
                    match self.sent_at(i).filter(|_| column.is_some()) {
                        Some(clock) => (div().w_full().flex().flex_col().child(row))
                            .child(clock)
                            .into_any_element(),
                        None => row.into_any_element(),
                    }
                } else {
                    bubble
                }
            }
            Item::Assistant { .. } if !self.draws_blocks(i) => match self.msg_editor(i, size) {
                Some(editor) if !meta.hidden => editor,
                _ => {
                    let on = self.on_event.clone();
                    let after_bubble = i > 0 && matches!(items[i - 1], Item::User { .. });
                    return ui::hidden_reply_line(i, after_bubble, agent, move |w, cx| {
                        on(WinEvent::Row(id, row_key, RowHit::ReplyUnhide), w, cx);
                    })
                    .when_some(column, |d, c| d.w(u(c)))
                    .when(rows::time_of(&self.turn_times, i).is_some(), |d| {
                        let [_, below] = ui::hidden_reply_margins(after_bubble);
                        d.mb(u(below + turn_time_room(big).0))
                    })
                    .into_any_element();
                }
            },
            Item::Assistant {
                blocks,
                after,
                streaming,
                fixes,
                ..
            } => {
                let mut md_el = ui::markdown_shared(blocks.clone(), size)
                    .agent(agent)
                    .fade(self.fade_of(i))
                    .kept(column.unwrap_or(self.body_width()))
                    .growing(*streaming)
                    .figures(
                        (self.draws_figures)
                            .then(|| crate::figures::of_row(&self.figures, row_key, *streaming)),
                    )
                    .formulas(self.formula_buttons(row_key, fixes.as_ref()))
                    .id(("md", i));
                if let Some(m) = md {
                    md_el = md_el.span(m.span).on_block_height(m.seen);
                }
                self.reply_after(md_el, after, meta, i, big)
            }
            Item::Tool(_)
            | Item::ToolGroup(_)
            | Item::Changed(_)
            | Item::SameFile(_)
            | Item::ToolsFolded(_)
            | Item::Plan(_)
            | Item::PlanNote { .. }
            | Item::Stopped(_)
            | Item::Quiet(_)
            | Item::Failed { .. }
            | Item::Woken(_)
            | Item::Note(_)
            | Item::Silent { .. }
            | Item::NowOn(_)
            | Item::Repos { .. }
            | Item::Compacted(_)
            | Item::ShellEnded { .. }
            | Item::ShellRights { .. }
            | Item::AgentRights { .. } => {
                let handler = self.on_tool(row_key);
                let retries =
                    (self.look()).is_none_or(|l| l.message_actions.contains(&ui::MsgAction::Retry));
                let handler = (retries || !matches!(it, Item::Failed { .. })).then_some(handler);
                let whole = big || self.rows_are(crate::chat::pane::Rows::Output);
                tool_view(
                    it,
                    (if whole { TYPE_TOOL_ROW } else { TYPE_TOOL_LINE }, agent),
                    &format!("{id}-{i}"),
                    handler,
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
                        let key = if n < 10 { n.to_string() } else { String::new() };
                        let click = self.emit_click(WinEvent::Row(id, row_key, RowHit::Answer(k)));
                        div()
                            .debug_selector(move || format!("answer-{id}-{i}-{n}"))
                            .child(ui::question_option(
                                ("answer", k),
                                ui::CardKey {
                                    key: key.into(),
                                    primary: k == 0,
                                    off: false,
                                    agent,
                                },
                                label.clone(),
                                None,
                                click,
                            ))
                            .into_any_element()
                    })
                    .collect();
                ui::question_card(question, None, "", false, rows, agent).into_any_element()
            }
            Item::Folder {
                card,
                note,
                can_wait,
            } => {
                use clerse_protocol::{
                    Driver,
                    FolderChoice::{No, Yes},
                };
                let mut answers = match card.driver {
                    Driver::Antigravity => vec![("Start anyway", "yes", Some(Yes))],
                    Driver::Claude | Driver::Codex | Driver::Unknown => vec![
                        ("Yes, use them", "yes", Some(Yes)),
                        ("No, leave them out", "no", Some(No)),
                    ],
                };
                answers.extend(can_wait.then_some(("Not now", "later", None)));
                let about = (card.driver, card.path.to_string());
                let buttons = answers.into_iter().map(|(label, name, choice)| {
                    ui::perm_button(label, choice == Some(Yes), agent)
                        .id(("folder", name.len()))
                        .debug_selector(move || format!("folder-{name}-{id}"))
                        .on_click(self.emit_click(WinEvent::Folder(id, about.clone(), choice)))
                        .into_any_element()
                });
                let parts = card
                    .parts
                    .iter()
                    .map(|p| (p.label.clone(), p.texts.clone()));
                ui::folder_card(
                    card.title.clone(),
                    card.shown_path.clone(),
                    parts,
                    card.question.clone(),
                    buttons,
                    note.clone(),
                    agent,
                )
                .into_any_element()
            }
            Item::Permission(p) if p.is_question() => {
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
                            return ui::question_field(o.key.clone(), input, agent)
                                .into_any_element();
                        }
                        let primary = field.is_none() && option_role(o) == OptionRole::Primary;
                        let on = decision_key(p, o).map(|key| {
                            let on = WinEvent::Decide(id, p.request_id.clone(), key);
                            (key, self.emit_click(on))
                        });
                        let sel = on.as_ref().map(|(key, _)| format!("decide-{id}-{i}-{key}"));
                        let row = ui::question_option(
                            ("decide", k),
                            ui::CardKey {
                                key: o.key.clone().into(),
                                primary,
                                off: !p.active,
                                agent,
                            },
                            o.label.clone(),
                            o.picked,
                            move |e, w, cx| {
                                if let Some((_, f)) = &on {
                                    f(e, w, cx);
                                }
                            },
                        );
                        match sel {
                            Some(sel) => div().debug_selector(move || sel).child(row),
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
                    agent,
                )
                .into_any_element()
            }
            Item::Permission(p) => {
                let time_left = ui::perm_timeout_label(p.seconds_left, self.card_keys(p));
                let on_more = Rc::new(self.emit_ring(WinEvent::AskMore(id, p.request_id.clone())));
                let facts = perm_preview(p, &format!("{id}-{i}"), agent, on_more);
                let room = self.row_width(big, column);
                let buttons = p
                    .options
                    .iter()
                    .enumerate()
                    .map(|(k, o)| {
                        let cap = ui::CardKey {
                            key: o.key.clone().into(),
                            primary: option_role(o) == OptionRole::Primary,
                            off: !p.active,
                            agent,
                        };
                        let Some(key) = decision_key(p, o) else {
                            return ui::perm_key_button(
                                ("decide", k),
                                cap,
                                o.label.clone(),
                                |_, _, _| {},
                            )
                            .into_any_element();
                        };
                        let short = o.short.as_ref();
                        let short = short.filter(|_| !ui::perm_key_fits(&o.label, room));
                        let button = ui::perm_key_button(
                            ("decide", k),
                            cap,
                            short.unwrap_or(&o.label).clone(),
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
                let ask = ui::PermAsk {
                    title: &p.title,
                    command: &p.command,
                    asked: p.asked.as_ref().map(|asked| &asked.shown),
                    on_part: p.asked.as_ref().map(|asked| ui::PartPress {
                        id: format!("perm-part-{id}-{i}"),
                        on_press: press_part(asked.command.clone(), self.on_tool(row_key)),
                    }),
                    place: p.place,
                    time_left: &time_left,
                    soon: ui::perm_timeout_soon(p.seconds_left),
                    preview: facts,
                    agent,
                    room: Some(self.perm_room(i, p, big)),
                };
                if let Some(input) = &self.perm_reply
                    && p.active
                    && p.options.iter().any(|o| o.key == "r")
                {
                    let on_back = self.on_event.clone();
                    let on_send = self.on_event.clone();
                    ui::permission_card_reply(
                        ask,
                        input.clone().into_any_element(),
                        move |w, cx| on_back(WinEvent::PermReplyBack(id), w, cx),
                        move |w, cx| on_send(WinEvent::PermReplySend(id), w, cx),
                    )
                    .into_any_element()
                } else {
                    ui::permission_card_with_soon(ask, buttons).into_any_element()
                }
            }
        };
        let content = match it {
            Item::Permission(p) => {
                let asked = ElementId::NamedInteger(p.request_id.clone().into(), p.question as u64);
                div().id(asked).child(content).into_any_element()
            }
            Item::Folder { card: f, .. } => {
                let asked = ElementId::Name(format!("{:?} {} {}", f.driver, f.path, f.seen).into());
                div().id(asked).child(content).into_any_element()
            }
            _ => content,
        };
        let mut main = div().relative().child(content);
        if matches!(it, Item::Permission(_)) {
            main = main.child(self.card_probe(i));
        }
        main = match column {
            Some(c) => main.w(u(c)).flex_none().min_w_0(),
            None => main.flex_1().min_w_0(),
        };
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
        if let (Item::Assistant { .. }, Some(m)) = (it, self.mark(i)) {
            main = main.child(ui::message_mark(m));
        }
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
            .when(
                matches!(it, Item::Permission(_))
                    && i > 0
                    && matches!(items[i - 1], Item::Tool(_) | Item::ToolGroup(_)),
                |d| d.mt(u(PERM_UNDER_TOOL - item_gap(big))),
            )
            .when(rows::time_of(&self.turn_times, i).is_some(), |d| {
                d.pb(u(turn_time_room(big).0))
            })
            .when(self.pulled == Some(i), |d| d.opacity(PULLED_OPACITY))
            .when(self.flash == Some(i), |d| {
                d.bg(color(agent.grey(MESSAGE_FLASH))).rounded(u(8.))
            })
            .child(main);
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
        row.into_any_element()
    }
}
