use super::*;

const FIRST_PROMPT_TYPE: f32 = 27.;
const FIRST_PROMPT_GAP: f32 = 16.;
const FIRST_PROMPT_BELOW: f32 = 26.;
const HELLO_RISE: f32 = 6.;
const LIST_KEEPS: f32 = 120.;
const LIST_KEEPS_FOR_A_CARD: f32 = 320.;
const WAITS_GIVE_WAY: f32 = 1000.;

fn first_prompt(mark: gpui::AnyElement, since_clear: Option<f32>) -> gpui::Div {
    let e = since_clear.map_or(1., |ms| clerse_theme::motion::CLEAR_HELLO_IN.at(ms));
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(u(FIRST_PROMPT_GAP))
        .pb(u(FIRST_PROMPT_BELOW))
        .child(div().debug_selector(|| "idle-mark".into()).child(mark))
        .child(
            ui::text(FIRST_PROMPT_TYPE, TEXT)
                .line_height(gpui::relative(1.25))
                .relative()
                .top(u(HELLO_RISE * (1. - e)))
                .opacity(e)
                .child("What are we working on?"),
        )
}

impl ThreadWindow {
    pub(super) fn body(&self) -> AnyElement {
        match &self.win.body {
            Body::Thread { items, composer } => self.thread_body(items, composer),
            _ => self.card_body(),
        }
    }

    fn foot(&self, composer: &Composer, new_chat: bool, big: bool) -> (Option<AnyElement>, f32) {
        match composer {
            Composer::Full { .. } => (self.full_foot(composer, new_chat), ui::COMPOSER_BELOW),
            Composer::Compact { placeholder } => {
                let (inset, size) = if big {
                    (15., TYPE_BODY)
                } else {
                    (10., TYPE_SMALL_WINDOW)
                };
                let c = ui::compact_composer(
                    ui::text(size, TEXT_HINT).child(SharedString::from(placeholder.clone())),
                    self.shown_agent(),
                );
                let c = if big { c.large() } else { c };
                let el = div()
                    .flex_none()
                    .mx(u(inset))
                    .when(big, |d| d.mt(u(4.)))
                    .child(c);
                (Some(el.into_any_element()), if big { 12. } else { 9. })
            }
            Composer::Absent => (None, 0.),
        }
    }

    pub(super) fn fill(&self) -> u32 {
        let fill = self.look().map_or(CHAT_WINDOW, |l| l.fill);
        self.shown_agent().grey(fill)
    }

