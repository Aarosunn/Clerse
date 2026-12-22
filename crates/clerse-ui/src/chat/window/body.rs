//! A thread's body: its rows above the composer, or the first-prompt screen.

use super::*;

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

impl ThreadWindow {
    pub(super) fn body(&self) -> AnyElement {
        match &self.win.body {
            Body::Thread { items, composer } => self.thread_body(items, composer),
            _ => self.card_body(),
        }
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
}
