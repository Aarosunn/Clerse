//! gpui's layers (`crates/vendor/gpui/src/layer.rs`): a cached view that moves is not rendered
//! again, and still looks, reacts and forgets exactly as if it were.

use gpui::prelude::*;
use gpui::{
    AnyView, App, Asset, Bounds, Context, Entity, EntityInputHandler, FocusHandle, KeyBinding,
    Mark, Modifiers, MouseButton, MouseMoveEvent, Pixels, Point, ScrollDelta, ScrollWheelEvent,
    SharedString, StyleRefinement, TestAppContext, UTF16Selection, VisualTestContext, WeakEntity,
    Window, actions, canvas, deferred, div, fill, kept, live, point, px, relative, rems, size,
};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::{Rc, Weak},
    sync::Mutex,
    time::Duration,
};

use crate::canvas::paint::ZoomScope;
use crate::route_props_tests::Rng;

actions!(layer_test, [Poke]);

/// Something in a tile that moves without the tile being rendered.
#[derive(Default)]
struct Dial {
    turn: Cell<f32>,
    spins: Cell<bool>,
    paints: Cell<usize>,
    /// Painted as a line of text is, in a layer of its own.
    as_text: Cell<bool>,
}

/// A window on the canvas: a head, a button that is lighter under the pointer, a text field, a
/// dial half under a lid.
struct Tile {
    name: &'static str,
    renders: usize,
    label: usize,
    popup: bool,
    badge: bool,
    focus: FocusHandle,
    text: String,
    pokes: usize,
    presses: Vec<Point<Pixels>>,
    moves: Vec<Point<Pixels>>,
    wheels: usize,
    dial: Rc<Dial>,
    /// What each render left to its layer: they go together.
    layers: Vec<Weak<()>>,
    /// A picture it shows, and that picture once it has come.
    picture: Option<Slow>,
    shown: Option<Slow>,
    /// The state of the badge element, to see when gpui lets go of it.
    badge_state: Rc<RefCell<Option<WeakEntity<usize>>>>,
}

impl Tile {
    fn new(name: &'static str, cx: &mut Context<Self>) -> Self {
        Tile {
            name,
            renders: 0,
            label: 0,
            popup: false,
            badge: true,
            focus: cx.focus_handle(),
            text: String::new(),
            pokes: 0,
            presses: Vec::new(),
            moves: Vec::new(),
            wheels: 0,
            dial: Rc::default(),
            layers: Vec::new(),
            picture: None,
            shown: None,
            badge_state: Rc::default(),
        }
    }
}

fn selector(tile: &str, part: &str) -> String {
    format!("{tile}-{part}")
}

impl Render for Tile {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let of_layer = Rc::new(());
        self.layers.push(Rc::downgrade(&of_layer));
        self.shown = self.picture.and_then(|p| window.use_asset::<Slow>(&p, cx));
        let name = self.name;
        let (entity, focus) = (cx.entity(), self.focus.clone());
        let badge_state = self.badge_state.clone();
        let dial = self.dial.clone();
        let part = |x: f32| {
            div()
                .absolute()
                .left(px(x))
                .top(px(40.))
                .w(px(30.))
                .h(px(20.))
        };
        div()
            .size_full()
            .overflow_hidden()
            .bg(gpui::white())
            .border_1()
            .border_color(gpui::black())
            .key_context("Tile")
            .track_focus(&self.focus)
            .on_action(cx.listener(|t, _: &Poke, _, _| t.pokes += 1))
            .on_mouse_move(cx.listener(|t, e: &MouseMoveEvent, _, _| t.moves.push(e.position)))
            .on_scroll_wheel(cx.listener(move |t, _, _, _| {
                let _held = &of_layer;
                t.wheels += 1
            }))
            .child(format!("{name} {}", self.label))
            .child(
                div()
                    .id("button")
                    .debug_selector(move || selector(name, "button"))
                    .absolute()
                    .left(px(10.))
                    .top(px(40.))
                    .w(px(40.))
                    .h(px(20.))
                    .bg(gpui::blue())
                    .hover(|s| s.bg(gpui::red()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|t, e: &gpui::MouseDownEvent, _, _| t.presses.push(e.position)),
                    ),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        let handler = gpui::ElementInputHandler::new(bounds, entity);
                        window.handle_input(&focus, handler, cx);
                    },
                )
                .absolute()
                .left(px(10.))
                .top(px(70.))
                .w(px(60.))
                .h(px(10.)),
            )
            .child(
                part(80.).child(
                    live(move |mut bounds, window, _| {
                        dial.paints.set(dial.paints.get() + 1);
                        bounds.size.width *= dial.turn.get();
                        let hand = fill(bounds, gpui::black());
                        match dial.as_text.get() {
                            true => window.paint_layer(bounds, |w| w.paint_quad(hand)),
                            false => window.paint_quad(hand),
                        }
                        if dial.spins.get() {
                            dial.turn.set((dial.turn.get() + 0.1) % 1.);
                            window.request_animation_frame();
                        }
                    })
                    .size_full(),
                ),
            )
            .child(part(95.).bg(gpui::green()))
            .when(self.badge, |d| {
                d.child(Badge {
                    state: badge_state.clone(),
                })
            })
            .when(self.popup, |d| {
                d.child(deferred(
                    div()
                        .debug_selector(move || selector(name, "popup"))
                        .absolute()
                        .left(px(80.))
                        .top(px(90.))
                        .w(px(100.))
                        .h(px(50.))
                        .bg(gpui::green()),
                ))
            })
    }
}

/// An asset that takes this many milliseconds to load.
#[derive(Clone, Copy, Debug, Hash, PartialEq)]
struct Slow(u64);

impl Asset for Slow {
    type Source = Slow;
    type Output = Slow;

    fn load(source: Slow, cx: &mut App) -> impl Future<Output = Slow> + Send + 'static {
        let loaded = (cx.background_executor()).timer(Duration::from_millis(source.0));
        async move {
            loaded.await;
            source
        }
    }
}

/// An element with a state of its own.
#[derive(IntoElement)]
struct Badge {
    state: Rc<RefCell<Option<WeakEntity<usize>>>>,
}

impl RenderOnce for Badge {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("badge", cx, |_, _| 7_usize);
        *self.state.borrow_mut() = Some(state.downgrade());
        div().w(px(5.)).h(px(5.)).bg(gpui::yellow())
    }
}

impl EntityInputHandler for Tile {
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
        None
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.text.push_str(text);
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        None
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

/// The canvas: tiles at their places, seen through a clip.
struct Board {
    renders: usize,
    tiles: Vec<(Entity<Tile>, Point<Pixels>, f32)>,
    width: f32,
    opacity: f32,
}

impl Render for Board {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        div()
            .size_full()
            .bg(gpui::rgb(0x222222))
            .child(
                div()
                    .absolute()
                    .left(px(20.))
                    .top(px(20.))
                    .w(px(600.))
                    .h(px(400.))
                    .overflow_hidden()
                    .children(self.tiles.iter().map(|(tile, at, w)| {
                        div()
                            .debug_selector(|| "slot".into())
                            .absolute()
                            .left(at.x)
                            .top(at.y)
                            .w(px(*w))
                            .h(px(100.))
                            .opacity(self.opacity)
                            .child(
                                AnyView::from(tile.clone())
                                    .cached(StyleRefinement::default().size_full()),
                            )
                    })),
            )
            .w(px(self.width))
    }
}

type Tiles = [Entity<Tile>; 2];

fn open(cx: &mut TestAppContext) -> (Entity<Board>, Tiles, &mut VisualTestContext) {
    cx.update(|cx| cx.bind_keys([KeyBinding::new("ctrl-p", Poke, Some("Tile"))]));
    let (board, cx) = cx.add_window_view(|_, cx| Board {
        renders: 0,
        tiles: vec![
            (cx.new(|cx| Tile::new("a", cx)), point(px(0.), px(0.)), 150.),
            (
                cx.new(|cx| Tile::new("b", cx)),
                point(px(200.), px(50.)),
                150.,
            ),
        ],
        width: 800.,
        opacity: 1.,
    });
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();
    let tiles = board.read_with(cx, |b, _| [b.tiles[0].0.clone(), b.tiles[1].0.clone()]);
    (board, tiles, cx)
}