    fn full_foot(&self, composer: &Composer, new_chat: bool) -> Option<AnyElement> {
        let Composer::Full {
            branch,
            placeholder,
            mode,
            context_tokens,
            agents,
            context_fill,
            context_base,
            context,
            model,
            effort,
            repos,
            copies,
            ..
        } = composer
        else {
            return None;
        };
        let typable = self.look().is_some_and(Look::typable);
        let id = self.win.id;
        let slot: AnyElement = match self.input.as_ref().filter(|_| typable) {
            Some(input) => input.clone().into_any_element(),
            None => {
                let (words, ink) = match &self.draft {
                    Some(text) => (text.clone(), TEXT),
                    None if typable => (placeholder.clone(), TEXT_PLACEHOLDER),
                    None => (placeholder.clone(), SEND_QUIET_INK),
                };
                chat_box()
                    .still(
                        words,
                        (ink, self.shown_agent()),
                        self.roomy(new_chat),
                        &self.box_scroll,
                    )
                    .when(typable, |d| {
                        d.debug_selector(move || format!("box-{id}")).cursor_text()
                    })
                    .into_any_element()
            }
        };
        let turn = turn_runs(&self.win);
        let (model, effort) = match &self.composer_drawn {
            Some(v) => (&v.model, v.effort.as_deref().unwrap_or_default()),
            None => (model, effort.as_str()),
        };
        let state = FullComposer {
            fill: self.fill(),
            agent: self.shown_agent(),
            busy: typable && (turn || agents.all() > 0 && self.box_empty),
            turn,
            agents: *agents,
            branch: branch.clone().into(),
            mode: (*mode).into(),
            context: ui::ContextMeter {
                share: (!context_tokens.is_empty()).then_some(*context_fill),
                inherited: *context_base,
                limit: context.limit,
                warn: context.warn,
                label: context_tokens.clone().into(),
                ..Default::default()
            },
            model: model.clone().into(),
            effort: effort.to_string().into(),
            quiet: !self.selected || self.muted || !typable,
            status: (self.status.clone()).map(|(words, tone)| ui::ComposerStatus {
                words: words.into(),
                tone,
            }),
        };
        let on = self.on_event.clone();
        let composer_w = self.composer_w(new_chat);
        let composer = full_composer(
            slot,
            state,
            self.composer_drawn.as_ref(),
            context,
            composer_w,
            move |h, w, cx| {
                let ev = match h {
                    ui::ComposerHit::Type => WinEvent::Type(id),
                    ui::ComposerHit::Press => WinEvent::Select(id),
                    h => WinEvent::Composer(h),
                };
                on(ev, w, cx);
            },
        );
        let composer = if new_chat {
            composer.empty(self.box_glide())
        } else {
            composer
        };
        let composer = match typable {
            true => self.with_later(composer, composer_w),
            false => composer.off(),
        };
        let composer = match repos {
            Some(repos) => {
                let on = self.on_event.clone();
                composer.folders(repos.clone(), move |hit, w, cx| {
                    on(WinEvent::Repos(id, hit), w, cx);
                })
            }
            None => composer,
        };
        let composer = match copies {
            Some(copies) => {
                let on = self.on_event.clone();
                composer.copies(copies.clone(), move |hit, w, cx| {
                    on(WinEvent::Copies(id, hit), w, cx);
                })
            }
            None => composer,
        };
        let composer = composer.queue(self.queue.iter().map(String::as_str), self.queue_stays);
        let el = div()
            .flex()
            .justify_center()
            .child(div().w(u(composer_w)).min_w_0().child(composer));
        Some(self.glide(el, new_chat))
    }

    fn composer_w(&self, new_chat: bool) -> f32 {
        let w = self.rect().w / self.win.scale;
        let in_thread = match self.expanded {
            Some(_) => full_composer_width(self.body_width()),
            None => composer_width(w),
        };
        if !new_chat {
            return in_thread;
        }
        let (e, to) = (self.box_glide(), empty_composer_width(w));
        in_thread + (to - in_thread) * e
    }

    pub(super) fn box_glide(&self) -> f32 {
        (self.since_clear(self.now)).map_or(1., |ms| clerse_theme::motion::CLEAR_COMPOSER.at(ms))
    }

    fn glide(&self, el: gpui::Div, new_chat: bool) -> AnyElement {
        if self.cleared.is_some() && new_chat {
            FromFoot {
                body: self.body_at.clone(),
                left: 1. - self.box_glide(),
                growth: crate::chat::note_editor::ROOMY_GROWTH + ui::EMPTY_COMPOSER_GROWTH,
                child: el.into_any_element(),
            }
            .into_any_element()
        } else {
            let (n, answer) = self.sends;
            let id = gpui::ElementId::Name(format!("csent-{}-{n}", self.win.id).into());
            match answer {
                Some(SendMove::Glide) => clerse_theme::motion::play(
                    el.relative(),
                    id,
                    clerse_theme::motion::COMPOSER_GLIDE,
                    |d, e| d.top(u(-120. * (1. - e))),
                ),
                Some(SendMove::Recoil) => clerse_theme::motion::timeline(
                    el.relative(),
                    id,
                    clerse_theme::motion::SEND_RECOIL.total_ms(),
                    |d, ms| d.top(u(clerse_theme::motion::send_recoil(ms))),
                ),
                None => el.into_any_element(),
            }
        }
    }

