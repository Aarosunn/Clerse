//! A thread's body: its rows above the composer, or a new chat's first-prompt screen.

use super::*;

/// Size of the first-prompt question (artifact `.chello`: 27 px regular).
const FIRST_PROMPT_TYPE: f32 = 27.;
/// Space from the mark to the question, and from the question to the composer card
/// (`.cwin.empty .cwin-msgs`: `gap: 16px`, `padding-bottom: 26px`).
const FIRST_PROMPT_GAP: f32 = 16.;
const FIRST_PROMPT_BELOW: f32 = 26.;
/// How far the question rises as it comes in after `/clear` (page `translateY(6px)`).
const HELLO_RISE: f32 = 6.;

/// An empty thread's middle: the idling mark (the page's brick and cream) and the question,
/// centred in the space the messages will fill. `since_clear`: the question comes in ([`HELLO_RISE`]
/// px up).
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
        .child(mark)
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

    /// What stands between the list and the window's edge, and how far from the edge it stands.
    fn foot(&self, composer: &Composer, new_chat: bool, big: bool) -> (Option<AnyElement>, f32) {
        match composer {
            Composer::Full { .. } => (self.full_foot(composer, new_chat), ui::COMPOSER_BELOW),
            Composer::Compact { placeholder } => {
                let (inset, size) = if big {
                    (15., TYPE_BODY)
                } else {
                    (10., TYPE_SMALL_WINDOW)
                };
                let c = ui::Composer::compact(
                    ui::text(size, TEXT_HINT).child(SharedString::from(placeholder.clone())),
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

    /// The whole composer: the live one, or greyed in a window nobody types in.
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
        } = composer
        else {
            return None;
        };
        let typable = self.look().is_some_and(Look::typable);
        let slot: AnyElement = match (self.input.as_ref().filter(|_| typable), &self.draft) {
            (Some(i), _) => i.clone().into_any_element(),
            // As high as the editor makes it.
            (None, Some(text)) => ui::text(TYPE_BODY, TEXT)
                .line_height(gpui::relative(COMPOSER_LINE))
                .max_h(u(CHAT_MAX_H))
                .overflow_hidden()
                .child(text.clone())
                .into_any_element(),
            (None, None) => ui::text(
                TYPE_BODY,
                if typable {
                    TEXT_PLACEHOLDER
                } else {
                    SEND_QUIET_INK
                },
            )
            .child(placeholder.clone())
            .into_any_element(),
        };
        let id = self.win.id;
        // Where the text box comes when this window is selected.
        let slot = if typable && self.input.is_none() {
            div()
                .debug_selector(move || format!("box-{id}"))
                .w_full()
                .cursor_text()
                .child(slot)
                .into_any_element()
        } else {
            slot
        };
        let turn = turn_runs(&self.win);
        let own = || (model.clone(), effort.clone());
        let (model, effort) = self.picked.clone().unwrap_or_else(own);
        let state = FullComposer {
            fill: self.look().map_or(WINDOW, |l| l.fill),
            // While only agents work a message can be sent: then the button is for that.
            busy: typable && (turn || *agents > 0 && self.box_empty),
            turn,
            agents: *agents,
            branch: branch.clone().into(),
            mode: (*mode).into(),
            context: ui::ContextMeter {
                share: (!context_tokens.is_empty()).then_some(*context_fill),
                inherited: *context_base,
                warn: context.warn,
                label: context_tokens.clone().into(),
                open: false,
            },
            model: model.into(),
            effort: effort.into(),
            // One window has the colour.
            quiet: !self.selected || self.muted || !typable,
            status: self.status.clone().map(|(s, e)| (s.into(), e)),
        };
        let on = self.on_event.clone();
        let w = self.rect().w / self.win.scale;
        // The box's width: 16 px in from the sides and at most 712 px (a new chat's card: 540),
        // or full screen's column.
        let in_thread = match self.expanded {
            Some(_) => full_composer_width(self.body_width()),
            None => composer_width(w),
        };
        let composer_w = if new_chat {
            let (e, to) = (self.box_glide(), empty_composer_width(w));
            in_thread + (to - in_thread) * e
        } else {
            in_thread
        };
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
                on(ev, w, cx)
            },
        );
        let composer = if new_chat {
            composer.empty(self.box_glide())
        } else {
            composer
        };
        let composer = if typable { composer } else { composer.off() };
        let composer = composer.queue(
            self.queue
                .iter()
                .map(|l| SharedString::from(l.clone()))
                .collect(),
        );
        let el = div()
            .flex()
            .justify_center()
            .child(div().w(u(composer_w)).child(composer));
        Some(self.glide(el, new_chat))
    }

    /// How far the box of a chat just cleared is on its way from the foot to the middle, 0..1: its
    /// place, width, height and corners all go by this (page: one `animate` call).
    pub(super) fn box_glide(&self) -> f32 {
        (self.since_clear(self.now)).map_or(1., |ms| clerse_theme::motion::CLEAR_COMPOSER.at(ms))
    }

    /// The composer moving: after `/clear`, after a chat's first send, after any send.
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

    /// The floating plan card at the top right while the thread has a plan (UX page `.cprog`,
    /// M41/M42): its head folds and unfolds the steps.
    fn plan_overlay(&self, items: &[Item]) -> Option<gpui::Div> {
        items.iter().enumerate().rev().find_map(|(i, it)| {
            let steps = it.plan_card()?;
            let (me, id, row) = (self.me.clone(), self.win.id, self.row(i));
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
                        let hit = RowHit::Tool(ToolClick::PinPlan);
                        on_pin(WinEvent::Row(id, row, hit), w, cx)
                    }),
                    on_dismiss: Rc::new(move |w, cx| {
                        let hit = RowHit::Tool(ToolClick::DismissPlan);
                        on_x(WinEvent::Row(id, row, hit), w, cx)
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
        })
    }

    /// Every kind's body: the row about the window, the list, the text box if it has one.
    pub(super) fn thread_body(&self, items: &[Item], composer: &Composer) -> AnyElement {
        let items = &*self.revealed_items(items);
        let full = matches!(composer, Composer::Full { .. });
        let messages = self.rows_are(Rows::Messages);
        let new_chat = full && asks_first(&self.win);
        // The front window of a stack reads at main-thread size too (canvas-2).
        let big = full || !self.stack_back.is_empty();
        let (foot, below) = self.foot(composer, new_chat, big);
        // A chat with nothing in it yet asks what we are working on (owner's preview, after
        // Claude's first-prompt screen); the prompt and composer sit centred together.
        if new_chat {
            return div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                // `.cwin.empty .cwin-body { padding-bottom: 5% }`
                .pb(u(self.rect().h / self.win.scale * 0.05))
                .child(self.body_probe())
                .child(first_prompt(self.idle_mark(), self.since_clear(self.now)).flex_none())
                .children(foot)
                .into_any_element();
        }
        let column = (full && messages).then(|| self.reading().column);
        let fill = self.look().map_or(WINDOW, |l| l.fill);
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
                    // The messages run on under the box's branch tab, up to the box itself.
                    .when(full, |d| d.mb(u(-COMPOSER_TAB_H)))
                    .child(self.thread_list(items, big, column).size_full())
                    .when(messages, |d| d.child(ui::list_fade(fill)))
                    .when(!messages, |d| d.bg(color(SHELL_SURFACE)))
                    .children(self.to_end())
                    .children(full.then(|| self.plan_overlay(items)).flatten())
                    .children(self.cover_leaving()),
            )
            .children(foot)
            .into_any_element()
    }
}

impl ThreadWindow {
    /// Keeps where the body is this frame; prepainted before the box that asks ([`FromFoot`]).
    fn body_probe(&self) -> impl IntoElement + use<> {
        let at = self.body_at.clone();
        canvas(move |b, _, _| at.set(b), |_, _, _, _| {})
            .absolute()
            .top_0()
            .left_0()
            .size_full()
    }
}

/// The box of a chat just cleared, drawn on its way from where a thread's composer stands (the
/// body's foot) to its own place. Where that is, only layout knows, so it is moved in prepaint; its
/// clicks move with it.
struct FromFoot {
    body: Rc<Cell<Bounds<Pixels>>>,
    /// How much of the way is left, 0..1.
    left: f32,
    /// How much taller the box gets on its way (design px).
    growth: f32,
    child: AnyElement,
}

impl IntoElement for FromFoot {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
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
        // The body centres the box and what is above it, so what the box still has to grow puts
        // half of that below where it stands now: the way ends there.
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