fn pan(board: &Entity<Board>, by: Point<Pixels>, cx: &mut VisualTestContext) {
    board.update(cx, |b, cx| {
        for (_, at, _) in &mut b.tiles {
            *at += by;
        }
        cx.notify();
    });
    cx.run_until_parked();
}

fn renders(tiles: &Tiles, cx: &mut VisualTestContext) -> [usize; 2] {
    [0, 1].map(|ix| tiles[ix].read_with(cx, |t, _| t.renders))
}

/// What is on screen, after checking that rendering everything anew shows the same.
fn checked_scene(cx: &mut VisualTestContext) -> Vec<String> {
    let kept = cx.scene();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let fresh = cx.scene();
    assert_eq!(kept, fresh);
    kept
}

/// Past the time after which layers count as at rest.
fn rest(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
}

#[gpui::test]
fn a_view_that_moves_is_not_rendered_again(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    let before = renders(&tiles, cx);
    let counters = cx.update(|w, _| w.draw_counters());
    let button = cx.debug_bounds("b-button").unwrap();
    for _ in 0..10 {
        pan(&board, point(px(3.), px(2.)), cx);
    }
    assert_eq!(renders(&tiles, cx), before);
    let after = cx.update(|w, _| w.draw_counters());
    assert_eq!(after.views, counters.views);
    assert_eq!(after.reused_views - counters.reused_views, 20);
    assert_eq!(after.shapes, counters.shapes);
    assert_eq!(
        cx.debug_bounds("b-button").unwrap(),
        button + point(px(30.), px(20.))
    );
    checked_scene(cx);
}

/// The frame it asks for keeps the view; what covers it still does, and it stops when told to.
#[gpui::test]
fn a_live_painter_runs_in_every_frame_of_a_view_that_is_kept(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    let dial = tiles[0].read_with(cx, |t, _| t.dial.clone());
    dial.spins.set(true);
    pan(&board, point(px(3.), px(2.)), cx);
    let before = renders(&tiles, cx);
    let (paints, counters) = (dial.paints.get(), cx.update(|w, _| w.draw_counters()));
    let scene = cx.scene();
    for _ in 0..8 {
        cx.next_frame();
    }
    assert_eq!(dial.paints.get(), paints + 8);
    assert_ne!(cx.scene(), scene, "the dial turned");
    assert_eq!(renders(&tiles, cx), before);
    let after = cx.update(|w, _| w.draw_counters());
    assert_eq!(after.draws - counters.draws, 8);

    dial.spins.set(false);
    cx.next_frame();
    let paints = dial.paints.get();
    cx.next_frame();
    assert_eq!(dial.paints.get(), paints, "at rest nothing is drawn");
    checked_scene(cx);
}

/// A frame that only a live painter asked for draws what it paints and nothing else, not even the
/// view at the root, and looks like one drawn anew. The window still works after it.
#[gpui::test]
fn a_frame_for_a_live_painter_renders_nothing(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    let dial = tiles[0].read_with(cx, |t, _| t.dial.clone());
    for as_text in [false, true] {
        dial.as_text.set(as_text);
        dial.spins.set(true);
        pan(&board, point(px(3.), px(2.)), cx);
        let rendered = board.read_with(cx, |b, _| b.renders);
        let before = cx.update(|w, _| w.draw_counters());
        for _ in 0..8 {
            let scene = cx.scene();
            cx.next_frame();
            assert_ne!(cx.scene(), scene, "the dial turned");
        }
        let after = cx.update(|w, _| w.draw_counters());
        assert_eq!(after.draws - before.draws, 8);
        assert_eq!(after.layouts, before.layouts);
        assert_eq!(after.views, before.views);
        assert_eq!(board.read_with(cx, |b, _| b.renders), rendered);

        // What changes in between is drawn, once, with the dial.
        let paints = dial.paints.get();
        tiles[1].update(cx, |t, cx| {
            t.label += 1;
            cx.notify();
        });
        assert_eq!(dial.paints.get(), paints + 1);
        cx.next_frame();
        assert_eq!(dial.paints.get(), paints + 2, "and it goes on");

        dial.spins.set(false);
        cx.next_frame();
        checked_scene(cx);
    }
    let button = cx.debug_bounds("a-button").unwrap().center();
    cx.simulate_click(button, Modifiers::default());
    assert_eq!(tiles[0].read_with(cx, |t, _| t.presses.len()), 1);
}

/// Out of sight it does not run, so it asks for no frames either; also when the rest of its view
/// still shows.
#[gpui::test]
fn a_live_painter_rests_while_its_view_is_out_of_sight(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    let dial = tiles[0].read_with(cx, |t, _| t.dial.clone());
    dial.spins.set(true);
    // The board is 600 px wide, and the dial stands 80 px from its tile's left edge.
    for away in [2000., 540.] {
        pan(&board, point(px(away), px(0.)), cx);
        cx.next_frame();
        let paints = dial.paints.get();
        cx.next_frame();
        assert_eq!(dial.paints.get(), paints, "{away} px away");
        pan(&board, point(px(-away), px(0.)), cx);
        assert_eq!(dial.paints.get(), paints + 1);
    }
}

