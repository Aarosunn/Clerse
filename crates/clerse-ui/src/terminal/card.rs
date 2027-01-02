use super::selecting::Gap;
use super::{CardTerminal, Questions, ShownOutput, keys};
use clerse_protocol::MAX_TEXT_BYTES;
use clerse_term::{
    Direction, Focus, Key, KeyAction, KeyEvent, MouseAction, MouseButton, MouseEvent, Place, Text,
};
use clerse_theme::components::{
    StillRunning, TerminalCardHit, TerminalGrid, TerminalSize, TerminalText, mono, terminal_card,
    terminal_screen, text,
};
use clerse_theme::tokens::*;
use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, Hitbox, HitboxBehavior, Keystroke, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, ScrollEvent, SharedString, Subscription, Task, UTF16Selection,
    Window, canvas, div, point, prelude::*, px, size,
};
use std::{
    cell::Cell,
    collections::VecDeque,
    fmt,
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};

const WORKS_FOR: Duration = Duration::from_millis(4);
const PAUSE: Duration = Duration::from_millis(16);
const ROLLS_EVERY: Duration = Duration::from_millis(60);
const TAKES_EVERY: Duration = Duration::from_millis(250);
const PAGE: f32 = 0.9;
const ROWS_A_WHEEL_STEP: f32 = 3.;
const CELL_W: f32 = TYPE_TERMINAL * MONO_ADVANCE;

#[derive(Clone, PartialEq, Eq)]
pub enum CardTells {
    Write(Vec<u8>),
    Size(TerminalSize),
    SendToChat(String),
    Close { anyway: bool },
}

impl fmt::Debug for CardTells {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Write(bytes) => write!(f, "Write({} bytes)", bytes.len()),
            Self::Size(size) => write!(f, "Size({size:?})"),
            Self::SendToChat(text) => write!(f, "SendToChat({} bytes)", text.len()),
            Self::Close { anyway } => write!(f, "Close(anyway: {anyway})"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CardIs {
    Held(Point<Pixels>),
    WithKeys,
    WithoutKeys,
}

#[derive(Default)]
pub struct KeptOutput<'a> {
    pub start_after_a_cut: Option<&'a [u8]>,
    pub shown: &'a [ShownOutput<'a>],
}

struct Waiting {
    printed: Vec<u8>,
    taken: usize,
    questions: Questions,
}

struct Rolling {
    rows: isize,
    to: Gap,
    _task: Task<()>,
}

#[derive(Clone, Copy)]
struct SeenAt {
    corner: Point<Pixels>,
    height: Pixels,
    zoom: f32,
}

pub struct TerminalCardView {
    id: u64,
    name: SharedString,
    size: (f32, f32),
    fills_its_place: bool,
    running: bool,
    escape_ends_a_drag: Rc<Cell<bool>>,
    has_told_its_size: bool,
    pub(super) terminal: CardTerminal,
    pub(super) text: Option<TerminalText>,
    is_text_old: bool,
    rest_after_taking: Option<Task<()>>,
    waiting: VecDeque<Waiting>,
    pause: Option<Task<()>>,
    focus: FocusHandle,
    has_keys: bool,
    keys_down: Vec<(String, Key)>,
    composed: String,
    buttons_of_the_program: Vec<MouseButton>,
    wheel: f32,
    rolling: Option<Rolling>,
    asks: Option<StillRunning>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<CardTells> for TerminalCardView {}
impl EventEmitter<CardIs> for TerminalCardView {}

impl Focusable for TerminalCardView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn cells_in(card: (f32, f32)) -> TerminalSize {
    let beside = 2. * WINDOW_BORDER;
    let room = size(
        px(card.0 - beside),
        px(card.1 - beside - VIEW_CARD_TAB_H - TERMINAL_FOOT_H),
    );
    TerminalGrid::at(px(16.)).fits(room)
}

impl TerminalCardView {
    pub fn new(
        id: u64,
        name: impl Into<SharedString>,
        size: (f32, f32),
        kept: &KeptOutput<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let was_cut = kept.start_after_a_cut.is_some();
        cx.defer_in(window, move |card, _, cx| {
            card.tell_the_first_size(was_cut, cx);
        });
        let start = kept.start_after_a_cut.unwrap_or_default();
        let mut card = Self {
            id,
            name: name.into(),
            size,
            fills_its_place: false,
            running: false,
            escape_ends_a_drag: Rc::default(),
            has_told_its_size: false,
            terminal: CardTerminal::open(start, kept.shown, cells_in(size)),
            text: None,
            is_text_old: true,
            rest_after_taking: None,
            waiting: VecDeque::new(),
            pause: None,
            has_keys: false,
            keys_down: vec![],
            composed: String::new(),
            buttons_of_the_program: vec![],
            wheel: 0.,
            rolling: None,
            asks: None,
            _subscriptions: [
                cx.on_focus(&focus, window, |card, _, cx| card.keys_came(cx)),
                cx.on_blur(&focus, window, Self::keys_went),
                Self::before_all_shortcuts(cx),
            ],
            focus,
        };
        card.changed(cx);
        card
    }

