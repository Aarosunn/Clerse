use super::*;

const QUEUE_SLIDE_FROM: f32 = 44.;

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
        let rises = matches!(it, Item::User { .. });
        let handoff =
            rises && self.queue_slide > 0 && i + 1 >= self.rows.ids().len().saturating_sub(1);
        if handoff {
            return motion::play(
                div().relative().child(el),
                gpui::ElementId::Name(
                    format!("qslide-{}-{}-{}", self.win.id, self.queue_slide, k.node).into(),
                ),
                motion::QUEUE_SLIDE,
                move |d, e| d.top(u(QUEUE_SLIDE_FROM * (1. - e))),
            );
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
        let trail = (!parts.is_empty())
            .then(|| ui::Trail::new(div().flex().items_center().children(parts), w));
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

    fn formula_buttons(
        &self,
        row: RowId,
        fixes: Option<&ui::FormulaFixes>,
    ) -> Option<ui::FormulaButtons> {
        let mut clicks = self.formula_clicks.borrow_mut();
        let on_click = clicks.entry(row).or_insert_with(|| {
            let (id, on) = (self.win.id, self.on_event.clone());
            Rc::new(move |broken, w, cx| {
                on(WinEvent::Row(id, row, RowHit::Formula(broken)), w, cx);
            })
        });
        Some(ui::FormulaButtons {
            fixes: fixes?.clone(),
            on_click: on_click.clone(),
        })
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
                    let ink = if *unsent { UNSENT_TEXT } else { TEXT };
                    let formulas =
                        ui::words_with_formulas(("formulas", i), blocks, bsize, ink, agent);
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
                            let files =
                                crate::chat::pictures::sent_files(files, pictures, agent, drawn);
                            div().child(files).child(md).into_any_element()
                        }
                    };
                    let fit = match (&pill, column) {
                        (Some(_), Some(c)) => ui::bubble_capped(
                            said,
                            bsize,
                            self.mark(i),
                            agent,
                            (c - ATTEMPTS_ROOM).max(40.),
                        ),
                        _ => ui::bubble_fit(said, bsize, self.mark(i), agent),
                    }
                    .child(self.drawn_probe(i));
                    let bubble = match unsent {
                        true => ui::bubble_unsent(fit, agent).into_any_element(),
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
                after,
                streaming,
                fixes,
                ..
            } => {
                let meta = self.reply_meta.get(i).copied().unwrap_or_default();
                if meta.hidden {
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
                if let Some(ed) = self.msg_editor(i, size) {
                    ed
                } else {
                    let mut md_el =
                        ui::markdown_shared(blocks.clone(), size)
                            .agent(agent)
                            .fade(self.fade_of(i))
                            .kept(column.unwrap_or(self.body_width()), *streaming)
                            .figures((self.draws_figures).then(|| {
                                crate::figures::of_row(&self.figures, row_key, *streaming)
                            }))
                            .formulas(self.formula_buttons(row_key, fixes.as_ref()))
                            .id(("md", i));
                    if let Some(m) = md {
                        md_el = md_el.span(m.span).on_block_height(m.seen);
                    }
                    self.reply_after(md_el, after, meta, i, big)
                }
            }
            Item::Tool(_)
            | Item::ToolGroup(_)
            | Item::Changed(_)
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
                let retries =
                    (self.look()).is_none_or(|l| l.message_actions.contains(&ui::MsgAction::Retry));
                let handler = (retries || !matches!(it, Item::Failed { .. })).then_some(handler);
                let whole = big || self.rows_are(crate::chat::pane::Rows::Output);
                let of_call = self
                    .anchored
                    .iter()
                    .any(|l| l.item == i && l.call.is_some());
                let line_from = of_call.then_some(|call| self.line_probes(i, Some(call)).collect());
                tool_view(
                    it,
                    (if whole { TYPE_TOOL_ROW } else { TYPE_TOOL_LINE }, agent),
                    &format!("{id}-{i}"),
                    handler,
                    true,
                    self.lit_line == Some(i),
                    line_from,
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
            Item::Folder(f, later) => {
                use clerse_protocol::{
                    Driver,
                    FolderChoice::{No, Yes},
                };
                let later_answer = ("Not now", "later", None);
                let title = crate::derive::folder_title(f.driver);
                let (answers, note) = match f.driver {
                    Driver::Antigravity => (
                        vec![("Start anyway", "yes", Some(Yes)), later_answer],
                        match later {
                            true => {
                                "What you sent waits for the answer. Not now sends nothing and puts it \
                                 back in its text box. Asked again only when one of these files is new \
                                 or changed; an AGENTS.md or GEMINI.md, only when it is new."
                            }
                            false => {
                                "The agent waits for the answer. Asked again only when one of these \
                                 files is new or changed; an AGENTS.md or GEMINI.md, only when it is \
                                 new."
                            }
                        },
                    ),
                    _ => (
                        vec![
                            ("Yes, use them", "yes", Some(Yes)),
                            ("No, leave them out", "no", Some(No)),
                            later_answer,
                        ],
                        crate::derive::FOLDER_NOTE,
                    ),
                };
                let about = (f.driver, f.path.to_string());
                let given = answers.into_iter().filter(|a| *later || a.2.is_some());
                let buttons = given.map(|(label, name, choice)| {
                    ui::perm_button(label, choice == Some(Yes))
                        .id(("folder", name.len()))
                        .debug_selector(move || format!("folder-{name}-{id}"))
                        .on_click(self.emit_click(WinEvent::Folder(id, about.clone(), choice)))
                        .into_any_element()
                });
                let parts = f.parts.iter().map(|p| (p.label.clone(), p.texts.clone()));
                ui::folder_card(title, parts, f.question.clone(), buttons, note, agent)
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
                let command = if p.whole { "" } else { &p.command };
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
                    command,
                    time_left: &time_left,
                    soon: ui::perm_timeout_soon(p.seconds_left),
                    preview: facts,
                    agent,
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
            Item::Folder(f, _) => {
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
        if (self.anchored.iter()).any(|l| l.item == i && l.call.is_none()) {
            main = main.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(u(size * PROSE_LINE))
                    .children(self.line_probes(i, None)),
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