#[gpui::test]
fn only_the_notified_view_is_rendered(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    pan(&board, point(px(5.), px(5.)), cx);
    let [a, b] = renders(&tiles, cx);
    tiles[1].update(cx, |t, cx| {
        t.label = 4;
        t.badge = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(renders(&tiles, cx), [a, b + 1]);
    checked_scene(cx);
}

#[gpui::test]
fn a_new_size_or_text_size_renders_again(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    let [a, b] = renders(&tiles, cx);
    board.update(cx, |board, cx| {
        board.tiles[0].2 = 170.;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(renders(&tiles, cx), [a + 1, b]);
    checked_scene(cx);
}

#[gpui::test]
fn opacity_and_the_clip_around_a_view_apply_without_rendering_it(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    let before = renders(&tiles, cx);
    board.update(cx, |board, cx| {
        board.opacity = 0.5;
        cx.notify();
    });
    // Half of tile a leaves the clip on the left.
    pan(&board, point(px(-75.), px(0.)), cx);
    assert_eq!(renders(&tiles, cx), before);
    checked_scene(cx);
    // Its button (10..50 from its left edge) is outside now: a press there reaches nothing.
    cx.simulate_click(point(px(15.), px(70.)), Modifiers::default());
    assert!(tiles[0].read_with(cx, |t, _| t.presses.is_empty()));
}

#[gpui::test]
fn a_press_on_a_moved_view_has_the_position_on_screen(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    pan(&board, point(px(40.), px(30.)), cx);
    let b = renders(&tiles, cx)[1];
    let at = cx.debug_bounds("a-button").unwrap().center();
    cx.simulate_click(at, Modifiers::default());
    assert_eq!(tiles[0].read_with(cx, |t, _| t.presses.clone()), [at]);
    // The press also gave tile a the focus. Neither that nor the press is a reason to render b.
    assert!(cx.update(|window, cx| tiles[0].read(cx).focus.is_focused(window)));
    assert_eq!(renders(&tiles, cx)[1], b);
    checked_scene(cx);
}

#[gpui::test]
fn moves_and_wheels_reach_a_moved_view_without_rendering_it(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    let by = point(px(40.), px(30.));
    pan(&board, by, cx);
    let before = renders(&tiles, cx);
    let at = cx.debug_bounds("a-button").unwrap().center() + point(px(60.), px(0.));
    // Still moving, or a button is held: the view knows the pointer by its own positions.
    cx.simulate_mouse_move(at, MouseButton::Middle, Modifiers::default());
    assert_eq!(tiles[0].read_with(cx, |t, _| t.moves.clone()), [at - by]);
    cx.simulate_event(ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(5.))),
        ..Default::default()
    });
    assert_eq!(tiles[0].read_with(cx, |t, _| t.wheels), 1);
    assert_eq!(renders(&tiles, cx), before);
}

#[gpui::test]
fn hover_is_right_after_a_move(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    let at = cx.debug_bounds("a-button").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.run_until_parked();
    let hovered = checked_scene(cx);
    // The button leaves the pointer. At rest the next move of the pointer renders the view under
    // it in place, and the button is no longer lit.
    pan(&board, point(px(60.), px(0.)), cx);
    rest(cx);
    let [a, b] = renders(&tiles, cx);
    cx.simulate_mouse_move(at + point(px(1.), px(0.)), None, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(renders(&tiles, cx)[1], b);
    assert!(renders(&tiles, cx)[0] > a);
    let left = checked_scene(cx);
    // And back under it.
    pan(&board, point(px(-60.), px(0.)), cx);
    rest(cx);
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(checked_scene(cx), hovered);
    assert_ne!(left, hovered);
}

#[gpui::test]
fn keys_and_text_reach_the_focused_view_wherever_it_moves(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    cx.update(|window, cx| {
        let focus = tiles[1].read(cx).focus.clone();
        window.focus(&focus);
    });
    cx.run_until_parked();
    for round in 1..=3 {
        pan(&board, point(px(4.), px(1.)), cx);
        pan(&board, point(px(4.), px(1.)), cx);
        cx.simulate_keystrokes("ctrl-p");
        cx.simulate_input("x");
        assert_eq!(tiles[1].read_with(cx, |t, _| t.pokes), round);
        assert_eq!(tiles[1].read_with(cx, |t, _| t.text.len()), round);
    }
    assert_eq!(
        tiles[0].read_with(cx, |t, _| (t.pokes, t.text.len())),
        (0, 0)
    );
}

#[gpui::test]
fn a_layer_goes_when_its_view_is_rendered_again(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    let alive = |cx: &mut VisualTestContext| {
        tiles.each_ref().map(|tile| {
            let layers = tile.read_with(cx, |t, _| t.layers.clone());
            layers.iter().filter(|l| l.strong_count() > 0).count()
        })
    };
    // The focused tile has the text field the platform types into.
    cx.update(|window, cx| {
        let focus = tiles[1].read(cx).focus.clone();
        window.focus(&focus);
    });
    cx.run_until_parked();
    let typed = renders(&tiles, cx)[1];
    for _ in 0..20 {
        cx.simulate_input("x");
        pan(&board, point(px(1.), px(0.)), cx);
    }
    assert!(renders(&tiles, cx)[1] >= typed + 20);
    assert_eq!(alive(cx), [1, 1]);
    // And for good when the view does.
    board.update(cx, |b, cx| {
        b.tiles.pop();
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(alive(cx), [1, 0]);
}

#[gpui::test]
fn every_view_shows_the_picture_it_waits_for(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    let shown = |cx: &mut VisualTestContext| {
        (tiles.each_ref()).map(|tile| tile.read_with(cx, |t, _| t.shown))
    };
    for tile in &tiles {
        tile.update(cx, |t, cx| {
            t.picture = Some(Slow(50));
            cx.notify();
        });
        cx.run_until_parked();
    }
    pan(&board, point(px(5.), px(0.)), cx);
    assert_eq!(shown(cx), [None, None]);
    cx.executor().advance_clock(Duration::from_millis(50));
    cx.next_frame();
    assert_eq!(shown(cx), [Some(Slow(50)); 2]);
    let before = renders(&tiles, cx);
    cx.next_frame();
    assert_eq!(renders(&tiles, cx), before, "once is enough");
}

#[gpui::test]
fn an_element_state_lives_as_long_as_its_element(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    let badge = |tile: &Entity<Tile>, cx: &mut VisualTestContext| {
        let state = tile.read_with(cx, |t, _| t.badge_state.clone());
        let state = state.borrow().clone().unwrap();
        state.upgrade().is_some()
    };
    for _ in 0..3 {
        pan(&board, point(px(2.), px(0.)), cx);
    }
    assert!(badge(&tiles[0], cx) && badge(&tiles[1], cx));
    // Rendered again without the badge.
    tiles[0].update(cx, |t, cx| {
        t.badge = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!badge(&tiles[0], cx) && badge(&tiles[1], cx));
    // The whole view is gone, after it was only moved.
    pan(&board, point(px(2.), px(0.)), cx);
    board.update(cx, |b, cx| {
        b.tiles.pop();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!badge(&tiles[1], cx));
}

#[gpui::test]
fn an_open_popup_moves_with_its_view_above_the_others(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    tiles[0].update(cx, |t, cx| {
        t.popup = true;
        cx.notify();
    });
    cx.run_until_parked();
    let popup = cx.debug_bounds("a-popup").unwrap();
    for _ in 0..2 {
        pan(&board, point(px(7.), px(3.)), cx);
    }
    assert_eq!(
        cx.debug_bounds("a-popup").unwrap(),
        popup + point(px(14.), px(6.))
    );
    checked_scene(cx);
    tiles[0].update(cx, |t, cx| {
        t.popup = false;
        cx.notify();
    });
    cx.run_until_parked();
    let before = renders(&tiles, cx);
    pan(&board, point(px(7.), px(3.)), cx);
    assert_eq!(renders(&tiles, cx), before);
}

/// The marks of the last frame that had a tile called "marked" (other tests of this process may
/// draw meanwhile).
static MARKS: Mutex<Vec<Mark>> = Mutex::new(Vec::new());

/// `CLERSE_UI_MAP` tells scripts where to click: a view that only moved gives its names from where
/// it stands now, inside the same elements and cut off at the same edge as if it were drawn anew.
#[gpui::test]
fn a_moved_layer_tells_where_its_named_elements_are(cx: &mut TestAppContext) {
    gpui::on_marks(|marks, _| {
        if marks.iter().any(|m| m.name == "marked-button") {
            *MARKS.lock().unwrap() = marks.to_vec();
        }
    });
    let told = || std::mem::take(&mut *MARKS.lock().unwrap());
    let (board, _, cx) = open(cx);
    let tile = board.update(cx, |b, cx| {
        let tile = cx.new(|cx| Tile::new("marked", cx));
        let at = point(px(500.), px(100.));
        b.tiles.push((tile.clone(), at, 150.));
        cx.notify();
        tile
    });
    cx.run_until_parked();
    let button = |marks: &[Mark]| {
        let at = marks.iter().position(|m| m.name == "marked-button");
        let at = at.expect("the button has its name");
        assert_eq!((marks[at - 1].name.as_str(), marks[at].depth), ("slot", 1));
        marks[at].clone()
    };
    let before = button(&told());
    assert_eq!(before.visible, before.bounds);
    let rendered = tile.read_with(cx, |t, _| t.renders);
    let by = point(px(70.), px(6.));
    pan(&board, by, cx);
    assert_eq!(tile.read_with(cx, |t, _| t.renders), rendered);
    let kept = told();
    let after = button(&kept);
    assert_eq!(after.bounds, before.bounds + by);
    // The board shows 600 px from 20 on.
    assert_eq!(after.visible.right(), px(620.));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    assert_eq!(kept, told());
    // Its parent fades: the view is not drawn anew, its names tell the fade all the same.
    assert_eq!(after.opacity, 1.);
    let rendered = tile.read_with(cx, |t, _| t.renders);
    board.update(cx, |b, cx| {
        b.opacity = 0.5;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(tile.read_with(cx, |t, _| t.renders), rendered);
    let faded = button(&told());
    assert_eq!((faded.opacity, faded.bounds), (0.5, after.bounds));
    // A view nobody can see has nothing to click.
    board.update(cx, |b, cx| {
        b.opacity = 0.;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(told(), []);
}

/// A button with a tooltip, and how often that tooltip was painted.
struct Tipped {
    button: bool,
    left: f32,
    painted: Rc<Cell<usize>>,
}

struct Tip(Rc<Cell<usize>>);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let painted = self.0.clone();
        let paint = move |_, _, _: &mut Window, _: &mut App| painted.set(painted.get() + 1);
        canvas(|_, _, _| {}, paint).size(px(10.))
    }
}

impl Render for Tipped {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let painted = self.painted.clone();
        let button = div()
            .id("tipped")
            .absolute()
            .left(px(self.left))
            .size(px(40.))
            .tooltip(move |_, cx| cx.new(|_| Tip(painted.clone())).into());
        div().size_full().children(self.button.then_some(button))
    }
}

/// `Tipped` in a layer that can stand elsewhere.
struct Desk(Entity<Tipped>, f32);

impl Render for Desk {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let whole = StyleRefinement::default().size_full();
        let place = div().absolute().left(px(self.1)).size(px(200.));
        (div().size_full()).child(place.child(AnyView::from(self.0.clone()).cached(whole)))
    }
}

/// A tooltip goes when its element moves (by itself or with its layer) or is gone, without a move
/// of the pointer. A press before it comes calls it off. The next move of the pointer over the button
/// brings it again. (Of each change: is the button still under the pointer?)
#[gpui::test]
fn a_tooltip_goes_with_its_element(cx: &mut TestAppContext) {
    type Change = fn(&Entity<Desk>, &mut VisualTestContext);
    let changes: [(&str, bool, Change); 5] = [
        ("nothing", true, |_, _| {}),
        ("the button moves", false, |desk, cx| {
            let inner = desk.read_with(cx, |d, _| d.0.clone());
            inner.update(cx, |t, cx| {
                t.left = 100.;
                cx.notify();
            });
        }),
        ("the button goes", false, |desk, cx| {
            let inner = desk.read_with(cx, |d, _| d.0.clone());
            inner.update(cx, |t, cx| {
                t.button = false;
                cx.notify();
            });
        }),
        ("its layer moves a little", true, |desk, cx| {
            desk.update(cx, |d, cx| {
                d.1 = 6.;
                cx.notify();
            });
        }),
        ("a press", true, |_, cx| {
            cx.simulate_click(point(px(20.), px(20.)), Modifiers::default());
        }),
    ];
    let wait = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.run_until_parked();
    };
    for shown_first in [true, false] {
        for (what, hovered, change) in changes {
            let painted: Rc<Cell<usize>> = Rc::default();
            let of = painted.clone();
            let (desk, cx) = cx.add_window_view(|_, cx| {
                let inner = cx.new(|_| Tipped {
                    button: true,
                    left: 0.,
                    painted: of,
                });
                Desk(inner, 0.)
            });
            cx.simulate_mouse_move(point(px(20.), px(20.)), None, Modifiers::default());
            if shown_first {
                wait(cx);
                assert!(painted.get() > 0, "{what}: the tip shows");
            }
            change(&desk, cx);
            cx.run_until_parked();
            let shows = |cx: &mut VisualTestContext| {
                painted.set(0);
                cx.update(|w, _| w.refresh());
                cx.run_until_parked();
                painted.get() > 0
            };
            let still = what == "nothing";
            assert_eq!(
                shows(cx),
                still && shown_first,
                "{what}, at once, {shown_first}"
            );
            wait(cx);
            // One that waited over a button that moved a little may come: the pointer is on it.
            if shown_first || what != "its layer moves a little" {
                assert_eq!(shows(cx), still, "{what}, later, {shown_first}");
            }
            cx.simulate_mouse_move(point(px(21.), px(20.)), None, Modifiers::default());
            wait(cx);
            assert_eq!(
                shows(cx),
                hovered,
                "{what}, the pointer moves, {shown_first}"
            );
        }
    }
}

/// Any mix of moves, changes and input shows what rendering everything anew would show.
#[gpui::test]
fn kept_layers_always_look_like_fresh_ones(cx: &mut TestAppContext) {
    let (board, tiles, cx) = open(cx);
    for seed in 0..12 {
        let mut rng = Rng::new(seed);
        for _ in 0..25 {
            let ix = rng.n(0, 1);
            let at = point(px(rng.f(0., 640.).round()), px(rng.f(0., 440.).round()));
            match rng.n(0, 9) {
                0..=2 => {
                    let by = point(
                        px(rng.f(-20., 20.).round() / 2.),
                        px(rng.f(-20., 20.).round() / 2.),
                    );
                    pan(&board, by, cx);
                }
                3 => board.update(cx, |b, cx| {
                    b.tiles[ix].1 = at - point(px(100.), px(100.));
                    cx.notify();
                }),
                4 => tiles[ix].update(cx, |t, cx| {
                    t.label += 1;
                    t.badge = !t.badge;
                    cx.notify();
                }),
                5 => tiles[ix].update(cx, |t, cx| {
                    t.popup = !t.popup;
                    cx.notify();
                }),
                6 => board.update(cx, |b, cx| {
                    b.tiles.swap(0, 1);
                    b.opacity = if b.opacity == 1. { 0.6 } else { 1. };
                    cx.notify();
                }),
                7 => cx.simulate_click(at, Modifiers::default()),
                8 => {
                    let dial = tiles[ix].read_with(cx, |t, _| t.dial.clone());
                    dial.turn.set(rng.f(0., 1.));
                    board.update(cx, |_, cx| cx.notify());
                }
                _ => {
                    rest(cx);
                    cx.simulate_mouse_move(at, None, Modifiers::default());
                }
            }
            cx.run_until_parked();
        }
        // Hover is only worked out again once the pointer moves over layers at rest.
        rest(cx);
        let (x, y) = (rng.f(0., 640.).round(), rng.f(0., 440.).round());
        for nudge in [0., 1.] {
            let at = point(px(x + nudge), px(y));
            cx.simulate_mouse_move(at, None, Modifiers::default());
            cx.run_until_parked();
        }
        checked_scene(cx);
    }
}

/// A dropped image may be in the last scene, which a window at rest presents again: the window
/// draws a new one, and its cached views are kept for it.
#[gpui::test]
fn dropping_an_image_draws_the_window_again_from_its_layers(cx: &mut TestAppContext) {
    let (_, _, cx) = open(cx);
    let before = cx.update(|w, _| w.draw_counters());
    let pixel = image::Frame::new(image::RgbaImage::new(1, 1));
    let picture = std::sync::Arc::new(gpui::RenderImage::new(vec![pixel]));
    cx.cx.update(|cx| cx.drop_image(picture, None));
    let after = cx.update(|w, _| w.draw_counters());
    assert_eq!(after.draws, before.draws + 1);
    assert_eq!(after.views, before.views);
    assert_eq!(after.reused_views, before.reused_views + 2);
}

/// A line of code breaks where the UX page breaks it, at its spaces (gpui: `breaks_before`).
#[gpui::test]
fn a_long_line_breaks_at_spaces(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let broken = |text: &'static str, columns: f32, cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let shape = |text: &'static str, wrap: Option<Pixels>| {
                let run = window.text_style().to_run(text.len());
                let system = window.text_system();
                let lines = system.shape_text(text.into(), px(12.), &[run], wrap, None);
                lines.unwrap().remove(0)
            };
            let wide = shape("aaaaaaaaaa", None).width() / 10. * (columns + 0.5);
            let line = shape(text, Some(wide));
            let ends = line.wrap_boundaries().iter().map(|b| {
                let run = &line.unwrapped_layout.runs[b.run_ix];
                run.glyphs[b.glyph_ix].index
            });
            let (mut parts, mut from) = (vec![], 0);
            for end in ends.chain([text.len()]) {
                parts.push(&text[from..end]);
                from = end;
            }
            parts
        })
    };
    assert_eq!(
        broken("Context<Self>) {", 14., cx),
        ["Context<Self>) ", "{"]
    );
    let indented = broken("    SendMode::Continue =>", 18., cx);
    assert_eq!(indented, ["    ", "SendMode::Continue ", "=>"]);
    assert_eq!(broken("abcdefgh", 5., cx), ["abcde", "fgh"], "no space");
    // Nor inside a character made of several, also where it alone is wider than the line.
    let accent = broken("abcde\u{301}fgh", 5., cx);
    assert_eq!(accent, ["abcd", "e\u{301}fgh"]);
    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
    let line = "ab\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}cd";
    assert_eq!(broken(line, 5., cx), ["ab", family, "cd"]);
    // The room at the end of a piece of inline code stays with it.
    assert_eq!(
        broken("ab \u{202f}cdefg\u{202f}", 9., cx),
        ["ab ", "\u{202f}cdefg\u{202f}"]
    );
    assert_eq!(
        broken("src/views/input.rs", 12., cx),
        ["src/views/", "input.rs"]
    );
}

/// A text that counts how often it is drawn.
#[derive(Clone)]
struct Words {
    text: SharedString,
    draws: Rc<Cell<usize>>,
}

impl Words {
    fn new(text: impl Into<SharedString>) -> Self {
        Words {
            text: text.into(),
            draws: Rc::default(),
        }
    }
}

impl PartialEq for Words {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

fn draw_words(words: &Words, _: &mut Window, _: &mut App) -> gpui::AnyElement {
    words.draws.set(words.draws.get() + 1);
    let name = words.text.to_string();
    // Two boxes whose edges fall between pixels: where they go depends on where the text stands.
    div()
        .id("words")
        .debug_selector(move || name)
        .text_size(px(11.3))
        .line_height(relative(1.37))
        .hover(|s| s.bg(gpui::red()))
        .child(words.text.clone())
        .child(div().h(px(3.3)).bg(gpui::blue()))
        .child(div().h(px(2.4)).bg(gpui::green()))
        .into_any_element()
}

/// Kept texts under each other, in a cached view.
struct Page {
    lines: Vec<Words>,
    lead: f32,
    top: f32,
    width: f32,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let lines = (self.lines.iter().enumerate())
            .map(|(i, words)| kept(("line", i), px(self.width), words.clone(), draw_words));
        let column = div()
            .absolute()
            .top(px(self.top))
            .left(px(10.3))
            .w(px(self.width))
            .flex()
            .flex_col()
            .gap(px(1.7))
            .child(div().h(px(self.lead)));
        div().size_full().child(column.children(lines))
    }
}

struct Shelf(Entity<Page>);

impl Render for Shelf {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let whole = StyleRefinement::default().size_full();
        (div().size_full()).child(AnyView::from(self.0.clone()).cached(whole))
    }
}

fn open_page(cx: &mut TestAppContext) -> (Entity<Page>, &mut VisualTestContext) {
    let page = cx.new(|_| Page {
        lines: (0..4)
            .map(|i| Words::new(format!("line {i} of a page")))
            .collect(),
        lead: 5.,
        top: 0.,
        width: 90.,
    });
    let shelf = page.clone();
    let (_, cx) = cx.add_window_view(|_, _| Shelf(shelf));
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();
    (page, cx)
}

fn edit(page: &Entity<Page>, cx: &mut VisualTestContext, change: impl FnOnce(&mut Page)) {
    page.update(cx, |page, cx| {
        change(page);
        cx.notify();
    });
    cx.run_until_parked();
}

/// Changes the page, draws it, and says how often each line was drawn for that.
fn turn(
    page: &Entity<Page>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut Page),
) -> Vec<usize> {
    let draws = |page: &Page| -> Vec<usize> { page.lines.iter().map(|l| l.draws.get()).collect() };
    let mut before = page.read_with(cx, |page, _| draws(page));
    edit(page, cx, change);
    let after = page.read_with(cx, |page, _| draws(page));
    before.resize(after.len(), 0);
    (after.iter().zip(before)).map(|(a, b)| a - b).collect()
}