    fn plan_overlay(&self, items: &[Item]) -> Option<gpui::Div> {
        items.iter().enumerate().rev().find_map(|(i, it)| {
            let steps = it.plan_card()?;
            let (me, id, row) = (self.me.clone(), self.win.id, self.row(i));
            let (on_pin, on_x) = (self.on_event.clone(), self.on_event.clone());
            let card = ui::plan_float(
                ("plan-float", self.win.id as usize),
                ui::PlanFloat {
                    agent: self.shown_agent(),
                    steps: steps
                        .iter()
                        .map(|s| (s.text.clone(), s.state.into()))
                        .collect(),
                    reply_runs: self.win.turn_time.is_some(),
                    open: self.plan_open,
                    on_toggle: Rc::new(move |_, cx| {
                        if let Some(m) = me.as_ref().and_then(gpui::WeakEntity::upgrade) {
                            m.update(cx, |t, cx| {
                                t.plan_open = !t.plan_open;
                                cx.notify();
                            });
                        }
                    }),
                    on_pin: Rc::new(move |w, cx| {
                        let hit = RowHit::Tool(ToolClick::PinPlan);
                        on_pin(WinEvent::Row(id, row, hit), w, cx);
                    }),
                    on_dismiss: Rc::new(move |w, cx| {
                        let hit = RowHit::Tool(ToolClick::DismissPlan);
                        on_x(WinEvent::Row(id, row, hit), w, cx);
                    }),
                },
            );
            Some(
                div()
                    .absolute()
                    .top(u(10. + self.plan_below()))
                    .left(u(14.))
                    .right(u(14.))
                    .flex()
                    .justify_end()
                    .child(card),
            )
        })
    }

    pub(super) fn thread_body(&self, items: &[Item], composer: &Composer) -> AnyElement {
        let items = &*self.revealed_items(items);
        let full = matches!(composer, Composer::Full { .. });
        let messages = self.rows_are(Rows::Messages);
        let new_chat = full && asks_first(&self.win);
        let (foot, below) = self.foot(composer, new_chat, full);
        let waits = full
            .then(|| self.waits(self.composer_w(new_chat)))
            .flatten();
        let waits = waits.map(|w| {
            let mut w = w.self_center();
            w.style().flex_shrink = Some(WAITS_GIVE_WAY);
            w
        });
        if new_chat {
            return div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .pb(u(self.rect().h / self.win.scale * 0.05))
                .child(self.body_probe())
                .child(first_prompt(self.idle_mark(), self.since_clear(self.now)).flex_none())
                .children(waits)
                .children(foot)
                .into_any_element();
        }
        let column = (full && messages).then(|| self.reading().column);
        let asks = items.iter().any(is_card);
        let keeps = if asks {
            LIST_KEEPS_FOR_A_CARD
        } else {
            LIST_KEEPS
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .pb(u(below))
            .children(self.held_about())
            .children(self.side_facts())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .when(waits.is_some(), |d| d.flex_basis(u(keeps)))
                    .when(full, |d| d.mb(u(-COMPOSER_TAB_H)))
                    .child(self.thread_list(items, full, column).size_full())
                    .when(messages, |d| d.child(ui::list_fade(self.fill())))
                    .children(self.talk.sticky.take())
                    .children(self.talk_views())
                    .when(!messages, |d| {
                        d.bg(color(self.shown_agent().grey(SHELL_SURFACE)))
                    })
                    .children(self.to_end())
                    .children(full.then(|| self.plan_overlay(items)).flatten())
                    .children(self.cover_leaving()),
            )
            .children(waits)
            .children(foot)
            .into_any_element()
    }
}

impl ThreadWindow {
    fn body_probe(&self) -> impl IntoElement + use<> {
        let at = self.body_at.clone();
        canvas(move |b, _, _| at.set(b), |_, _, _, _| {})
            .absolute()
            .top_0()
            .left_0()
            .size_full()
    }
}

struct FromFoot {
    body: Rc<Cell<Bounds<Pixels>>>,
    left: f32,
    growth: f32,
    child: AnyElement,
}

impl gpui::Element for FromFoot {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let px = window.rem_size() / 16.;
        let foot = self.body.get().bottom() - px * ui::COMPOSER_BELOW;
        let end = bounds.bottom() + px * (self.growth * self.left / 2.);
        let down = end + (foot - end) * self.left - bounds.bottom();
        window.with_element_offset(gpui::point(gpui::px(0.), down), |w| {
            self.child.prepaint(w, cx)
        });
    }
    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