    fn tell_the_first_size(&mut self, was_cut: bool, cx: &mut Context<Self>) {
        let size = self.terminal.size();
        if was_cut && self.terminal.shows_a_full_screen_program() {
            let rows = size.rows - 1;
            cx.emit(CardTells::Size(TerminalSize { rows, ..size }));
        }
        cx.emit(CardTells::Size(size));
        self.has_told_its_size = true;
    }

    pub fn stands_in_a_window(mut self, escape_ends_a_drag: Rc<Cell<bool>>) -> Self {
        self.fills_its_place = true;
        self.escape_ends_a_drag = escape_ends_a_drag;
        self
    }

    pub fn set_name(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.name != name {
            self.name = SharedString::from(name.to_string());
            cx.notify();
        }
    }

    pub fn set_running(&mut self, on: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.running, on) != on {
            cx.notify();
        }
    }

    pub fn set_size(&mut self, size: (f32, f32), cx: &mut Context<Self>) {
        if size == self.size {
            return;
        }
        self.size = size;
        let cells = cells_in(size);
        if cells != self.terminal.size() {
            let answers = self.terminal.resize(cells, Questions::Answer);
            self.rolling = None;
            if self.has_told_its_size {
                cx.emit(CardTells::Size(cells));
            }
            self.write(answers, cx);
        }
        self.changed(cx);
    }