/// Of a view that changes only the kept elements that differ are drawn, and no line is shaped
/// twice; also when they are laid out anew for another width.
#[gpui::test]
fn a_view_that_changes_draws_only_what_differs_in_it(cx: &mut TestAppContext) {
    let (page, cx) = open_page(cx);
    let shapes = |cx: &mut VisualTestContext| cx.update(|w, _| w.draw_counters().shapes);
    let shaped = shapes(cx);
    assert_eq!(turn(&page, cx, |_| {}), [0; 4], "nothing differs");
    assert_eq!(turn(&page, cx, |p| p.top -= 30.), [0; 4], "scrolled");
    assert_eq!(turn(&page, cx, |p| p.lead += 7.), [0; 4], "pushed down");
    let another = Words::new("another line");
    assert_eq!(turn(&page, cx, |p| p.lines.push(another)), [0, 0, 0, 0, 1]);
    assert_eq!(shapes(cx), shaped + 1);
    let of_another = |p: &mut Page| p.lines[2].text = "line 2 said otherwise".into();
    assert_eq!(turn(&page, cx, of_another), [0, 0, 1, 0, 0]);
    assert_eq!(shapes(cx), shaped + 2);
    assert_eq!(turn(&page, cx, |p| p.width = 70.), [1; 5], "wrapped anew");
    assert_eq!(turn(&page, cx, |p| p.lead += 0.4), [1; 5], "rounded anew");
    assert_eq!(shapes(cx), shaped + 2, "of the lines known before");
    checked_scene(cx);
}

/// A column this many px tall, which counts how often it is drawn, and is `off` px taller every other
/// time.
#[derive(Clone)]
struct Tall {
    height: f32,
    off: f32,
    draws: Rc<Cell<usize>>,
}

impl PartialEq for Tall {
    fn eq(&self, other: &Self) -> bool {
        self.height == other.height
    }
}

struct Tower(Tall);

impl Render for Tower {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tall = kept("tall", px(300.), self.0.clone(), |tall, _, _| {
            let draw = tall.draws.get();
            tall.draws.set(draw + 1);
            let height = tall.height + (draw % 2) as f32 * tall.off;
            let parts = (0..60).map(|_| div().flex_none().h(px(height / 60.)));
            div().flex().flex_col().children(parts).into_any_element()
        });
        let column = div().absolute().top(px(-40.3)).w(px(300.));
        div()
            .size_full()
            .child(column.flex().flex_col().child(tall))
    }
}

/// One that is never as tall as it was in the frame before asks for another frame once, not for ever.
#[gpui::test]
fn a_kept_element_that_never_fits_comes_to_rest(cx: &mut TestAppContext) {
    let draws = Rc::new(Cell::new(0));
    let tall = Tall {
        height: 100.,
        off: 30.,
        draws: draws.clone(),
    };
    let (tower, cx) = cx.add_window_view(|_, _| Tower(tall));
    cx.run_until_parked();
    for height in [120., 140., 160.] {
        let before = draws.get();
        tower.update(cx, |tower, cx| {
            tower.0.height = height;
            cx.notify();
        });
        cx.run_until_parked();
        let drawn = draws.get() - before;
        assert!((1..=4).contains(&drawn), "{height} px: drawn {drawn} times");
    }
}

/// Whatever changes around them: where they stand, how they are rounded and how high they are is
/// as in a page laid out anew as a whole.
#[gpui::test]
fn kept_elements_always_look_like_fresh_ones(cx: &mut TestAppContext) {
    let (page, cx) = open_page(cx);
    let mut rng = Rng::new(7);
    for step in 0..80 {
        let (by, i) = (rng.f(-9., 9.), rng.n(0, 3));
        let words = Words::new(format!("words of step {step} ").repeat(rng.n(1, 5)));
        edit(&page, cx, |p| match step % 6 {
            0 => p.lead = (p.lead + by).abs(),
            1 => p.top = (p.top + by).round(),
            2 => p.lines[i] = words,
            3 => p.width = 90. + by,
            4 => p.lines.push(words),
            _ => drop(p.lines.remove(i)),
        });
        checked_scene(cx);
    }
}

/// The pointer over one draws that one again, where it stands now.
#[gpui::test]
fn a_kept_element_reacts_to_the_pointer(cx: &mut TestAppContext) {
    let (page, cx) = open_page(cx);
    edit(&page, cx, |p| p.top = 40.);
    let draws = |cx: &mut VisualTestContext| {
        page.read_with(cx, |p, _| {
            p.lines.iter().map(|l| l.draws.get()).collect::<Vec<_>>()
        })
    };
    let (before, quads) = (draws(cx), cx.scene().len());
    let at = cx.debug_bounds("line 1 of a page").unwrap().center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    rest(cx);
    let after = draws(cx);
    assert!(after[1] > before[1], "it is lit");
    assert_eq!(
        (after[0], after[2], after[3]),
        (before[0], before[2], before[3])
    );
    assert_eq!(cx.scene().len(), quads + 1, "and shows its ground");
    checked_scene(cx);
}

/// What a kept element can have between two frames: a list that scrolls, the keyboard, a press, a
/// drag, a tooltip, a state of its own, a view that is no cached one.
#[derive(Clone)]
struct Busy {
    look: usize,
    told: Rc<Told>,
    inner: Entity<Inner>,
}