    pub fn ask_before_closing(
        &mut self,
        running: StillRunning,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.asks = Some(running);
        self.composed.clear();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn print(&mut self, printed: &[u8], questions: Questions, cx: &mut Context<Self>) {
        match self.waiting.back_mut() {
            Some(last) if last.questions == questions => {
                last.printed.drain(..std::mem::take(&mut last.taken));
                last.printed.extend(printed);
            }
            _ => self.waiting.push_back(Waiting {
                printed: printed.into(),
                taken: 0,
                questions,
            }),
        }
        if self.pause.is_none() {
            self.take_what_waits(cx);
        }
    }

    pub fn has_shown_all(&self) -> bool {
        self.waiting.is_empty()
    }

    fn take_what_waits(&mut self, cx: &mut Context<Self>) {
        let mut left = WORKS_FOR;
        while let Some(next) = self.waiting.front_mut().filter(|_| !left.is_zero()) {
            let begins = Instant::now();
            let printed = &next.printed[next.taken..];
            let (taken, answers) = self.terminal.print_for(left, printed, next.questions);
            left = left.saturating_sub(begins.elapsed());
            next.taken += taken;
            if next.taken == next.printed.len() {
                self.waiting.pop_front();
            }
            self.write(answers, cx);
        }
        self.changed(cx);
        self.pause = Some(cx.spawn(async move |card, cx| {
            cx.background_executor().timer(PAUSE).await;
            card.update(cx, |card, cx| {
                card.pause = None;
                if card.waiting.is_empty() {
                    card.take_the_text_once_quiet(cx);
                } else {
                    card.take_what_waits(cx);
                }
            })
            .ok();
        }));
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.is_text_old = true;
        if self.rest_after_taking.is_none() {
            self.take_the_text(cx);
        }
        cx.notify();
    }

    fn selection_changed(&mut self, cx: &mut Context<Self>) {
        self.take_the_text(cx);
        cx.notify();
    }

    fn take_the_text(&mut self, cx: &mut Context<Self>) {
        let taken = self.terminal.take(MAX_TEXT_BYTES as usize);
        let text = taken.map(|taken| TerminalText {
            name: taken.name.into(),
            lines: taken.lines as u64,
        });
        if self.text != text {
            self.text = text;
            cx.notify();
        }
        self.is_text_old = false;
        self.rest_after_taking = Some(cx.spawn(async move |card, cx| {
            cx.background_executor().timer(TAKES_EVERY).await;
            card.update(cx, |card, cx| {
                card.rest_after_taking = None;
                card.take_the_text_once_quiet(cx);
            })
            .ok();
        }));
    }

    fn take_the_text_once_quiet(&mut self, cx: &mut Context<Self>) {
        let is_quiet = self.pause.is_none() && self.rest_after_taking.is_none();
        if is_quiet && self.is_text_old {
            self.take_the_text(cx);
        }
    }

    fn write(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if !bytes.is_empty() {
            cx.emit(CardTells::Write(bytes));
        }
    }

    fn write_typed(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if !bytes.is_empty() {
            self.rolling = None;
            self.terminal.end_selecting();
            self.terminal.unselect();
            self.terminal.scroll_to_end();
            self.write(bytes, cx);
            self.changed(cx);
        }
    }

    fn write_text(&mut self, text: String, cx: &mut Context<Self>) {
        if self.asks.is_none() {
            let bytes = self.terminal.text(&Text(text));
            self.write_typed(bytes, cx);
        }
    }

    fn before_all_shortcuts(cx: &mut Context<Self>) -> Subscription {
        let card = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            let Some(card) = card.upgrade() else { return };
            if event.keystroke.key == "escape" && card.read(cx).escape_ends_a_drag.get() {
                return;
            }
            if card.read(cx).focus.is_focused(window) && !event.keystroke.is_modifier_key() {
                cx.stop_propagation();
                card.update(cx, |card, cx| card.key_down(&event.keystroke, cx));
            }
        })
    }

    fn key_down(&mut self, typed: &Keystroke, cx: &mut Context<Self>) {
        if self.asks.is_some() {
            match typed.key.as_str() {
                "enter" => self.close_anyway(cx),
                "escape" => {
                    self.asks = None;
                    cx.notify();
                }
                _ => {}
            }
            return;
        }
        if let Some(letter) = &typed.key_char
            && !self.composed.is_empty()
        {
            self.composed.clear();
            cx.notify();
            if typed.modifiers.is_subset_of(&gpui::Modifiers::shift()) {
                return self.write_text(letter.clone(), cx);
            }
        }
        match keys::for_card(typed) {
            Some(keys::ForCard::CopyOrInterrupt) if self.terminal.has_selection() => self.copy(cx),
            Some(keys::ForCard::Copy) => self.copy(cx),
            Some(keys::ForCard::Paste) => self.paste(cx),
            Some(keys::ForCard::PageUp) => self.scroll(-self.page(), cx),
            Some(keys::ForCard::PageDown) => self.scroll(self.page(), cx),
            Some(keys::ForCard::CopyOrInterrupt) | None => self.key_for_the_program(typed, cx),
        }
    }

    fn key_for_the_program(&mut self, typed: &Keystroke, cx: &mut Context<Self>) {
        let text = Text(typed.key_char.clone().unwrap_or_default());
        let Some(key) = keys::key(typed) else {
            return self.write_text(text.0, cx);
        };
        let is_down = self.keys_down.iter().any(|(name, _)| *name == typed.key);
        let action = if is_down {
            KeyAction::Repeat
        } else {
            KeyAction::Press
        };
        let bytes = self.terminal.key(&KeyEvent {
            key,
            modifiers: keys::modifiers(typed.modifiers),
            action,
            text,
        });
        if !is_down && !bytes.is_empty() {
            self.keys_down.push((typed.key.clone(), key));
        }
        self.write_typed(bytes, cx);
    }

    fn key_up(&mut self, released: &Keystroke, cx: &mut Context<Self>) {
        let mut down = self.keys_down.iter();
        if let Some(nth) = down.position(|(name, _)| *name == released.key) {
            let (_, key) = self.keys_down.remove(nth);
            let bytes = self.terminal.key(&KeyEvent {
                key,
                modifiers: keys::modifiers(released.modifiers),
                action: KeyAction::Release,
                text: Text::default(),
            });
            self.write(bytes, cx);
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.terminal.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.terminal.unselect();
            self.selection_changed(cx);
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let bytes = self.terminal.paste(&Text(text));
            self.write_typed(bytes, cx);
        }
    }

    fn page(&self) -> isize {
        (self.terminal.size().rows as f32 * PAGE) as isize
    }

    fn scroll(&mut self, rows: isize, cx: &mut Context<Self>) {
        self.terminal.scroll(rows);
        self.changed(cx);
    }

    fn keys_came(&mut self, cx: &mut Context<Self>) {
        self.has_keys = true;
        cx.emit(CardIs::WithKeys);
        let bytes = self.terminal.focus(Focus::Gained);
        self.write(bytes, cx);
        cx.notify();
    }

    fn keys_went(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.has_keys = false;
        cx.emit(CardIs::WithoutKeys);
        self.keys_down.clear();
        self.composed.clear();
        let bytes = self.terminal.focus(Focus::Lost);
        self.write(bytes, cx);
        cx.notify();
        let is_out_of_sight = window.is_window_active() && self.focus.is_focused(window);
        if is_out_of_sight {
            window.blur(cx);
        }
    }

    fn close_anyway(&mut self, cx: &mut Context<Self>) {
        self.asks = None;
        cx.emit(CardTells::Close { anyway: true });
        cx.notify();
    }

    fn hit(&mut self, hit: TerminalCardHit, window: &mut Window, cx: &mut Context<Self>) {
        match hit {
            TerminalCardHit::Hold(at) => {
                window.focus(&self.focus, cx);
                cx.emit(CardIs::Held(at));
            }
            TerminalCardHit::Rename => {}
            TerminalCardHit::Close => cx.emit(CardTells::Close { anyway: false }),
            TerminalCardHit::CloseAnyway => self.close_anyway(cx),
            TerminalCardHit::Keep => {
                self.asks = None;
                window.focus(&self.focus, cx);
            }
            TerminalCardHit::ToEnd => {
                self.terminal.scroll_to_end();
                window.focus(&self.focus, cx);
            }
            TerminalCardHit::Send => {
                if let Some(taken) = self.terminal.take(MAX_TEXT_BYTES as usize) {
                    cx.emit(CardTells::SendToChat(taken.text));
                    self.terminal.unselect();
                }
            }
        }
        self.selection_changed(cx);
    }

    fn cell(&self, at: Point<Pixels>, seen: SeenAt) -> Place {
        let cell = seen.grid().cell_at(self.terminal.size(), at - seen.corner);
        Place {
            column: cell.column as u16,
            row: cell.row as u16,
        }
    }

    fn gap(&self, at: Point<Pixels>, seen: SeenAt) -> Gap {
        let TerminalSize { columns, rows } = self.terminal.size();
        let columns = columns + 1;
        let half_a_cell = point(px(CELL_W / 2. * seen.zoom), px(0.));
        let at = at - seen.corner + half_a_cell;
        let cell = seen.grid().cell_at(TerminalSize { columns, rows }, at);
        Gap {
            row_in_sight: cell.row as isize,
            cells_before: cell.column,
        }
    }

    fn tell_the_program(
        &mut self,
        action: MouseAction,
        modifiers: gpui::Modifiers,
        at: Place,
        cx: &mut Context<Self>,
    ) {
        let bytes = self.terminal.mouse(MouseEvent {
            action,
            column: at.column,
            row: at.row,
            modifiers: keys::modifiers(modifiers),
        });
        self.write(bytes, cx);
    }

    fn mouse_down(
        &mut self,
        press: &MouseDownEvent,
        seen: SeenAt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(button) = keys::mouse_button(press.button) else {
            return;
        };
        let is_for_the_program = !press.modifiers.shift && self.terminal.wants_mouse();
        if !is_for_the_program && button != MouseButton::Left {
            return;
        }
        cx.stop_propagation();
        window.focus(&self.focus, cx);
        let at = self.cell(press.position, seen);
        if is_for_the_program {
            if !self.buttons_of_the_program.contains(&button) {
                self.buttons_of_the_program.push(button);
            }
            return self.tell_the_program(MouseAction::Press(button), press.modifiers, at, cx);
        }
        match press.click_count {
            0 | 1 => {
                let from = self.gap(press.position, seen);
                self.terminal.begin_selecting(from);
            }
            2 => self.terminal.select_word(at),
            _ => self.terminal.select_line(at),
        }
        self.selection_changed(cx);
    }

    fn holds_the_mouse(&self) -> bool {
        self.terminal.is_selecting() || !self.buttons_of_the_program.is_empty()
    }

    fn mouse_move(&mut self, pointer: &MouseMoveEvent, seen: SeenAt, cx: &mut Context<Self>) {
        if pointer.pressed_button.is_none() && self.holds_the_mouse() {
            self.let_all_go(pointer.position, seen, cx);
        }
        if self.terminal.is_selecting() {
            let to = self.gap(pointer.position, seen);
            self.terminal.select_to(to);
            self.roll(seen.rows_outside(pointer.position), to, cx);
            self.changed(cx);
        } else if !pointer.modifiers.shift || self.holds_the_mouse() {
            let held = self.buttons_of_the_program.last().copied();
            let at = self.cell(pointer.position, seen);
            self.tell_the_program(MouseAction::Move { held }, pointer.modifiers, at, cx);
        }
    }

    fn mouse_up(&mut self, release: &MouseUpEvent, seen: SeenAt, cx: &mut Context<Self>) {
        let button = keys::mouse_button(release.button);
        if button == Some(MouseButton::Left) && self.terminal.is_selecting() {
            return self.end_selecting(cx);
        }
        let mut held = self.buttons_of_the_program.iter();
        if let Some(nth) = held.position(|held| Some(*held) == button) {
            let button = self.buttons_of_the_program.remove(nth);
            let at = self.cell(release.position, seen);
            self.tell_the_program(MouseAction::Release(button), release.modifiers, at, cx);
        }
    }

    fn let_all_go(&mut self, at: Point<Pixels>, seen: SeenAt, cx: &mut Context<Self>) {
        self.end_selecting(cx);
        let at = self.cell(at, seen);
        for button in std::mem::take(&mut self.buttons_of_the_program) {
            let none = gpui::Modifiers::none();
            self.tell_the_program(MouseAction::Release(button), none, at, cx);
        }
    }

    fn end_selecting(&mut self, cx: &mut Context<Self>) {
        self.rolling = None;
        self.terminal.end_selecting();
        self.selection_changed(cx);
    }

    fn roll(&mut self, rows: isize, to: Gap, cx: &mut Context<Self>) {
        if rows == 0 {
            self.rolling = None;
        } else if let Some(rolling) = &mut self.rolling {
            (rolling.rows, rolling.to) = (rows, to);
        } else {
            let _task = cx.spawn(async move |card, cx| {
                loop {
                    cx.background_executor().timer(ROLLS_EVERY).await;
                    if card.update(cx, Self::roll_on).is_err() {
                        return;
                    }
                }
            });
            self.rolling = Some(Rolling { rows, to, _task });
        }
    }

    fn roll_on(&mut self, cx: &mut Context<Self>) {
        if let Some(Rolling { rows, to, .. }) = self.rolling {
            self.terminal.scroll(rows);
            self.terminal.select_to(to);
            self.changed(cx);
        }
    }

    fn wheel(&mut self, turned: &ScrollEvent, seen: SeenAt, cx: &mut Context<Self>) {
        if turned.modifiers.control || turned.modifiers.platform {
            return;
        }
        cx.stop_propagation();
        let row = px(TERMINAL_ROW_H * seen.zoom);
        self.wheel += turned.delta.pixel_delta(row).y / row;
        let wants_mouse = !turned.modifiers.shift && self.terminal.wants_mouse();
        let is_for_the_program =
            wants_mouse || !turned.modifiers.shift && self.terminal.shows_a_full_screen_program();
        let rows_a_step = if wants_mouse { ROWS_A_WHEEL_STEP } else { 1. };
        let steps = (self.wheel / rows_a_step).trunc();
        self.wheel -= steps * rows_a_step;
        if steps == 0. {
            return;
        }
        if !is_for_the_program {
            return self.scroll(-steps as isize, cx);
        }
        let direction = if steps > 0. {
            Direction::Up
        } else {
            Direction::Down
        };
        let at = self.cell(turned.position, seen);
        for _ in 0..steps.abs() as usize {
            self.tell_the_program(MouseAction::WheelStep(direction), turned.modifiers, at, cx);
        }
    }

    fn senses(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (card, focus) = (cx.entity(), self.focus.clone());
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox: Hitbox, window, cx| {
                let input = ElementInputHandler::new(bounds, card.clone());
                window.handle_input(&focus, input, cx);
                let seen = SeenAt {
                    corner: bounds.origin,
                    height: bounds.size.height,
                    zoom: f32::from(u(1.).to_pixels(window.rem_size())),
                };
                let (view, over) = (card.clone(), hitbox.clone());
                window.on_mouse_event(move |press: &MouseDownEvent, phase, window, cx| {
                    if phase.bubble() && over.is_hovered(window) {
                        view.update(cx, |card, cx| card.mouse_down(press, seen, window, cx));
                    }
                });
                let (view, over) = (card.clone(), hitbox.clone());
                window.on_mouse_event(move |pointer: &MouseMoveEvent, phase, window, cx| {
                    let is_ours = match view.read(cx).holds_the_mouse() {
                        true => phase.capture(),
                        false => phase.bubble() && over.is_hovered(window),
                    };
                    if is_ours {
                        view.update(cx, |card, cx| card.mouse_move(pointer, seen, cx));
                    }
                });
                let view = card.clone();
                window.on_mouse_event(move |release: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && view.read(cx).holds_the_mouse() {
                        view.update(cx, |card, cx| card.mouse_up(release, seen, cx));
                    }
                });
                window.on_mouse_event(move |turned: &ScrollEvent, phase, window, cx| {
                    if phase.bubble() && hitbox.should_handle_scroll(window) {
                        card.update(cx, |card, cx| card.wheel(turned, seen, cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn cursor_cell(&self) -> Option<(f32, f32)> {
        let at = self.terminal.cursor(true)?.at;
        Some((
            TERMINAL_PAD_X + at.column as f32 * CELL_W,
            TERMINAL_PAD_Y + at.row as f32 * TERMINAL_ROW_H,
        ))
    }

    fn composed_text(&self) -> Option<impl IntoElement + use<>> {
        let (x, y) = self.cursor_cell().filter(|_| !self.composed.is_empty())?;
        let composed = mono(TYPE_TERMINAL, TERMINAL_TEXT)
            .debug_selector(|| "terminal-composed".into())
            .absolute()
            .left(u(x))
            .top(u(y))
            .line_height(u(TERMINAL_ROW_H))
            .whitespace_nowrap()
            .bg(color(TERMINAL_BG))
            .underline()
            .child(self.composed.clone());
        Some(composed)
    }

    fn trouble(&self) -> Option<impl IntoElement + use<>> {
        let trouble = text(TYPE_SIDE_FACTS, TEXT)
            .debug_selector(|| "terminal-trouble".into())
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .px(u(TERMINAL_PAD_X))
            .py(u(5.))
            .line_height(u(TERMINAL_ROW_H))
            .bg(color(TERMINAL_ASK_BG));
        self.terminal.trouble().map(|words| trouble.child(words))
    }
}

impl SeenAt {
    fn grid(self) -> TerminalGrid {
        TerminalGrid::at(px(16. * self.zoom))
    }

    fn rows_outside(self, at: Point<Pixels>) -> isize {
        if at.y < self.corner.y {
            -1
        } else if at.y > self.corner.y + self.height {
            1
        } else {
            0
        }
    }
}

impl Render for TerminalCardView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let keys = self.has_keys && self.asks.is_none();
        let (lines, cursor) = (self.terminal.lines(), self.terminal.cursor(keys));
        let screen = div()
            .relative()
            .size_full()
            .cursor_text()
            .child(terminal_screen(("terminal-text", self.id), lines, cursor))
            .children(self.composed_text())
            .children(self.trouble())
            .child(self.senses(cx));
        let view = cx.entity();
        let hit = move |hit, window: &mut Window, cx: &mut gpui::App| {
            view.update(cx, |card, cx| card.hit(hit, window, cx));
        };
        let card = terminal_card(self.id, self.name.clone(), self.size, screen, hit)
            .fills(self.fills_its_place)
            .running(self.running)
            .keys(keys)
            .text_to_send(self.text.clone())
            .scrolled_up(self.terminal.new_lines())
            .asks(self.asks.clone());
        let only_the_text_takes_keys =
            div().on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                window.prevent_default();
            });
        div()
            .track_focus(&self.focus)
            .on_key_up(cx.listener(|card, up: &gpui::KeyUpEvent, _, cx| {
                card.key_up(&up.keystroke, cx);
            }))
            .on_mouse_down_out(cx.listener(|card, _, window, cx| {
                if card.focus.is_focused(window) {
                    window.blur(cx);
                }
            }))
            .when(self.fills_its_place, gpui::Styled::size_full)
            .child(
                only_the_text_takes_keys
                    .when(self.fills_its_place, gpui::Styled::size_full)
                    .child(card),
            )
    }
}

impl EntityInputHandler for TerminalCardView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.composed.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let end = self.composed.encode_utf16().count();
        (end > 0).then_some(0..end)
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let composed = std::mem::take(&mut self.composed);
        self.write_text(composed, cx);
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composed.clear();
        self.write_text(text.into(), cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.asks.is_none() {
            self.composed = text.into();
            cx.notify();
        }
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        screen: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let zoom = f32::from(screen.size.width) / (self.size.0 - 2. * WINDOW_BORDER);
        let (x, y) = self.cursor_cell()?;
        Some(Bounds {
            origin: screen.origin + point(px(x * zoom), px(y * zoom)),
            size: size(px(CELL_W * zoom), px(TERMINAL_ROW_H * zoom)),
        })
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