#[derive(Default)]
struct Told {
    draws: Cell<usize>,
    /// How often the state made in it began anew.
    begun: Cell<usize>,
    clicks: Cell<usize>,
    keys: Cell<usize>,
    tips: Rc<Cell<usize>>,
    drops: Cell<usize>,
}

impl PartialEq for Busy {
    fn eq(&self, other: &Self) -> bool {
        self.look == other.look
    }
}

struct Inner(f32);

impl Render for Inner {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().h(px(4.)).w(px(self.0)).bg(gpui::yellow())
    }
}

fn draw_busy(busy: &Busy, window: &mut Window, cx: &mut App) -> gpui::AnyElement {
    let told = &busy.told;
    told.draws.set(told.draws.get() + 1);
    window.use_keyed_state("own", cx, |_, _| told.begun.set(told.begun.get() + 1));
    let (clicks, keys, tips, drops) = (told.clone(), told.clone(), told.tips.clone(), told.clone());
    let list = div().id("list").h(px(20.)).overflow_y_scroll();
    let list = list.child((div().h(px(90.))).debug_selector(|| "in the list".into()));
    let dragged = div()
        .id("dragged")
        .h(px(10.))
        .debug_selector(|| "dragged".into());
    let dragged = dragged.on_drag(7_usize, |_, _, _, cx| cx.new(|_| Inner(3.)));
    let taking = div()
        .id("taking")
        .h(px(10.))
        .debug_selector(|| "taking".into());
    let taking = taking.on_drop(move |_: &usize, _, _| drops.drops.set(drops.drops.get() + 1));
    div()
        .id("busy")
        .debug_selector(|| "busy".into())
        .h(px(100.))
        .w_full()
        .pl(px(busy.look as f32))
        .focusable()
        .cursor_pointer()
        .hover(|s| s.bg(gpui::red()))
        .focus(|s| s.border_1().border_color(gpui::blue()))
        .on_click(move |_, _, _| clicks.clicks.set(clicks.clicks.get() + 1))
        .on_key_down(move |_, _, _| keys.keys.set(keys.keys.get() + 1))
        .tooltip(move |_, cx| cx.new(|_| Tip(tips.clone())).into())
        .child(list)
        .child(dragged)
        .child(taking)
        .child(busy.inner.clone())
        .into_any_element()
}

/// `Busy` kept in a view; that view is cached or is the window's own.
struct Room {
    busy: Busy,
    at: Point<f32>,
    width: f32,
}

impl Render for Room {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let place = div().absolute().left(px(self.at.x)).top(px(self.at.y));
        let busy = kept("busy", px(0.), self.busy.clone(), draw_busy);
        (div().size_full()).child(place.w(px(self.width)).child(busy))
    }
}

struct House(Entity<Room>);

impl Render for House {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let whole = StyleRefinement::default().size_full();
        (div().size_full()).child(AnyView::from(self.0.clone()).cached(whole))
    }
}

fn open_room(cached: bool, cx: &mut TestAppContext) -> (Entity<Room>, &mut VisualTestContext) {
    let inner = cx.new(|_| Inner(30.));
    let room = Room {
        busy: Busy {
            look: 0,
            told: Rc::default(),
            inner,
        },
        at: point(50., 50.),
        width: 200.,
    };
    let (room, cx) = if cached {
        let room = cx.new(|_| room);
        let (_, cx) = cx.add_window_view(|_, _| House(room.clone()));
        (room, cx)
    } else {
        cx.add_window_view(|_, _| room)
    };
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.run_until_parked();
    (room, cx)
}

type Between = fn(&mut Room);

/// What can come between two frames that use the states of the kept element.
const BETWEEN: [(&str, usize, Between); 6] = [
    ("the view around it is drawn", 3, |_| ()),
    ("it is drawn again", 2, |r| r.busy.look += 1),
    ("it moves", 1, |r| r.at.x += 4.),
    ("it moves by part of a pixel", 1, |r| r.at.y += 0.3),
    ("it is laid out for another width", 1, |r| r.width -= 2.),
    ("it is kept for many frames", 40, |_| ()),
];

/// Draws the room as `between` says, and then the element anew.
fn between(
    room: &Entity<Room>,
    cx: &mut VisualTestContext,
    (_, times, change): (&str, usize, Between),
) {
    for _ in 0..times {
        room.update(cx, |room, cx| {
            change(room);
            cx.notify();
        });
        cx.run_until_parked();
    }
    room.update(cx, |room, cx| {
        room.busy.look += 1;
        cx.notify();
    });
    cx.run_until_parked();
}

fn told(room: &Entity<Room>, cx: &mut VisualTestContext) -> Rc<Told> {
    room.read_with(cx, |r, _| r.busy.told.clone())
}

fn middle(cx: &mut VisualTestContext, name: &'static str) -> Point<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name}"))
        .center()
}

/// Runs `test` for a kept element in the window's own view and in a cached one, and for all that
/// can come between.
fn for_all_between(
    cx: &mut TestAppContext,
    test: impl Fn(&Entity<Room>, &mut VisualTestContext, (&'static str, usize, Between)),
) {
    for cached in [false, true] {
        for change in BETWEEN {
            let (room, cx) = open_room(cached, cx);
            test(&room, cx, change);
        }
    }
}

/// A kept element is laid out in the frame around it when that changes, and by itself when only it
/// does. Its states are the same ones: a press is still a click when the pointer goes up.
#[gpui::test]
fn a_press_on_a_kept_element_becomes_a_click(cx: &mut TestAppContext) {
    for_all_between(cx, |room, cx, change| {
        let (none, left) = (Modifiers::default(), MouseButton::Left);
        for click in 1..=2 {
            let at = middle(cx, "busy") + point(px(0.), px(20.));
            cx.simulate_mouse_down(at, left, none);
            between(room, cx, change);
            cx.simulate_mouse_up(at, left, none);
            assert_eq!(told(room, cx).clicks.get(), click, "{}", change.0);
            between(room, cx, change);
        }
        assert_eq!(told(room, cx).begun.get(), 1, "{}: its own state", change.0);
    });
}

#[gpui::test]
fn a_kept_element_stays_lit_under_the_pointer(cx: &mut TestAppContext) {
    for_all_between(cx, |room, cx, change| {
        let at = middle(cx, "busy") + point(px(0.), px(20.));
        cx.simulate_mouse_move(at, None, Modifiers::default());
        assert_eq!(painted(cx, gpui::red()).len(), 1);
        between(room, cx, change);
        assert_eq!(painted(cx, gpui::red()).len(), 1, "{}", change.0);
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        between(room, cx, change);
        assert_eq!(painted(cx, gpui::red()).len(), 0, "{}", change.0);
    });
}

#[gpui::test]
fn a_list_in_a_kept_element_stays_scrolled(cx: &mut TestAppContext) {
    for_all_between(cx, |room, cx, change| {
        let place = |cx: &mut VisualTestContext| {
            let (list, busy) = (cx.debug_bounds("in the list"), cx.debug_bounds("busy"));
            (list.unwrap().top() - busy.unwrap().top()).round()
        };
        let position = middle(cx, "in the list") - point(px(0.), px(40.));
        assert_eq!(place(cx), px(0.));
        cx.simulate_event(ScrollWheelEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-25.))),
            ..Default::default()
        });
        assert_eq!(place(cx), px(-25.));
        between(room, cx, change);
        assert_eq!(place(cx), px(-25.), "{}", change.0);
    });
}

#[gpui::test]
fn a_kept_element_stays_focused_and_hears_keys(cx: &mut TestAppContext) {
    for_all_between(cx, |room, cx, change| {
        let at = middle(cx, "busy") + point(px(0.), px(20.));
        cx.simulate_click(at, Modifiers::default());
        let focus = cx
            .update(|w, cx| w.focused(cx))
            .expect("a press focuses it");
        between(room, cx, change);
        let now = cx.update(|w, cx| w.focused(cx));
        assert_eq!(now, Some(focus), "{}", change.0);
        cx.simulate_keystrokes("a");
        assert_eq!(told(room, cx).keys.get(), 1, "{}", change.0);
        let line = format!("{:?}", gpui::blue());
        assert!(cx.scene().iter().any(|q| q.contains(&line)), "{}", change.0);
    });
}

#[gpui::test]
fn a_drag_out_of_a_kept_element_goes_on(cx: &mut TestAppContext) {
    for_all_between(cx, |room, cx, change| {
        let (none, left) = (Modifiers::default(), MouseButton::Left);
        let at = middle(cx, "dragged");
        cx.simulate_mouse_down(at, left, none);
        between(room, cx, change);
        cx.simulate_mouse_move(at + point(px(9.), px(0.)), left, none);
        between(room, cx, change);
        let to = middle(cx, "taking");
        cx.simulate_mouse_move(to, left, none);
        cx.simulate_mouse_up(to, left, none);
        assert_eq!(told(room, cx).drops.get(), 1, "{}", change.0);
    });
}

/// The tooltip comes though the element is drawn again while the pointer waits on it, and stays.
#[gpui::test]
fn a_kept_element_shows_its_tooltip(cx: &mut TestAppContext) {
    for_all_between(cx, |room, cx, change| {
        let at = middle(cx, "busy") + point(px(0.), px(20.));
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.run_until_parked();
        let tips = told(room, cx).tips.clone();
        assert!(tips.get() > 0, "{}: it comes", change.0);
        if !change.0.contains("moves") && !change.0.contains("width") {
            tips.set(0);
            room.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            assert!(tips.get() > 0, "{}: it stays", change.0);
        }
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        between(room, cx, change);
        tips.set(0);
        room.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(tips.get(), 0, "{}: it goes", change.0);
    });
}

/// A view in a kept element is drawn when it changes, though the frames before only placed it.
#[gpui::test]
fn a_view_in_a_kept_element_is_drawn_when_it_changes(cx: &mut TestAppContext) {
    for_all_between(cx, |room, cx, change| {
        for wide in [41., 52.] {
            between(room, cx, change);
            room.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            let inner = room.read_with(cx, |r, _| r.busy.inner.clone());
            inner.update(cx, |inner, cx| {
                inner.0 = wide;
                cx.notify();
            });
            cx.run_until_parked();
            let drawn = painted(cx, gpui::yellow())[0][2] / 2.;
            assert_eq!(drawn, wide, "{}", change.0);
        }
    });
}

/// The states of a kept element go with it, and no earlier.
#[gpui::test]
fn the_states_of_a_kept_element_go_with_it(cx: &mut TestAppContext) {
    let (page, cx) = open_page(cx);
    let states = |cx: &mut VisualTestContext| cx.update(|w, _| w.element_states());
    let before = states(cx);
    for step in 0..30 {
        edit(&page, cx, |p| p.lead = step as f32 * 0.4);
        assert_eq!(states(cx), before, "step {step}");
    }
    edit(&page, cx, |p| p.lines.truncate(2));
    let of_two = states(cx);
    assert!(of_two < before, "{of_two} of {before}");
    edit(&page, cx, |p| p.lines.clear());
    assert_eq!(before - states(cx), 2 * (before - of_two));
}

/// What is painted in `color`: left, top, width and height in device pixels.
fn painted(cx: &mut VisualTestContext, color: gpui::Hsla) -> Vec<[f32; 4]> {
    let color = format!("{:?}", gpui::Background::from(color));
    let place = |line: &String| -> Option<[f32; 4]> {
        let (place, _) = line.split_once(" seen ")?;
        let numbers = place.split([' ', 'x']).map(|n| n.parse().unwrap());
        numbers.collect::<Vec<_>>().try_into().ok()
    };
    let scene = cx.scene();
    let painted = scene.iter().filter(|line| line.contains(&color));
    let mut places: Vec<_> = painted.filter_map(place).collect();
    places.sort_by(|a, b| a[1].total_cmp(&b[1]));
    places
}

/// Boxes that touch share their edge on screen, wherever between two pixels they stand: none lies
/// on its neighbour and nothing shows between them. Each ends on whole pixels.
#[gpui::test]
fn boxes_that_touch_neither_overlap_nor_leave_a_gap(cx: &mut TestAppContext) {
    let (page, cx) = open_page(cx);
    for scale in [1., 1.25, 1.5, 2.] {
        cx.simulate_scale(scale);
        for step in 0..40 {
            edit(&page, cx, |page| {
                page.top = step as f32 * 0.35;
                page.lead = step as f32 * 0.85;
            });
            let upper = painted(cx, gpui::blue());
            let lower = painted(cx, gpui::green());
            assert_eq!((upper.len(), lower.len()), (4, 4));
            for (up, low) in upper.iter().zip(&lower) {
                let of = format!("scale {scale}, step {step}: {up:?} {low:?}");
                assert_eq!(up[1] + up[3], low[1], "{of}");
                assert!((up.iter().chain(low)).all(|v| v.fract() == 0.), "{of}");
            }
        }
    }
}

/// A view all of whose lengths follow the zoom, but for a line of 1 px.
struct Sheet {
    renders: usize,
    presses: Vec<Point<Pixels>>,
    moves: Vec<Point<Pixels>>,
    wheels: usize,
    line: gpui::Hsla,
}

impl Render for Sheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let part = |left: f32, top: f32, w: f32, h: f32| {
            (div().absolute().left(rems(left)).top(rems(top)))
                .w(rems(w))
                .h(rems(h))
        };
        (div().size_full().overflow_hidden().bg(gpui::white()))
            .on_scroll_wheel(cx.listener(|t, _, _, _| t.wheels += 1))
            .on_mouse_move(cx.listener(|t, e: &MouseMoveEvent, _, _| t.moves.push(e.position)))
            .child("Some words")
            .child(
                (part(1., 2., 5., 3.).bg(gpui::blue()))
                    .debug_selector(|| "sheet-button".into())
                    .rounded(rems(0.5))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|t, e: &gpui::MouseDownEvent, _, _| t.presses.push(e.position)),
                    ),
            )
            // It touches the box above.
            .child(part(1., 5., 5., 1.).bg(gpui::green()))
            .child(part(1., 6., 5., 1.).h(px(1.)).bg(self.line))
            .child(part(7., 2., 2., 2.).child(
                live(|bounds, window, _| window.paint_quad(fill(bounds, gpui::red()))).size_full(),
            ))
    }
}

/// The sheet on a canvas at `zoom`, its glyphs drawn from pictures for the zoom `pictures`.
struct ZoomedSheet {
    sheet: Entity<Sheet>,
    at: Point<f32>,
    size: f32,
    zoom: f32,
    pictures: f32,
    /// Since when it glides to the right, by a rem in 10 ms.
    glides: Option<std::time::Instant>,
    /// Something comes in, over 300 ms: how far it was in the last frame.
    comes: Option<std::rc::Rc<std::cell::Cell<f32>>>,
}

impl Render for ZoomedSheet {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let gone = |since| gpui::motion_now().duration_since(since).as_secs_f32() * 100.;
        let place = StyleRefinement::default()
            .absolute()
            .left(rems(self.at.x + self.glides.map_or(0., gone)))
            .top(rems(self.at.y))
            .w(rems(self.size))
            .h(rems(self.size));
        let sheet = AnyView::from(self.sheet.clone()).cached(place);
        let comes = self.comes.clone().map(|at| {
            let over = gpui::Animation::new(std::time::Duration::from_millis(300));
            gpui::AnimationExt::with_animation(div(), "comes", over, move |el, t| {
                at.set(t);
                el
            })
        });
        let zoomed = ZoomScope {
            scale: self.zoom,
            glyphs: Some(self.pictures / self.zoom),
            child: Some(div().size_full().child(sheet).into_any_element()),
        };
        div().size_full().child(zoomed).children(comes)
    }
}

fn open_sheet(
    cx: &mut TestAppContext,
) -> (Entity<ZoomedSheet>, Entity<Sheet>, &mut VisualTestContext) {
    let (desk, cx) = cx.add_window_view(|_, cx| ZoomedSheet {
        sheet: cx.new(|_| Sheet {
            renders: 0,
            presses: Vec::new(),
            moves: Vec::new(),
            wheels: 0,
            line: gpui::hsla(0.8, 1., 0.3, 1.),
        }),
        at: point(3.3, 2.7),
        size: 20.,
        zoom: 1.,
        pictures: 1.,
        glides: None,
        comes: None,
    });
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.simulate_scale(1.);
    cx.run_until_parked();
    let sheet = desk.read_with(cx, |d, _| d.sheet.clone());
    (desk, sheet, cx)
}

fn zoom(desk: &Entity<ZoomedSheet>, cx: &mut VisualTestContext, zoom: f32, pictures: f32) {
    desk.update(cx, |d, cx| {
        (d.zoom, d.pictures) = (zoom, pictures);
        cx.notify();
    });
    cx.run_until_parked();
}

/// While a zoom moves a view is drawn larger or smaller as it is, everything within a pixel of
/// where a render puts it; it is rendered for glyph pictures of another size, every 15%, and at rest.
#[gpui::test]
fn a_zoom_scales_a_view_without_rendering_it(cx: &mut TestAppContext) {
    let (desk, sheet, cx) = open_sheet(cx);
    let line = sheet.read_with(cx, |s, _| s.line);
    let renders = |cx: &mut VisualTestContext| sheet.read_with(cx, |s, _| s.renders);
    let look = |cx: &mut VisualTestContext| {
        [
            gpui::white(),
            gpui::blue(),
            gpui::green(),
            gpui::red(),
            line,
        ]
        .map(|c| {
            let painted = painted(cx, c);
            assert_eq!(painted.len(), 1);
            painted[0]
        })
    };
    // Rendered at `from`%, then at `percent`% with the same pictures.
    for (from, percent) in (91..100)
        .map(|to| (100, to))
        .chain((61..67).map(|to| (60, to)))
    {
        zoom(&desk, cx, from as f32 / 100., 1.);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let before = renders(cx);
        zoom(&desk, cx, percent as f32 / 100., 1.);
        assert_eq!(renders(cx), before, "at {percent}%");
        let scaled = look(cx);
        let named = cx.debug_bounds("sheet-button").unwrap();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let fresh = look(cx);
        for (scaled, fresh) in scaled.iter().zip(&fresh) {
            let near = (scaled.iter().zip(fresh)).all(|(a, b)| (a - b).abs() <= 1.);
            assert!(near, "at {percent}%: {scaled:?}, rendered {fresh:?}");
            assert!(scaled.iter().all(|v| v.fract() == 0.), "{scaled:?}");
        }
        let [_, blue, green, _, line] = scaled;
        assert_eq!(blue[1] + blue[3], green[1], "at {percent}%: they touch");
        assert_eq!(line[3], 1., "at {percent}%");
        assert!((f32::from(named.left()) - blue[0]).abs() <= 0.5);
    }
    zoom(&desk, cx, 1., 2.);
    let before = renders(cx);
    for percent in 101..200 {
        zoom(&desk, cx, percent as f32 / 100., 2.);
    }
    assert_eq!(renders(cx), before + 4, "one every 15%");
    zoom(&desk, cx, 0.85, 0.8);
    let before = renders(cx);
    zoom(&desk, cx, 0.79, 0.8);
    assert_eq!(renders(cx), before);
    zoom(&desk, cx, 0.78, 0.9);
    assert_eq!(renders(cx), before + 1, "its pictures are of another size");
    zoom(&desk, cx, 0.75, 0.9);
    assert_eq!(renders(cx), before + 1);
    zoom(&desk, cx, 0.75, 0.75);
    assert_eq!(renders(cx), before + 2, "the zoom rests");
    checked_scene(cx);
}

/// Only the zoom scales a view: one that gets another size meanwhile, or has changed, is rendered.
#[gpui::test]
fn a_view_that_changes_during_a_zoom_is_rendered(cx: &mut TestAppContext) {
    let (desk, sheet, cx) = open_sheet(cx);
    let renders = |cx: &mut VisualTestContext| sheet.read_with(cx, |s, _| s.renders);
    let before = renders(cx);
    desk.update(cx, |d, _| d.size = 20.1);
    zoom(&desk, cx, 0.9, 1.);
    assert_eq!(renders(cx), before + 1);
    sheet.update(cx, |_, cx| cx.notify());
    zoom(&desk, cx, 0.85, 1.);
    assert_eq!(renders(cx), before + 2);
    desk.update(cx, |d, _| d.at.x += 1.);
    zoom(&desk, cx, 0.85, 1.);
    assert_eq!(renders(cx), before + 2, "it only moves");
}

#[gpui::test]
fn the_pointer_reaches_a_scaled_view_where_it_is_drawn(cx: &mut TestAppContext) {
    let (desk, sheet, cx) = open_sheet(cx);
    let button = cx.debug_bounds("sheet-button").unwrap();
    zoom(&desk, cx, 0.92, 1.);
    let renders = |cx: &mut VisualTestContext| sheet.read_with(cx, |s, _| s.renders);
    let before = renders(cx);
    let now = cx.debug_bounds("sheet-button").unwrap();
    assert!((now.size.width - button.size.width * 0.92).abs() < px(0.01));
    // Its listeners know it by the places it was rendered at.
    let at = now.center();
    cx.simulate_mouse_move(at, MouseButton::Middle, Modifiers::default());
    let told = sheet.read_with(cx, |s, _| s.moves[0]);
    assert!((told - button.center()).magnitude() < 0.01, "{told:?}");
    let wheel = |modifiers: Modifiers| ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(5.))),
        modifiers,
        ..Default::default()
    };
    cx.simulate_event(wheel(Modifiers::control()));
    assert_eq!(renders(cx), before, "a step of the zoom");
    cx.simulate_event(wheel(Modifiers::default()));
    assert_eq!(renders(cx), before + 1, "it scrolls by px of what it shows");
    assert_eq!(sheet.read_with(cx, |s, _| s.wheels), 2);
    zoom(&desk, cx, 0.9, 1.);
    let at = cx.debug_bounds("sheet-button").unwrap().center();
    cx.simulate_click(at, Modifiers::default());
    assert_eq!(sheet.read_with(cx, |s, _| s.presses.clone()), [at]);
}

/// Time goes by between the frame that shows and a press. The view is drawn once more where it
/// stood, or the press would hit what the glide has brought under the pointer since.
#[gpui::test]
fn a_press_hits_what_showed_though_the_view_glides(cx: &mut TestAppContext) {
    let (desk, sheet, cx) = open_sheet(cx);
    desk.update(cx, |d, cx| {
        d.glides = Some(gpui::motion_now());
        cx.notify();
    });
    cx.next_frame();
    desk.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let shown = cx.debug_bounds("sheet-button").unwrap();
    let at = point(shown.left() + px(1.), shown.center().y);
    let ms = std::time::Duration::from_millis;
    cx.executor().advance_clock(ms(30));
    cx.simulate_click(at, Modifiers::default());
    assert_eq!(sheet.read_with(cx, |s, _| s.presses.len()), 1);
    // The next frame is on time again.
    desk.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let now = cx.debug_bounds("sheet-button").unwrap();
    assert!(now.left() - shown.left() > px(40.), "{now:?} {shown:?}");
}

/// A window that stood still for long has an old last frame. What begins in the draw before a press
/// begins now, not then: it would be over in the next frame.
#[gpui::test]
fn what_begins_with_a_press_after_a_long_rest_plays_whole(cx: &mut TestAppContext) {
    let (desk, sheet, cx) = open_sheet(cx);
    zoom(&desk, cx, 0.96, 1.);
    let ms = std::time::Duration::from_millis;
    cx.executor().advance_clock(ms(60_000));
    cx.run_until_parked();
    let far = std::rc::Rc::new(std::cell::Cell::new(-1.));
    // It arrived, and no frame was drawn for it yet.
    desk.update(cx, |d, _| d.comes = Some(far.clone()));
    let renders = |cx: &mut VisualTestContext| sheet.read_with(cx, |s, _| s.renders);
    let before = renders(cx);
    let at = cx.debug_bounds("sheet-button").unwrap().center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    assert_eq!(
        (renders(cx), far.get()),
        (before + 1, 0.),
        "drawn for the press"
    );
    for (more, t) in [(150, 0.5), (75, 0.75), (75, 1.)] {
        cx.executor().advance_clock(ms(more));
        desk.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert!((far.get() - t).abs() < 0.01, "{} instead of {t}", far.get());
    }
}
