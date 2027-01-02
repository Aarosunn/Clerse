use super::*;
use crate::app::picker::Own;
use crate::chat::slash::SuggestBody;
use clerse_theme::components::{ChipMark, FileChip, PickAt};

pub(super) fn model_label(t: &Workbench, win: WinId, label: &str) -> String {
    t.controls.model_label(win, Own::first(label))
}

fn picker(t: &Workbench) -> Option<(usize, PickAt)> {
    t.controls.picker().map(|v| (v.shown, v.cursor))
}

#[gpui::test]
fn clicking_a_margin_icon_moves_the_cursor_and_toggles_its_attachment(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    let (item, target) = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!("a thread")
        };
        let opens = |it: &Item| match it {
            Item::Assistant { attachments, .. } => attachments.iter().find_map(|a| a.opens),
            _ => None,
        };
        let mut found = items.iter().enumerate();
        found
            .find_map(|(i, it)| Some((i, opens(it)?)))
            .expect("an attachment")
    });
    assert!(!wb.read_with(cx, |t, _| t.hidden.contains(&target)));
    click_on(cx, sel(format!("reply-1-{item}")));
    cx.simulate_keystrokes("o");
    wb.read_with(cx, |t, _| {
        assert_eq!(t.cursor, Some((1, item)), "the cursor is on that message");
        assert!(t.hidden.contains(&target), "o on it: its window closed");
    });
    cx.simulate_keystrokes("o");
    assert!(
        !wb.read_with(cx, |t, _| t.hidden.contains(&target)),
        "and back"
    );
}

#[gpui::test]
fn the_model_picker_opens_by_click_and_key_and_owns_the_keys(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    let before = wb.read_with(cx, |t, _| (t.cursor, t.camera, t.scene.selected));
    cx.simulate_keystrokes("ctrl-m");
    assert_eq!(
        wb.read_with(cx, |t, _| (t.controls.open, picker(t))),
        (Some((Menu::Model, 1)), Some((0, PickAt::Model(1))))
    );
    cx.simulate_keystrokes("j h");
    wb.read_with(cx, |t, _| {
        assert_eq!((t.cursor, t.camera, t.scene.selected), before);
        assert_eq!(picker(t), Some((0, PickAt::Account(0))));
    });
    cx.simulate_keystrokes("l j j enter");
    wb.read_with(cx, |t, _| {
        assert_eq!(t.controls.open, None);
        assert_eq!(model_label(t, 1, "Opus 5.5"), "Sonnet 5.5");
    });
    click_on(cx, "composer-model");
    draw(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    draw(cx);
    let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
    let panel = cx.debug_bounds("picker-panel").unwrap();
    let rule = cx.debug_bounds("picker-rule").unwrap();
    assert!(rule.size.width > panel.size.width / 4., "{rule:?}");
    let foot = cx.debug_bounds("composer-box").unwrap().bottom() - panel.bottom();
    assert!(
        (f32::from(foot) / zoom - 48.).abs() < 1.5,
        "{foot} at {zoom}"
    );
    let button = cx.debug_bounds("composer-stop").unwrap();
    assert!(panel.bottom() < button.top());
    assert_eq!(
        wb.read_with(cx, |t, _| t.controls.open),
        Some((Menu::Model, 1))
    );
    click_on(cx, "picker-model-3");
    wb.read_with(cx, |t, cx| {
        assert_eq!(t.controls.open, None);
        assert_eq!(model_label(t, 1, "Opus 5.5"), "Haiku 5.5");
        let shown = t.windows[&1].read(cx).composer_ui.clone().unwrap();
        assert_eq!(shown.model, "Haiku 5.5", "the composer shows it");
    });
    click_on(cx, "composer-attach");
    assert_eq!(
        wb.read_with(cx, |t, _| t.controls.open),
        Some((Menu::Attach, 1))
    );
    assert_eq!(
        wb.read_with(cx, |t, _| t.controls.cursor),
        None,
        "no row lit"
    );
    click(cx, point(px(355.), px(700.)));
    assert_eq!(
        wb.read_with(cx, |t, _| (t.controls.open, t.camera)),
        (None, before.1)
    );
    cx.simulate_keystrokes("ctrl-u");
    assert_eq!(wb.read_with(cx, |t, _| t.controls.cursor), Some(0));
}

#[gpui::test]
fn a_branchs_model_picker_hangs_over_the_views_beside_it(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-tiles").unwrap(), cx);
    let (branch, right) = wb.update(cx, |t, cx| {
        let chats = t.scene.windows.iter().filter(|w| w.is_chat());
        let w = chats.max_by(|a, b| a.rect.x.total_cmp(&b.rect.x)).unwrap();
        let (id, r) = (w.id, w.rect);
        t.camera.zoom = 0.7;
        t.camera.pan = point(500. - r.x * 0.7, 200. - r.y * 0.7);
        cx.notify();
        (id, px(500. + r.w * 0.7))
    });
    click(cx, point(right - px(150.), px(260.)));
    cx.simulate_keystrokes("ctrl-m");
    assert_eq!(
        wb.read_with(cx, |t, _| t.controls.open),
        Some((Menu::Model, branch))
    );
    let before = wb.read_with(cx, |t, _| t.scene.selected);
    let row = cx.debug_bounds("picker-level-1").unwrap();
    click_on(cx, "picker-level-1");
    assert!(row.center().x > right, "past the branch's edge: {row:?}");
    wb.read_with(cx, |t, _| {
        assert_eq!(t.controls.open, None, "picked");
        assert_eq!(
            t.controls
                .composer(branch, Own::first(""))
                .effort
                .as_deref(),
            Some("Medium")
        );
        assert_eq!(t.scene.selected, before, "the card under it got nothing");
    });
}

#[gpui::test]
fn the_context_meter_opens_the_panel_above_the_box_and_a_press_outside_closes_it(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    click_on(cx, "composer-context");
    assert_eq!(
        wb.read_with(cx, |t, _| t.controls.open),
        Some((Menu::Context, 1))
    );
    draw(cx);
    let meter = cx.debug_bounds("composer-context").unwrap();
    let close = cx.debug_bounds("ctx-close").expect("the panel is drawn");
    assert!(
        close.bottom() < meter.top(),
        "above the composer: {close:?}"
    );
    assert!(
        close.right() <= meter.right() + px(40.),
        "its right edge sits 40 px past the meter's"
    );
    assert!(cx.debug_bounds("ctx-row-0").is_some(), "category rows");
    click_on(cx, "ctx-close");
    assert_eq!(wb.read_with(cx, |t, _| t.controls.open), None);
    click_on(cx, "composer-context");
    click(cx, point(px(355.), px(700.)));
    assert_eq!(wb.read_with(cx, |t, _| t.controls.open), None);
}

#[gpui::test]
fn the_context_panel_opens_where_a_pan_left_the_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let opened = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("ctrl-g");
        let meter = cx.debug_bounds("composer-context").unwrap();
        let close = cx.debug_bounds("ctx-close").expect("the panel is drawn");
        (close.right() - meter.right(), close.bottom() - meter.top())
    };
    let before = opened(cx);
    cx.simulate_keystrokes("ctrl-g");
    assert_eq!(wb.read_with(cx, |t, _| t.controls.open), None);
    let meter = cx.debug_bounds("composer-context").unwrap();
    let views = cx.update(|w, _| w.draw_counters().views);
    wb.update(cx, |t, cx| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.pan.x += 60.;
        t.camera.pan.y -= 40.;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(views, cx.update(|w, _| w.draw_counters().views));
    let moved = cx.debug_bounds("composer-context").unwrap().origin - meter.origin;
    assert_eq!(moved, point(px(60.), px(-40.)));
    let after = opened(cx);
    assert!((after.0 - before.0).abs() < px(1.), "{before:?} {after:?}");
    assert!((after.1 - before.1).abs() < px(6.), "{before:?} {after:?}");
}

#[gpui::test]
fn the_context_panel_moves_nothing_under_it(cx: &mut TestAppContext) {
    let (_, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    let shut = cx.debug_bounds("composer-box").expect("the box");
    cx.simulate_keystrokes("ctrl-g");
    advance_chats(cx, 0.5);
    assert!(cx.debug_bounds("ctx-panel").is_some());
    assert_eq!(cx.debug_bounds("composer-box"), Some(shut));
}

#[gpui::test]
fn the_context_panel_ends_at_its_chats_foot_and_scrolls(cx: &mut TestAppContext) {
    let mut scene = fixtures::load("canvas-1").unwrap();
    for w in &mut scene.windows {
        if let Body::Thread {
            composer: Composer::Full { context, .. },
            ..
        } = &mut w.body
        {
            let skills = std::sync::Arc::make_mut(context)
                .rows
                .iter_mut()
                .find(|r| r.name == "Skills");
            let one = ("a-skill".to_string(), "1k".to_string());
            skills.expect("the sample has skills").items = vec![one; 60];
        }
    }
    let (_, cx) = open(scene, cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-g");
    advance_chats(cx, 0.5);
    let shut = cx.debug_bounds("ctx-panel").expect("the panel");
    let free = cx.debug_bounds("ctx-dim").unwrap();
    assert!(
        shut.contains(&free.center()),
        "it all fits: {shut:?} {free:?}"
    );
    click_on(cx, "ctx-row-2");
    advance_chats(cx, 0.5);
    let grown = cx.debug_bounds("ctx-panel").unwrap();
    let foot = cx.debug_bounds("composer-box").unwrap().bottom();
    assert_eq!(grown.top(), shut.top(), "its top stays");
    assert!(
        grown.bottom() > foot && grown.bottom() <= foot + px(16.5),
        "{grown:?} {foot:?}"
    );
    assert!(cx.debug_bounds("ctx-dim").unwrap().top() > grown.bottom());
    cx.simulate_event(gpui::ScrollEvent {
        position: grown.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-5000.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    });
    cx.run_until_parked();
    let free = cx.debug_bounds("ctx-dim").unwrap();
    assert!(
        free.bottom() <= grown.bottom(),
        "reached: {free:?} {grown:?}"
    );
    assert!(
        cx.debug_bounds("ctx-close").unwrap().top() > grown.top(),
        "the head stays"
    );
}

#[gpui::test]
fn composer_clicks_send_like_enter_and_ui_only_ones_send_nothing(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    camera_saved(&wb, cx);
    click_on(cx, "composer-model");
    click_on(cx, "picker-model-0");
    click_on(cx, "composer-attach");
    click_on(cx, "popover-row-3");
    cx.simulate_keystrokes("escape");
    let asks = [Call::MessageInbox { node_id: 1 }];
    assert_eq!(sent(&wb, cx), asks, "the popovers only ask");
    let win = wb.read_with(cx, |t, _| t.composer_win.unwrap());
    assert_eq!(
        wb.read_with(cx, |t, _| model_label(t, win, "x")),
        "Fable 5.2"
    );
    cx.simulate_keystrokes("enter");
    cx.simulate_input("hi");
    click_on(cx, "composer-send");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnSend {
            node_id: 2,
            prompt: "hi".into(),
            options: clerse_protocol::TurnOptions {
                account_id: Some(1),
                model: Some("fable".into()),
                effort: None,
            },
            attachments: vec![],
            goes_on: true,
        }]
    );
}

pub(super) fn pick_model(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    account: usize,
    at: PickAt,
) {
    use crate::app::ui_state::UiAction;
    wb.update_in(cx, |t, w, cx| {
        t.open_menu(Menu::Model, w, cx);
        t.ui_action(UiAction::PickRow(PickAt::Account(account)), w, cx);
        t.ui_action(UiAction::PickRow(at), w, cx);
        assert_eq!(t.controls.open, None);
    });
}

#[gpui::test]
fn a_box_that_is_left_names_what_was_picked_in_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes.push(node(5, None, Role::User));
        l.model.nodes.push(node(6, Some(5), Role::Assistant));
        l.dirty = true;
    });
    draw(cx);
    let select = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, id| {
        wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Select(id), w, cx));
        draw(cx);
    };
    select(&wb, cx, 1);
    assert!(cx.debug_bounds("composer-effort").is_none());
    wb.update(cx, |t, cx| {
        let picked = clerse_protocol::TurnOptions {
            account_id: Some(1),
            model: Some("haiku".into()),
            effort: Some("low".into()),
        };
        t.controls.pick_again(1, picked);
        cx.notify();
    });
    select(&wb, cx, 5);
    assert!(cx.debug_bounds("composer-effort").is_some());
    let picked = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            t.windows[&1]
                .read(cx)
                .composer_ui
                .clone()
                .map(|v| (v.model, v.effort.unwrap_or_default()))
        })
    };
    let names = ("Haiku 5.5".to_string(), "Low".to_string());
    assert_eq!(picked(&wb, cx), Some(names.clone()));
    select(&wb, cx, 1);
    assert_eq!(picked(&wb, cx), Some(names));
}

fn from_elsewhere(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    id: NodeId,
    parent: NodeId,
    runs_on: &clerse_protocol::TurnOptions,
) {
    let mut asks = node(id, Some(parent), Role::User);
    asks.account_id = runs_on.account_id.unwrap();
    asks.content.model = runs_on.model.clone();
    asks.content.effort = runs_on.effort.clone();
    let mut answers = node(id + 1, Some(id), Role::Assistant);
    answers.account_id = asks.account_id;
    for node in [asks, answers] {
        incoming(
            wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::NodeCreated { node })),
        );
    }
    draw(cx);
}

fn runs_on(account: i64, model: &str, effort: Option<&str>) -> clerse_protocol::TurnOptions {
    clerse_protocol::TurnOptions {
        account_id: Some(account),
        model: Some(model.into()),
        effort: effort.map(Into::into),
    }
}

fn haiku_chat(cx: &mut TestAppContext) -> super::unsent::App<'_> {
    let mut nodes = super::unsent::chat(clerse_protocol::NodeStatus::Done);
    nodes[0].content.model = Some("haiku".into());
    let (wb, cx) = super::unsent::app(cx, nodes);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Select(2), w, cx));
    draw(cx);
    assert_eq!(options(&wb, cx).model.as_deref(), Some("haiku"));
    (wb, cx)
}

fn options(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> clerse_protocol::TurnOptions {
    wb.read_with(cx, |t, _| t.controls.options(1))
}

fn goes(wb: &Entity<Workbench>, cx: &mut VisualTestContext, text: &str) -> Option<String> {
    cx.simulate_keystrokes("enter");
    cx.simulate_input(text);
    cx.simulate_keystrokes("enter");
    let calls = sent(wb, cx);
    let on = calls.into_iter().find_map(|c| match c {
        Call::TurnSend { options, .. } => Some(options),
        _ => None,
    });
    on.expect("it goes out").effort
}

#[gpui::test]
fn a_level_that_was_left_out_does_not_come_back(cx: &mut TestAppContext) {
    let mut nodes = super::unsent::chat(clerse_protocol::NodeStatus::Done);
    let first = &mut nodes[0].content;
    (first.model, first.effort) = (Some("opus".into()), Some("high".into()));
    let (wb, cx) = super::unsent::app(cx, nodes);
    wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Select(2), w, cx));
    draw(cx);
    assert_eq!(options(&wb, cx).effort.as_deref(), Some("high"));
    let none = runs_on(1, "opus", None);
    wb.update(cx, |t, _| {
        t.controls.pick_again(1, none.clone());
        t.controls.picked(1, Some(2));
    });
    assert_eq!(goes(&wb, cx, "one"), None);
    from_elsewhere(&wb, cx, 10, 2, &none);
    let says = wb.read_with(cx, |t, cx| {
        let view = t.windows[&1].read(cx).composer_ui.clone();
        view.unwrap().effort
    });
    assert_eq!(says, None);
    assert_eq!(goes(&wb, cx, "two"), None);
}

#[gpui::test]
fn a_box_nobody_picked_in_follows_the_last_message_of_its_chat(cx: &mut TestAppContext) {
    let (wb, cx) = haiku_chat(cx);
    let moved = runs_on(4, "gpt-6.3-astra", Some("high"));
    from_elsewhere(&wb, cx, 10, 2, &moved);
    let says = wb.read_with(cx, |t, cx| {
        let view = t.windows[&1].read(cx).composer_ui.clone();
        view.map(|v| (v.model, v.effort))
    });
    let (model, effort) = says.unwrap();
    assert!(!model.contains("Haiku"), "{model}");
    assert_eq!(effort.as_deref(), Some("High"));
    cx.simulate_keystrokes("enter");
    cx.simulate_input("go on");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    let on = calls.iter().find_map(|c| match c {
        Call::TurnSend { options, .. } => Some(options),
        _ => None,
    });
    assert_eq!(on, Some(&moved), "{calls:?}");
}

#[gpui::test]
fn a_pick_stays_until_its_account_is_not_the_chats_any_more(cx: &mut TestAppContext) {
    let (wb, cx) = haiku_chat(cx);
    pick_model(&wb, cx, 0, PickAt::Model(1));
    from_elsewhere(&wb, cx, 10, 2, &runs_on(1, "sonnet", None));
    assert_eq!(options(&wb, cx), runs_on(1, "opus", None));
    let moved = runs_on(4, "gpt-6.3-astra", None);
    from_elsewhere(&wb, cx, 12, 11, &moved);
    assert_eq!(options(&wb, cx), moved);
    let kept = wb.update(cx, |t, cx| t.unsent(cx));
    assert_eq!(kept, [], "the pick is over");
    pick_model(&wb, cx, 1, PickAt::Model(1));
    from_elsewhere(&wb, cx, 14, 13, &runs_on(4, "gpt-6-luna", None));
    assert_eq!(options(&wb, cx), runs_on(2, "opus", None));
}

#[gpui::test]
fn the_cache_cue_shows_after_a_change_and_not_after_the_same_pick(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.model_name = Some("opus".into());
        l.dirty = true;
    });
    draw(cx);
    let cue = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            t.controls.composer(1, Own::first("Opus 5.5")).cue.is_some()
        })
    };
    pick_model(&wb, cx, 0, PickAt::Model(1));
    assert!(!cue(&wb, cx), "it ran on Opus already");
    pick_model(&wb, cx, 1, PickAt::Model(1));
    assert!(cue(&wb, cx), "another account has no cache of this chat");
}

#[gpui::test]
fn the_cache_cue_shows_only_where_the_pick_loses_the_cache(cx: &mut TestAppContext) {
    use PickAt::{Level, Model};
    const EFFORT: &[PickAt] = &[Level(0)];
    let table: &[(i64, &str, &[PickAt], bool)] = &[
        (1, "claude-opus-5-5", EFFORT, false),
        (1, "claude-opus-5-6[1m]", EFFORT, false),
        (1, "claude-sonnet-5-5", EFFORT, false),
        (1, "claude-fable-5-1", EFFORT, false),
        (1, "claude-fable-5-2", EFFORT, false),
        (1, "claude-haiku-5-5", EFFORT, false),
        (1, "claude-opus-4-6", EFFORT, true),
        (1, "claude-opus-4-20250514", EFFORT, true),
        (1, "claude-sonnet-4-6[1m]", EFFORT, true),
        (1, "claude-fable-5", EFFORT, true),
        (1, "claude-haiku-4-5-20251001", EFFORT, true),
        (1, "claude-3-5-sonnet-20241022", EFFORT, true),
        (1, "claude-mythos-preview", EFFORT, true),
        (3, "claude-opus-5-5-high", EFFORT, true),
        (1, "claude-opus-5-5", &[Model(0)], true),
        (1, "claude-opus-5-5", &[Model(3)], true),
        (1, "claude-opus-5-5", &[Model(0), Level(0)], true),
        (1, "claude-opus-5-5", &[Model(0), Model(1)], false),
        (1, "claude-opus-4-6", &[Model(0), Model(1)], true),
    ];
    let mut wrong = vec![];
    for &(account, answered, picks, lost) in table {
        let (wb, cx) = open_live(cx);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            for n in &mut l.model.nodes {
                n.account_id = account;
            }
            l.model.nodes[1].content.model = Some(answered.into());
            l.dirty = true;
        });
        draw(cx);
        for &at in picks {
            pick_model(&wb, cx, account as usize - 1, at);
        }
        let cue = cue_of(&wb, cx);
        if (cue == crate::chat::CACHE_RESET_CUE) != lost {
            wrong.push((account, answered, picks, cue));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[gpui::test]
fn the_cache_cue_follows_the_model_that_answered_after_the_pick(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    pick_model(&wb, cx, 0, PickAt::Level(0));
    let answers = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, id, parent, model: &str| {
        let mut node = node(id, Some(parent), Role::Assistant);
        node.content.model = Some(model.into());
        let created = Event::NodeCreated { node };
        incoming(wb, cx, Incoming::msg(ServerMsg::event(created)));
        draw(cx);
    };
    answers(&wb, cx, 3, 2, "claude-opus-5-5");
    assert_eq!(cue_of(&wb, cx), "");
    answers(&wb, cx, 4, 3, "claude-sonnet-4-6");
    assert_eq!(cue_of(&wb, cx), crate::chat::CACHE_RESET_CUE);
}

fn cleared_chat<'a>(
    cx: &'a mut TestAppContext,
    answered_before: &str,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.nodes[1].content.model = Some(answered_before.into());
        l.dirty = true;
    });
    let cleared = Event::ChatCleared {
        node_id: 1,
        session_epoch: 1,
    };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(cleared)));
    draw(cx);
    (wb, cx)
}

fn said_since_clear(wb: &Entity<Workbench>, cx: &mut VisualTestContext, model: Option<&str>) {
    let asks = node(3, Some(2), Role::User);
    let mut answers = node(4, Some(3), Role::Assistant);
    answers.content.model = model.map(Into::into);
    for mut node in [asks, answers] {
        node.content.session_epoch = 1;
        let created = Event::NodeCreated { node };
        incoming(wb, cx, Incoming::msg(ServerMsg::event(created)));
    }
    draw(cx);
}

#[gpui::test]
fn the_cache_cue_knows_only_the_session_since_the_last_clear(cx: &mut TestAppContext) {
    let (wb, cx2) = cleared_chat(cx, "claude-opus-4-6");
    pick_model(&wb, cx2, 0, PickAt::Level(0));
    assert_eq!(cue_of(&wb, cx2), "", "a cleared chat has no cache");
    said_since_clear(&wb, cx2, Some("claude-opus-5-5"));
    pick_model(&wb, cx2, 0, PickAt::Level(1));
    assert_eq!(cue_of(&wb, cx2), "");

    let (wb, cx) = cleared_chat(cx, "claude-opus-5-5");
    said_since_clear(&wb, cx, None);
    pick_model(&wb, cx, 0, PickAt::Level(0));
    assert_eq!(cue_of(&wb, cx), crate::chat::CACHE_RESET_CUE);
}

fn in_mode(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    mode: clerse_protocol::PermissionMode,
) {
    let claude = clerse_protocol::Driver::Claude;
    let cli = (mode == clerse_protocol::PermissionMode::Bypass).then_some(claude);
    told_mode(wb, cx, 1, cli);
}

fn told_mode(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    head: NodeId,
    cli: Option<clerse_protocol::Driver>,
) {
    use clerse_protocol::PermissionMode as P;
    let is = Event::ChatModeUpdated {
        node_id: head,
        mode: cli.map_or(P::Auto, |_| P::Bypass),
        bypass_cli: cli,
    };
    incoming(wb, cx, Incoming::msg(ServerMsg::event(is)));
    sent(wb, cx);
}

fn to_auto(node: NodeId) -> Vec<Call> {
    vec![Call::ChatSetMode {
        node_id: node,
        mode: clerse_protocol::PermissionMode::Auto,
        account_id: None,
    }]
}

fn cue_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    let own = Own::first("Opus 5.5");
    let cue = wb.read_with(cx, |t, _| t.controls.composer(1, own).cue);
    cue.unwrap_or_default()
}

#[gpui::test]
fn bypass_stays_with_the_cli_it_was_picked_for(cx: &mut TestAppContext) {
    use clerse_protocol::PermissionMode as P;
    let (wb, cx) = open_live(cx);
    in_mode(&wb, cx, P::Bypass);
    pick_model(&wb, cx, 1, PickAt::Model(0));
    assert_eq!(sent(&wb, cx), vec![], "another login of the same CLI");
    assert!(!cue_of(&wb, cx).contains("Bypass"));
    pick_model(&wb, cx, 3, PickAt::Model(0));
    assert_eq!(sent(&wb, cx), to_auto(2));
    in_mode(&wb, cx, P::Auto);
    let next = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).modes.map(|m| m.driver));
    assert_eq!(next, Some(clerse_protocol::Driver::Codex));
    let cue = cue_of(&wb, cx);
    assert!(
        cue.contains("Bypass off here: pick it again if you want it"),
        "{cue}"
    );
    click_on(cx, "win-mode-frame-1");
    let set = serde_json::to_value(sent(&wb, cx)).unwrap();
    assert_eq!(
        set[0]["params"],
        json!({"node_id": 2, "mode": "bypass", "account_id": 4})
    );
    assert!(!cue_of(&wb, cx).contains("Bypass"));
    told_mode(&wb, cx, 1, Some(clerse_protocol::Driver::Codex));
    pick_model(&wb, cx, 0, PickAt::Model(0));
    assert_eq!(sent(&wb, cx), to_auto(2));
    in_mode(&wb, cx, P::Auto);
    for account in [3, 2, 0] {
        pick_model(&wb, cx, account, PickAt::Model(0));
        assert_eq!(sent(&wb, cx), vec![]);
    }
    in_mode(&wb, cx, P::Bypass);
    pick_model(&wb, cx, 2, PickAt::Model(0));
    assert_eq!(sent(&wb, cx), to_auto(2));
    assert!(cue_of(&wb, cx).contains("Bypass off: this account has none"));
}

fn pill_and_cue(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> (String, String) {
    draw(cx);
    wb.read_with(cx, |t, cx| {
        let w = t.windows[&1].read(cx);
        let pill = crate::chat::mode::pill(w.win.mode.unwrap().0, w.modes.unwrap());
        let cue = w.composer_ui.as_ref().and_then(|c| c.cue.clone());
        (pill.label.to_string(), cue.unwrap_or_default())
    })
}

#[gpui::test]
fn the_pill_shows_the_mode_of_the_reply_that_runs(cx: &mut TestAppContext) {
    use clerse_protocol::{Driver, NodeStatus, PermissionMode as P};
    let (wb, cx) = open_live(cx);
    let reply = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, status, ran: P| {
        let nodes = wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            [1, 2].map(|id| l.model.message(id).unwrap().clone())
        });
        let [mut asked, mut reply] = nodes;
        asked.content.permission_mode = Some(ran);
        reply.status = status;
        for node in [asked, reply] {
            incoming(
                wb,
                cx,
                Incoming::msg(ServerMsg::event(Event::NodeUpdated { node })),
            );
        }
    };
    let is = |pill: &str, cue: &str| (pill.to_string(), cue.to_string());
    let bypass_runs = is("bypass", "Next message: auto");
    in_mode(&wb, cx, P::Bypass);
    reply(&wb, cx, NodeStatus::Streaming, P::Bypass);
    assert_eq!(pill_and_cue(&wb, cx), is("bypass", ""));

    click_on(cx, "win-mode-frame-1");
    assert_eq!(sent(&wb, cx), to_auto(2));
    in_mode(&wb, cx, P::Auto);
    assert_eq!(pill_and_cue(&wb, cx), bypass_runs);
    click_on(cx, "win-mode-frame-1");
    let set = serde_json::to_value(sent(&wb, cx)).unwrap();
    assert_eq!(set[0]["params"]["mode"], "bypass");
    in_mode(&wb, cx, P::Bypass);
    assert_eq!(pill_and_cue(&wb, cx), is("bypass", ""));

    pick_model(&wb, cx, 3, PickAt::Model(0));
    assert_eq!(sent(&wb, cx), to_auto(2));
    in_mode(&wb, cx, P::Auto);
    let (pill, cue) = pill_and_cue(&wb, cx);
    assert_eq!(pill, "bypass");
    assert!(cue.starts_with("Bypass off here") && !cue.contains("Next message: auto"));
    reply(&wb, cx, NodeStatus::Done, P::Bypass);
    assert_eq!(pill_and_cue(&wb, cx).0, "auto", "nothing runs any more");

    reply(&wb, cx, NodeStatus::Streaming, P::Auto);
    draw(cx);
    click_on(cx, "win-mode-frame-1");
    let set = serde_json::to_value(sent(&wb, cx)).unwrap();
    assert_eq!(set[0]["params"]["mode"], "bypass");
    told_mode(&wb, cx, 1, Some(Driver::Codex));
    let (pill, cue) = pill_and_cue(&wb, cx);
    assert_eq!(pill, "auto");
    assert!(cue.starts_with("Next message: bypass"), "{cue}");
}

#[gpui::test]
fn bypass_ends_only_in_the_window_whose_account_was_picked(cx: &mut TestAppContext) {
    use clerse_protocol::{Driver, PermissionMode as P};
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.dirty = true;
    });
    draw(cx);
    for head in [1, 3] {
        told_mode(&wb, cx, head, Some(Driver::Claude));
    }
    for (win, tip) in [(3, 4), (1, 2)] {
        wb.update(cx, |t, cx| t.click_window(win, None, cx));
        draw(cx);
        sent(&wb, cx);
        assert_eq!(wb.read_with(cx, |t, _| t.composer_win), Some(win));
        pick_model(&wb, cx, 3, PickAt::Model(0));
        assert_eq!(sent(&wb, cx), to_auto(tip));
        told_mode(&wb, cx, win as NodeId, None);
        let other = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.permission_mode(1));
        let still = if win == 3 { P::Bypass } else { P::Auto };
        assert_eq!(other, still);
    }
}

#[gpui::test]
fn bypass_picked_in_an_empty_workspace_does_not_go_to_another_cli(cx: &mut TestAppContext) {
    use clerse_protocol::PermissionMode as P;
    let (wb, cx) = open_empty(cx);
    let accounts = fixtures::accounts();
    let known = Event::AccountsUpdated { accounts };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(known)));
    let mode = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.first_mode())
    };
    draw(cx);
    click_on(cx, "win-mode-frame-0");
    assert_eq!(mode(cx), P::Bypass);
    for account in [3, 2, 0] {
        pick_model(&wb, cx, account, PickAt::Model(0));
        assert_eq!(mode(cx), P::Auto);
    }
    wb.update_in(cx, |t, w, cx| t.on_submit("hi".into(), w, cx));
    let calls = sent(&wb, cx);
    let create = calls
        .iter()
        .find(|c| matches!(c, Call::BranchCreate { .. }));
    let mut made = node(5, None, Role::User);
    made.status = clerse_protocol::NodeStatus::Draft;
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let create = create.expect("a new chat");
            let next = l.model.on_response(create, Ok(json!(made)));
            l.send_all(next);
            l.dirty = true;
        });
    });
    let calls = sent(&wb, cx);
    assert!(
        !calls.iter().any(|c| matches!(c, Call::ChatSetMode { .. })),
        "{calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|c| matches!(c, Call::TurnSend { node_id: 5, .. })),
        "{calls:?}"
    );
}

#[gpui::test]
fn a_bypass_chat_goes_to_auto_with_an_account_that_has_no_bypass(cx: &mut TestAppContext) {
    use clerse_protocol::PermissionMode as P;
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.accounts[1].capabilities.modes = vec![P::Auto];
        l.dirty = true;
    });
    in_mode(&wb, cx, P::Bypass);
    pick_model(&wb, cx, 1, PickAt::Model(0));
    assert_eq!(sent(&wb, cx), to_auto(2));
    in_mode(&wb, cx, P::Auto);
    assert!(!wb.read_with(cx, |t, cx| t.windows[&1].read(cx).modes.unwrap().bypass));
    let cue = cue_of(&wb, cx);
    assert!(cue.contains("Bypass off: this account has none"), "{cue}");
    click_on(cx, "win-mode-frame-1");
    assert_eq!(sent(&wb, cx), vec![]);
}

#[gpui::test]
fn the_first_click_on_an_unselected_branchs_minus_minimises_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        branch_3_made(&mut l.model);
        l.model.apply(Event::NodeCreated {
            node: node(4, Some(3), Role::Assistant),
        });
        l.model.select(Some(2));
        l.dirty = true;
    });
    draw(cx);
    assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(1));
    let r = rect_of(&wb, cx, 3);
    wb.update(cx, |t, _| {
        t.glide = None;
        let z = t.camera.zoom;
        t.camera.pan = point(300. - r.x * z, 300. - r.y * z);
    });
    sent(&wb, cx);
    draw(cx);
    assert!(cx.debug_bounds("win-close-frame-3").is_none(), "no bin");
    let at = cx.debug_bounds("win-min-frame-3").unwrap().center();
    let none = Modifiers::default();
    cx.simulate_mouse_move(at, None, none);
    cx.simulate_mouse_down(at, MouseButton::Left, none);
    draw(cx);
    cx.simulate_mouse_up(at, MouseButton::Left, none);
    assert!(
        sent(&wb, cx).iter().any(|c| matches!(
            c,
            Call::BranchDock {
                node_id: 3,
                docked: true
            }
        )),
        "the branch is minimised"
    );
}

fn chips(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<FileChip> {
    cx.run_until_parked();
    wb.read_with(cx, |t, cx| {
        let win = t.composer_win.unwrap();
        t.windows[&win].read(cx).composer_ui.clone().unwrap().chips
    })
}

pub(super) fn chip_names(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
    let chips = chips(wb, cx);
    chips.iter().map(|c| c.name.to_string()).collect()
}

#[gpui::test]
fn a_picture_chip_has_a_thumbnail_made_once_and_freed_with_it(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let mut png = std::io::Cursor::new(vec![]);
    image::RgbImage::new(64, 40)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let add = |cx: &mut VisualTestContext, name: &str, bytes: &[u8]| {
        let a = crate::chat::attach::image_input(name, "image/png", bytes).unwrap();
        wb.update_in(cx, |t, w, cx| t.with_live(w, cx, |l| l.model.attach(a)));
    };
    add(cx, "a.png", png.get_ref());
    let ChipMark::Picture(Some(made)) = chips(&wb, cx)[0].mark.clone() else {
        panic!("a thumbnail")
    };
    add(cx, "broken.png", b"no picture");
    let marks: Vec<_> = chips(&wb, cx).into_iter().map(|c| c.mark).collect();
    assert_eq!(
        marks,
        [
            ChipMark::Picture(Some(made.clone())),
            ChipMark::Picture(None)
        ],
        "the first is not made again"
    );
    let freed = std::sync::Arc::downgrade(&made);
    drop((made, marks));
    draw(cx);
    assert!(cx.debug_bounds("composer-chip-thumb-0").is_some());
    click_on(cx, "composer-chip-x-0");
    // Two frames: gpui holds the last drawn one.
    for _ in 0..2 {
        draw(cx);
    }
    assert_eq!(chip_names(&wb, cx), ["broken.png"]);
    assert_eq!(wb.read_with(cx, |t, _| t.thumbs.len()), 1);
    assert!(freed.upgrade().is_none(), "nothing holds the picture");
}

#[gpui::test]
fn pictures_are_decoded_two_at_a_time(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let mut png = std::io::Cursor::new(vec![]);
    image::RgbImage::new(64, 40)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    wb.update(cx, |t, cx| {
        for i in 0..5 {
            let name = format!("{i}.png");
            let a = crate::chat::attach::image_input(&name, "image/png", png.get_ref()).unwrap();
            t.live_mut().unwrap().model.attach(a);
        }
        t.sync_chips(cx);
        let making = t.thumbs.iter().filter(|t| t.making.is_some()).count();
        assert_eq!((t.thumbs.len(), making), (5, crate::chat::thumbs::AT_ONCE));
    });
    let marks: Vec<_> = chips(&wb, cx).into_iter().map(|c| c.mark).collect();
    let made = |m: &ChipMark| matches!(m, ChipMark::Picture(Some(_)));
    assert!(marks.len() == 5 && marks.iter().all(made), "{marks:?}");
}

#[gpui::test]
fn picked_files_show_as_chips_that_can_be_removed_and_ride_the_send(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    sent(&wb, cx);
    let dir = std::env::temp_dir().join(format!("clerse-chip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
    std::fs::write(&a, "one").unwrap();
    std::fs::write(&b, "two").unwrap();
    wb.update_in(cx, |t, w, cx| t.attach_paths(&[a, b], false, w, cx));
    cx.run_until_parked();
    cx.simulate_resize(gpui::size(px(1601.), px(1000.)));
    assert!(cx.debug_bounds("composer-chip-x-1").is_some(), "two chips");
    click_on(cx, "composer-chip-x-0");
    cx.run_until_parked();
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    assert_eq!(chip_names(&wb, cx), ["b.txt"], "one left");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("look");
    click_on(cx, "composer-send");
    let calls = sent(&wb, cx);
    let [Call::TurnSend { attachments, .. }] = &calls[..] else {
        panic!("{calls:?}")
    };
    assert_eq!(
        attachments
            .iter()
            .map(|a| (a.name.as_str(), a.data.as_str()))
            .collect::<Vec<_>>(),
        [("b.txt", "two")]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn the_attach_menu_arms_a_side_question_that_goes_out_as_aside_ask(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    sent(&wb, cx);
    click_on(cx, "composer-attach");
    click_on(cx, "popover-row-3");
    cx.simulate_input("why?");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        sent(&wb, cx),
        vec![
            Call::MessageInbox { node_id: 1 },
            Call::AsideAsk {
                node_id: 2,
                prompt: "why?".into(),
                view_id: None,
                formula: None,
            }
        ]
    );
}

#[gpui::test]
fn the_plus_menu_has_four_rows_new_note_is_linked_and_btw_opens_the_panel(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    sent(&wb, cx);
    click_on(cx, "composer-attach");
    for row in [
        "popover-row-0",
        "popover-row-1",
        "popover-row-2",
        "popover-row-3",
        "popover-row-4",
    ] {
        assert!(cx.debug_bounds(row).is_some(), "{row}");
    }
    assert!(cx.debug_bounds("popover-row-5").is_none());
    click_on(cx, "popover-row-2");
    let calls = sent(&wb, cx);
    let [
        Call::MessageInbox { node_id: 1 },
        Call::ViewCreate {
            node_id: Some(2),
            linked_id: Some(1),
            item,
            ..
        },
    ] = &calls[..]
    else {
        panic!("{calls:?}")
    };
    assert_eq!(item.kind, clerse_protocol::ViewKind::Note);
    assert_eq!(
        wb.read_with(cx, |t, _| t.controls.open),
        None,
        "picking closes it"
    );
    assert!(wb.read_with(cx, |t, _| t.btw.panel.is_none()));
    click_on(cx, "composer-attach");
    click_on(cx, "popover-row-3");
    assert!(wb.read_with(cx, |t, _| t.btw.panel.as_ref().is_some_and(|p| p.win == 1)));
}

#[gpui::test]
fn copied_files_are_pasted_as_chips(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    std::fs::create_dir(path("src")).unwrap();
    std::fs::write(path("a.txt"), "one").unwrap();
    std::fs::write(path("b c.txt"), "two").unwrap();
    let copied = ["src", "a.txt", "gone.txt", "b c.txt"].map(path);
    let files = gpui::ExternalPaths(copied.to_vec().into());
    cx.write_to_clipboard(gpui::ClipboardEntry::ExternalPaths(files).into());
    cx.simulate_keystrokes("enter ctrl-v");
    cx.run_until_parked();
    assert_eq!(chip_names(&wb, cx), ["a.txt", "b c.txt"]);
    let status = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(status, "gone.txt: file not found (and 1 more not attached)");
}

#[gpui::test]
fn an_attached_file_twice_is_one_chip_and_add_an_image_takes_only_images(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let dir = std::env::temp_dir().join(format!("clerse-dedupe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b, png) = (dir.join("a.txt"), dir.join("b.txt"), dir.join("p.png"));
    std::fs::write(&a, "one").unwrap();
    std::fs::write(&b, "two").unwrap();
    std::fs::write(&png, [0x89, b'P', b'N', b'G']).unwrap();
    wb.update_in(cx, |t, w, cx| {
        t.attach_paths(std::slice::from_ref(&a), false, w, cx);
    });
    wb.update_in(cx, |t, w, cx| {
        t.attach_paths(std::slice::from_ref(&a), false, w, cx);
    });
    assert_eq!(chip_names(&wb, cx), ["a.txt"], "no second chip");
    wb.update_in(cx, |t, w, cx| t.attach_paths(&[png, b], true, w, cx));
    assert_eq!(
        chip_names(&wb, cx),
        ["a.txt", "p.png"],
        "the text file was refused"
    );
    let told = super::refused::told(&wb, cx);
    assert_eq!(told.as_deref(), Some("b.txt is not an image"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn the_send_button_is_a_stop_square_while_a_turn_runs(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("composer-stop").is_none());
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::AssistantDelta {
            node_id: 2,
            text: "wor".into(),
            offset: None,
        })),
    );
    draw(cx);
    sent(&wb, cx);
    click_on(cx, "composer-stop");
    assert_eq!(sent(&wb, cx), vec![Call::TurnCancel { node_id: Some(2) }]);
}

#[gpui::test]
fn a_turn_end_redraws_its_window_without_input(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.run_until_parked();
    let ev = |e| Incoming::msg(ServerMsg::event(e));
    incoming(
        &wb,
        cx,
        ev(Event::AssistantDelta {
            node_id: 2,
            text: "wor".into(),
            offset: None,
        }),
    );
    assert!(cx.debug_bounds("composer-stop").is_some());
    incoming(
        &wb,
        cx,
        ev(Event::Result {
            node_id: 2,
            text: "ok".into(),
            cost_usd: None,
            usage: json!(null),
            is_error: false,
            reason: None,
        }),
    );
    // gpui's `debug_bounds` keeps what earlier frames drew, so look for the new button.
    assert!(cx.debug_bounds("composer-send").is_some());
}

#[gpui::test]
fn enter_focuses_the_composer_and_its_text_reaches_submit(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    sent(&wb, cx);
    cx.simulate_keystrokes("enter");
    let input = wb.read_with(cx, |t, _| t.input.clone());
    assert!(cx.update(|w, cx| input.read(cx).focus.is_focused(w)));
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.mode),
        Mode::Insert
    );
    cx.simulate_input("hello");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnSend {
            node_id: 2,
            prompt: "hello".into(),
            options: Default::default(),
            attachments: vec![],
            goes_on: true,
        }]
    );
    assert_eq!(input.read_with(cx, |i, _| i.text().to_string()), "");
    let call = Call::TurnSend {
        node_id: 2,
        prompt: "hello".into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    };
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(
                &call,
                Err(clerse_protocol::RpcError::new(
                    clerse_protocol::ErrorCode::Busy,
                    "a turn is running",
                )),
            );
        });
    });
    assert_eq!(input.read_with(cx, |i, _| i.text().to_string()), "hello");
    cx.simulate_keystrokes("escape");
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.mode),
        Mode::Normal
    );
    assert!(!cx.update(|w, cx| input.read(cx).focus.is_focused(w)));
}

#[gpui::test]
fn up_and_down_in_the_composer_step_through_sent_messages(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let input = wb.read_with(cx, |t, _| t.input.clone());
    let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.text().to_string());
    cx.simulate_keystrokes("enter");
    cx.simulate_input("draft");
    cx.simulate_keystrokes("up");
    assert_eq!(text(cx), "draft");
    cx.simulate_keystrokes("end backspace backspace backspace backspace backspace");
    for p in ["one", "two", "two"] {
        cx.simulate_input(p);
        cx.simulate_keystrokes("enter enter");
    }
    assert_eq!(sent(&wb, cx).len(), 3);
    let camera = wb.read_with(cx, |t, _| t.camera);
    cx.simulate_input("half");
    let mut seen = vec![];
    for k in ["up", "up", "up", "down", "down", "down"] {
        cx.simulate_keystrokes(k);
        seen.push(text(cx));
    }
    assert_eq!(seen, ["two", "one", "one", "two", "half", "half"]);
    assert_eq!(
        wb.read_with(cx, |t, _| t.camera),
        camera,
        "the arrows did not pan the canvas"
    );
    cx.simulate_keystrokes("backspace backspace backspace backspace up up enter");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnSend {
            node_id: 2,
            prompt: "one".into(),
            options: Default::default(),
            attachments: vec![],
            goes_on: true,
        }]
    );
    cx.simulate_keystrokes("enter enter");
    assert!(sent(&wb, cx).is_empty(), "an empty prompt is refused");
    cx.simulate_keystrokes("up");
    assert_eq!(text(cx), "one");
}

#[gpui::test]
fn up_goes_back_past_the_first_message_sent_since_the_start(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let said = |id, parent, text: &str| {
        let mut n = node(id, Some(parent), Role::User);
        n.content.text = text.into();
        n
    };
    let mut branch = clerse_model::test_support::heads_branch(said(5, 2, "in a branch"));
    branch.content.branch_of = Some(1);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for node in [
            said(3, 2, "written before"),
            node(4, Some(3), Role::Assistant),
            branch,
        ] {
            l.model.apply(Event::NodeCreated { node });
        }
        l.model.select(Some(4));
        l.dirty = true;
    });
    draw(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("sent now");
    cx.simulate_keystrokes("enter enter");
    let mut seen = vec![];
    for _ in 0..3 {
        cx.simulate_keystrokes("up");
        seen.push(box_text(&wb, cx));
    }
    assert_eq!(seen, ["sent now", "in a branch", "written before"]);
}

#[gpui::test]
fn shift_enter_adds_a_row_up_walks_it_before_history_and_enter_sends_both(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let input = wb.read_with(cx, |t, _| t.input.clone());
    let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.text().to_string());
    let turn = |prompt: &str| Call::TurnSend {
        node_id: 2,
        prompt: prompt.into(),
        options: Default::default(),
        attachments: vec![],
        goes_on: true,
    };
    cx.simulate_keystrokes("enter");
    cx.simulate_input("one");
    cx.simulate_keystrokes("enter enter");
    assert_eq!(sent(&wb, cx), vec![turn("one")]);
    cx.simulate_input("x");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("y");
    assert_eq!(text(cx), "x\ny");
    cx.simulate_keystrokes("up");
    assert_eq!(text(cx), "x\ny", "from row 2 Up only moves the caret");
    cx.simulate_keystrokes("up");
    assert_eq!(
        text(cx),
        "one",
        "from row 1 it recalls the last sent message"
    );
    cx.simulate_keystrokes("down");
    assert_eq!(text(cx), "x\ny", "Down brings the draft back, both rows");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![turn("x\ny")]);
}

#[gpui::test]
fn each_chat_steps_through_its_own_sent_messages(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
            l.model.apply(Event::NodeCreated { node: n });
        }
        l.model.select(Some(2));
        l.dirty = true;
    });
    draw(cx);
    let input = wb.read_with(cx, |t, _| t.input.clone());
    let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.text().to_string());
    cx.simulate_keystrokes("enter");
    cx.simulate_input("first chat");
    cx.simulate_keystrokes("enter enter");
    assert_eq!(sent(&wb, cx).len(), 1);
    cx.simulate_keystrokes("escape ]");
    draw(cx);
    assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(3));
    cx.simulate_keystrokes("enter up");
    assert_eq!(text(cx), "");
    cx.simulate_keystrokes("escape [");
    draw(cx);
    cx.simulate_keystrokes("enter up");
    assert_eq!(text(cx), "first chat");
}

#[gpui::test]
fn the_head_pill_shows_the_stored_mode_and_a_click_asks_for_the_next(cx: &mut TestAppContext) {
    use clerse_protocol::{ChatMode, PermissionMode as P};
    let (wb, cx) = open_live(cx);
    let win = wb.read_with(cx, |t, _| t.scene.selected.expect("a chat is selected"));
    let head = win as clerse_protocol::NodeId;
    let tip = 2;
    assert!(sent_all(&wb, cx).contains(&Call::ChatGetMode { node_id: tip }));
    let mode_of = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let mode = t.scene.windows.iter().find(|w| w.id == win).unwrap().mode;
            mode.map(|(mode, _)| mode)
        })
    };
    assert_eq!(mode_of(&wb, cx), Some(P::Auto));
    assert_eq!(win, 1);
    let b = cx
        .debug_bounds("win-mode-frame-1")
        .expect("the pill is in the head");
    click(cx, b.center());
    assert_eq!(
        sent(&wb, cx),
        vec![Call::ChatSetMode {
            node_id: tip,
            mode: P::Bypass,
            account_id: Some(1),
        }]
    );
    assert_eq!(mode_of(&wb, cx), Some(P::Auto), "no optimistic state");
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::ChatModeUpdated {
            node_id: head,
            mode: P::Bypass,
            bypass_cli: None,
        })),
    );
    assert_eq!(mode_of(&wb, cx), Some(P::Bypass));
    click(cx, b.center());
    let set = Call::ChatSetMode {
        node_id: tip,
        mode: P::Auto,
        account_id: None,
    };
    assert_eq!(sent(&wb, cx), vec![set.clone()]);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(
                &set,
                Ok(serde_json::json!(ChatMode {
                    node_id: head,
                    mode: P::Auto,
                    bypass_cli: None
                })),
            );
            l.dirty = true;
        });
    });
    cx.run_until_parked();
    assert_eq!(mode_of(&wb, cx), Some(P::Auto));
}

#[gpui::test]
fn the_send_button_runs_a_typed_slash_command_as_enter_does(cx: &mut TestAppContext) {
    use clerse_theme::components::ComposerHit;
    let (wb, cx) = open_live(cx);
    let click_send = |text: &str, cx: &mut VisualTestContext| {
        sent(&wb, cx);
        wb.update_in(cx, |t, w, cx| {
            t.input.update(cx, |i, _| i.fill(text.into()));
            t.composer_hit(ComposerHit::Send, w, cx);
        });
        cx.run_until_parked();
        sent(&wb, cx)
    };
    assert_eq!(
        click_send("/clear", cx),
        vec![Call::ChatClear { node_id: 2 }]
    );
    assert_eq!(click_send("/model", cx), vec![], "/model opens the picker");
    assert_eq!(
        wb.read_with(cx, |t, _| t.controls.open.map(|(m, _)| m)),
        Some(Menu::Model)
    );
    wb.update_in(cx, |t, w, cx| {
        t.ui_action(crate::app::ui_state::UiAction::Close, w, cx);
    });
    assert_eq!(
        click_send("/vim", cx),
        vec![],
        "/vim is terminal-only: explained, not sent"
    );
    assert!(matches!(
        &click_send("hello", cx)[..],
        [Call::TurnSend { .. }]
    ));
}

pub(super) fn open_empty(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
    cx.update(crate::app::bind_keys);
    let mut m = Model::new("/w");
    m.on_connected();
    let p = Project {
        id: 1,
        path: "/w".into(),
        name: "w".into(),
        created_at: 0,
        ..Default::default()
    };
    m.on_response(&Call::ProjectList {}, Ok(json!([p])));
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
    m.on_response(
        &Call::CanvasGet { project_id: 1 },
        Ok(json!(clerse_protocol::CanvasLayout::default())),
    );
    let (wb, vcx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    vcx.run_until_parked();
    assert_eq!(
        wb.read_with(vcx, |t, _| t.composer_win),
        Some(crate::derive::EMPTY_WIN)
    );
    (wb, vcx)
}

#[gpui::test]
fn a_draft_stays_in_the_workspace_it_was_typed_in(cx: &mut TestAppContext) {
    let (wb, cx) = open_empty(cx);
    let empty = crate::derive::EMPTY_WIN;
    let file = clerse_protocol::AttachmentInput {
        kind: clerse_protocol::AttachmentKind::File,
        name: "a.txt".into(),
        media_type: None,
        data: "x".into(),
        upload: None,
    };
    let picked = clerse_protocol::TurnOptions {
        account_id: Some(2),
        ..Default::default()
    };
    let write = |text: &str, cx: &mut VisualTestContext| {
        wb.update(cx, |t, cx| t.input.update(cx, |i, _| i.fill(text.into())));
        draw(cx);
    };
    let there = |cx: &mut VisualTestContext| {
        let text = box_text(&wb, cx);
        wb.read_with(cx, |t, _| {
            let files = t.live_ref().unwrap().model.attachments.len();
            let options = t.controls.options(t.composer_win.unwrap());
            (text, files, options)
        })
    };
    let nothing = (String::new(), 0, Default::default());
    let chat = |id, project_id| {
        let mut nodes = [
            node(id, None, Role::User),
            node(id + 1, Some(id), Role::Assistant),
        ];
        nodes.iter_mut().for_each(|n| n.project_id = project_id);
        nodes
    };
    write("for one", cx);
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.attachments.push(file);
        t.controls.seed(empty, picked.clone());
    });
    open_workspace(&wb, cx, 2, &chat(20, 2));
    assert_eq!(there(cx), nothing, "a workspace with a chat");
    write("for two", cx);
    open_workspace(&wb, cx, 3, &[]);
    assert_eq!(there(cx), nothing, "another empty one");
    write("for three", cx);
    open_workspace(&wb, cx, 1, &[]);
    assert_eq!(there(cx), ("for one".into(), 1, picked));
    open_workspace(&wb, cx, 2, &chat(20, 2));
    assert_eq!(there(cx).0, "for two");
    open_workspace(&wb, cx, 3, &chat(30, 3));
    assert_eq!(there(cx).0, "for three");
}

#[gpui::test]
fn a_draft_is_there_beside_what_was_typed_while_its_workspace_loaded(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let write = |text: &str, cx: &mut VisualTestContext| {
        wb.update(cx, |t, cx| t.input.update(cx, |i, _| i.fill(text.into())));
    };
    write("first half", cx);
    open_workspace(&wb, cx, 2, &[]);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| drop(l.model.open_project(1)));
    });
    draw(cx);
    write("second half", cx);
    let nodes = [node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let list = Call::NodeList { project_id: 1 };
            drop(l.model.on_response(&list, Ok(json!(nodes))));
        });
    });
    draw(cx);
    assert_eq!(box_text(&wb, cx), "first half\n\nsecond half");
}

#[gpui::test]
fn clear_on_an_empty_projects_new_chat_says_to_send_first(cx: &mut TestAppContext) {
    let (wb, vcx) = open_empty(cx);
    sent(&wb, vcx);
    let said = |vcx: &mut VisualTestContext| {
        let m = wb.read_with(vcx, |t, _| t.slash.message());
        assert_eq!(m.as_deref(), Some(crate::chat::slash::SEND_FIRST));
    };
    let text = |vcx: &mut VisualTestContext| {
        wb.read_with(vcx, |t, cx| t.input.read(cx).text().to_string())
    };
    vcx.update(|w, _| w.activate_window());
    vcx.simulate_keystrokes("enter");
    vcx.simulate_input("/clear");
    vcx.simulate_keystrokes("enter");
    let calls = sent(&wb, vcx);
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, Call::ChatClear { .. } | Call::TurnSend { .. })),
        "{calls:?}"
    );
    said(vcx);
    assert_eq!(text(vcx), "/clear", "explained, not run: the text stays");
}

fn ask_commands(account: i64) -> Call {
    Call::ChatCommands {
        node_id: 1,
        account_id: Some(account),
    }
}

#[gpui::test]
fn the_slash_list_is_the_picked_accounts(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    let accounts = vec![
        crate::fixtures::account(1, "Claude"),
        crate::fixtures::account(2, "Claude 2"),
    ];
    let known = Event::AccountsUpdated { accounts };
    incoming(&wb, cx, Incoming::msg(ServerMsg::event(known)));
    for (account_id, name) in [(1, "mine"), (2, "work")] {
        let commands = serde_json::from_value(json!([{ "name": name }])).unwrap();
        let of = Event::ChatCommandsUpdated {
            node_id: 1,
            account_id,
            commands,
        };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(of)));
    }
    let listed = |cx: &mut VisualTestContext| -> Vec<String> {
        wb.read_with(cx, |t, cx| {
            let w = t.windows.get(&1).expect("the chat's window").read(cx);
            let s = w.composer_ui.as_ref().and_then(|c| c.suggest.clone());
            let Some(SuggestBody::Rows { rows, .. }) = s.map(|s| s.body) else {
                panic!("no list");
            };
            let own = |l: &str| l == "/mine" || l == "/work";
            let labels = rows.iter().map(|r| r.label.to_string());
            labels.filter(|l| own(l)).collect()
        })
    };
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/");
    assert_eq!(listed(cx), ["/mine"]);
    cx.simulate_keystrokes("backspace ctrl-m");
    click_on(cx, "picker-account-1");
    click_on(cx, "picker-model-0");
    cx.simulate_input("/");
    assert_eq!(listed(cx), ["/work"]);
}

#[gpui::test]
fn the_slash_list_owns_the_composer_keys_runs_model_and_sends_unknown_commands_as_typed(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    sent(&wb, cx);
    let input = wb.read_with(cx, |t, _| t.input.clone());
    let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.text().to_string());
    let lit = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            let w = t.windows.get(&1).expect("the chat's window").read(cx);
            let s = w.composer_ui.as_ref().and_then(|c| c.suggest.clone());
            match s.map(|s| s.body) {
                Some(SuggestBody::Rows { rows, cursor, .. }) => {
                    let r = &rows[cursor?];
                    Some((r.label.to_string(), r.matched.clone(), rows.len()))
                }
                Some(SuggestBody::Message(m)) => Some((m.to_string(), 0..0, 0)),
                None => None,
            }
        })
    };
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/");
    let (first, _, all) = lit(cx).expect("the list opens on /");
    assert_eq!(first, "/clear");
    assert_eq!(sent(&wb, cx), vec![ask_commands(1)]);
    cx.simulate_input("mod");
    assert_eq!(lit(cx), Some(("/model".into(), 1..4, 1)));
    assert!(all > 1);
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![]);
    let open = |t: &Workbench| t.controls.open.map(|(m, _)| m);
    assert_eq!(wb.read_with(cx, |t, _| open(t)), Some(Menu::Model));
    wb.update_in(cx, |t, w, cx| {
        t.ui_action(crate::app::ui_state::UiAction::Close, w, cx);
    });
    cx.simulate_keystrokes("enter");
    assert_eq!((text(cx), lit(cx)), (String::new(), None));
    cx.simulate_input("/comp");
    cx.simulate_keystrokes("tab");
    assert_eq!((text(cx), lit(cx)), ("/compact ".into(), None));
    cx.simulate_keystrokes("backspace backspace");
    assert!(lit(cx).is_some());
    cx.simulate_keystrokes("escape");
    assert_eq!(lit(cx), None);
    assert!(cx.update(|w, cx| input.read(cx).focus.is_focused(w)));
    cx.simulate_keystrokes("backspace backspace backspace backspace backspace backspace backspace");
    assert_eq!(text(cx), "");
    cx.simulate_input("/foo");
    assert_eq!(lit(cx), None, "nothing matches: no list");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::TurnSend {
            node_id: 2,
            prompt: "/foo".into(),
            options: Default::default(),
            attachments: vec![],
            goes_on: true,
        }]
    );
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/vim");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![]);
    assert_eq!(text(cx), "/vim");
    let msg = "/vim is not supported in Clerse (it only works in the terminal)";
    assert_eq!(lit(cx), Some((msg.into(), 0..0, 0)));
    // gpui tells of the lost focus when the next frame draws.
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(lit(cx), None);
}

#[gpui::test]
fn mode_and_clear_follow_the_head_the_daemons_answer_names(cx: &mut TestAppContext) {
    use clerse_protocol::{ChatCleared, ChatMode, PermissionMode as P};
    cx.update(crate::app::bind_keys);
    let mut m = live_model();
    let nodes = vec![
        node(1, None, Role::User),
        node(2, Some(1), Role::Assistant),
        node(3, Some(2), Role::User),
        node(4, Some(3), Role::Assistant),
    ];
    m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
    let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
    cx.run_until_parked();
    cx.update(|w, _| w.activate_window());
    let answer = |call: Call, value: serde_json::Value, cx: &mut VisualTestContext| {
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.on_response(&call, Ok(value));
                l.dirty = true;
            });
        });
        cx.run_until_parked();
    };
    let mode_of = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let mode = t.scene.windows.iter().find(|w| w.id == 1).unwrap().mode;
            mode.map(|(mode, _)| mode)
        })
    };
    assert!(sent_all(&wb, cx).contains(&Call::ChatGetMode { node_id: 4 }));
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::ChatModeUpdated {
            node_id: 1,
            mode: P::Bypass,
            bypass_cli: None,
        })),
    );
    assert_eq!(mode_of(cx), Some(P::Bypass));
    answer(
        Call::ChatGetMode { node_id: 4 },
        json!(ChatMode {
            node_id: 3,
            mode: P::Auto,
            bypass_cli: None
        }),
        cx,
    );
    assert_eq!(
        mode_of(cx),
        Some(P::Auto),
        "the daemon's window, not the root's"
    );
    click_on(cx, "win-mode-frame-1");
    assert_eq!(
        sent(&wb, cx),
        vec![Call::ChatSetMode {
            node_id: 4,
            mode: P::Bypass,
            account_id: Some(1),
        }]
    );
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/clear");
    cx.simulate_keystrokes("enter");
    assert!(sent(&wb, cx).contains(&Call::ChatClear { node_id: 4 }));
    answer(
        Call::ChatClear { node_id: 4 },
        json!(ChatCleared {
            node_id: 3,
            session_epoch: 1
        }),
        cx,
    );
    let cleared_empty = wb.read_with(cx, |t, _| {
        let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
        let Body::Thread { items, .. } = &w.body else {
            panic!("a thread")
        };
        items.is_empty()
    });
    assert!(
        cleared_empty,
        "post-clear state reads the answered head's epoch (M72)"
    );
    let before = mode_of(cx);
    assert_ne!(before, Some(P::Bypass));
    for n in [
        node(5, Some(4), Role::User),
        node(6, Some(5), Role::Assistant),
    ] {
        incoming(
            &wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::NodeCreated { node: n })),
        );
    }
    assert!(sent_all(&wb, cx).contains(&Call::ChatGetMode { node_id: 6 }));
    assert_eq!(
        mode_of(cx),
        before,
        "the answered head's mode, not the root's"
    );
}

#[gpui::test]
fn slash_clear_asks_the_daemon_and_the_divider_waits_for_its_event(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    sent(&wb, cx);
    let is_empty = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
            let Body::Thread { items, .. } = &w.body else {
                panic!("a thread")
            };
            items.is_empty()
        })
    };
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/clear");
    cx.simulate_keystrokes("enter");
    let clear = Call::ChatClear { node_id: 2 };
    assert_eq!(sent(&wb, cx), vec![ask_commands(1), clear]);
    assert!(!is_empty(&wb, cx));
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::ChatCleared {
            node_id: 1,
            session_epoch: 1,
        })),
    );
    assert!(is_empty(&wb, cx));
    assert_eq!(
        wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone()),
        "chat cleared: your next message starts a fresh session"
    );
}

#[gpui::test]
fn a_busy_refusal_of_slash_clear_says_why_and_changes_nothing(cx: &mut TestAppContext) {
    use clerse_protocol::{ErrorCode, RpcError};
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    sent(&wb, cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/clear");
    cx.simulate_keystrokes("enter");
    let clear = Call::ChatClear { node_id: 2 };
    assert_eq!(sent(&wb, cx), vec![ask_commands(1), clear.clone()]);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model
                .on_response(&clear, Err(RpcError::new(ErrorCode::Busy, "busy")));
            l.dirty = true;
        });
    });
    cx.run_until_parked();
    wb.read_with(cx, |t, cx| {
        let w = t.windows.get(&1).expect("the chat's window").read(cx);
        let shown = w.composer_ui.as_ref().and_then(|c| c.suggest.clone());
        let Some(SuggestBody::Message(m)) = shown.map(|s| s.body) else {
            panic!("the list box says why")
        };
        assert_eq!(m.as_ref(), "a turn is running: stop it first, then /clear");
    });
}

#[gpui::test]
fn a_busy_refusal_of_slash_clear_goes_when_the_turn_ends(cx: &mut TestAppContext) {
    use clerse_protocol::{ErrorCode, NodeStatus, RpcError};
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    let turn_is = |cx: &mut VisualTestContext, status| {
        let mut node = node(2, Some(1), Role::Assistant);
        node.status = status;
        let e = Event::NodeUpdated { node };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(e)));
        draw(cx);
    };
    let says = |cx: &mut VisualTestContext| {
        let view = wb.read_with(cx, |t, _| t.slash.view());
        view.map(|v| match v.body {
            SuggestBody::Message(m) => m.to_string(),
            SuggestBody::Rows { .. } => "rows".into(),
        })
    };
    turn_is(cx, NodeStatus::Streaming);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/clear");
    cx.simulate_keystrokes("enter");
    let clear = Call::ChatClear { node_id: 2 };
    assert!(sent(&wb, cx).contains(&clear));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let busy = RpcError::new(ErrorCode::Busy, "busy");
            l.model.on_response(&clear, Err(busy));
        });
    });
    draw(cx);
    assert_eq!(says(cx).as_deref(), Some(crate::chat::slash::CLEAR_BUSY));
    turn_is(cx, NodeStatus::Done);
    assert_eq!(says(cx), None);
    assert_eq!(box_text(&wb, cx), "/clear");
    assert!(
        !sent(&wb, cx).contains(&clear),
        "nothing is cleared by itself"
    );
    cx.simulate_keystrokes("enter");
    assert!(sent(&wb, cx).contains(&clear));
}

#[gpui::test]
fn a_refused_clear_stays_in_the_box_of_its_chat(cx: &mut TestAppContext) {
    use clerse_protocol::{ErrorCode, RpcError};
    for elsewhere in [false, true] {
        let (wb, cx) = open_live(cx);
        cx.update(|w, _| w.activate_window());
        for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
            let e = Event::NodeCreated { node: n };
            incoming(&wb, cx, Incoming::msg(ServerMsg::event(e)));
        }
        let go_to = |cx: &mut VisualTestContext, reply| {
            wb.update(cx, |t, cx| {
                let l = t.live_mut().unwrap();
                l.model.select(Some(reply));
                l.dirty = true;
                cx.notify();
            });
            draw(cx);
        };
        go_to(cx, 2);
        cx.simulate_keystrokes("enter");
        cx.simulate_input("/cl");
        cx.simulate_keystrokes("enter");
        if elsewhere {
            go_to(cx, 4);
        }
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let busy = RpcError::new(ErrorCode::Busy, "busy");
                l.model
                    .on_response(&Call::ChatClear { node_id: 2 }, Err(busy));
                l.dirty = true;
            });
        });
        draw(cx);
        let said = wb.read_with(cx, |t, _| t.slash.message());
        if elsewhere {
            assert_eq!((box_text(&wb, cx).as_str(), said), ("", None));
            go_to(cx, 2);
        } else {
            assert_eq!(said.as_deref(), Some(crate::chat::slash::CLEAR_BUSY));
        }
        assert_eq!(box_text(&wb, cx), "/clear");
    }
}

#[gpui::test]
fn a_clear_that_failed_is_not_put_before_words_typed_since(cx: &mut TestAppContext) {
    use crate::state::Model;
    use clerse_protocol::{ErrorCode, RpcError};
    type Fail<'a> = (&'a str, &'a dyn Fn(&mut Model));
    let clear = Call::ChatClear { node_id: 2 };
    let refused = |m: &mut Model| {
        let busy = RpcError::new(ErrorCode::Busy, "busy");
        m.on_response(&clear, Err(busy));
    };
    let lost = |m: &mut Model| m.on_lost(9, &clear);
    let never_written = |m: &mut Model| m.on_never_written(9, &clear);
    let fails: [Fail; 3] = [
        ("refused", &refused),
        ("lost", &lost),
        ("never written", &never_written),
    ];
    for (how, fail) in fails {
        for (typed, elsewhere) in [("", false), ("and then", false), ("and then", true)] {
            let (wb, cx) = open_live(cx);
            cx.update(|w, _| w.activate_window());
            for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
                let e = Event::NodeCreated { node: n };
                incoming(&wb, cx, Incoming::msg(ServerMsg::event(e)));
            }
            super::unsent::select(&wb, cx, 2);
            cx.simulate_keystrokes("enter");
            cx.simulate_input("/clear");
            sent(&wb, cx);
            cx.simulate_keystrokes("enter");
            assert_eq!(sent(&wb, cx), std::slice::from_ref(&clear), "{how}");
            cx.simulate_input(typed);
            if elsewhere {
                super::unsent::select(&wb, cx, 4);
            }
            wb.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    fail(&mut l.model);
                    l.dirty = true;
                });
            });
            draw(cx);
            if elsewhere {
                assert_eq!(box_text(&wb, cx), "", "{how}");
                super::unsent::select(&wb, cx, 2);
            }
            let want = if typed.is_empty() { "/clear" } else { typed };
            assert_eq!(box_text(&wb, cx), want, "{how}, elsewhere: {elsewhere}");
        }
    }
}

#[gpui::test]
fn enter_sends_a_command_typed_in_full_at_once(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    cx.simulate_keystrokes("enter");
    cx.simulate_input("/compact");
    sent(&wb, cx);
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    let [Call::TurnSend { prompt, .. }] = &calls[..] else {
        panic!("one Enter sends it: {calls:?}, {:?}", box_text(&wb, cx))
    };
    assert_eq!(prompt, "/compact");
    assert_eq!(box_text(&wb, cx), "");
}

#[gpui::test]
fn only_the_last_keystrokes_pause_asks_for_files(cx: &mut TestAppContext) {
    use std::time::Duration;
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    sent(&wb, cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("@c");
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.simulate_input("r");
    cx.executor().advance_clock(Duration::from_millis(20));
    cx.simulate_keystrokes("backspace");
    cx.executor().advance_clock(Duration::from_millis(20));
    cx.run_until_parked();
    assert_eq!(sent(&wb, cx), vec![], "typing paused 20 ms, not 80");
    cx.executor().advance_clock(Duration::from_millis(80));
    cx.run_until_parked();
    assert_eq!(
        sent(&wb, cx),
        vec![Call::ProjectFiles {
            project_id: 1,
            node_id: Some(1),
            query: "c".into(),
            limit: Some(50),
        }]
    );
}

#[gpui::test]
fn an_at_word_asks_for_files_after_a_pause_lists_them_in_order_and_a_pick_writes_the_path(
    cx: &mut TestAppContext,
) {
    use std::time::Duration;
    let (wb, cx) = open_live(cx);
    cx.update(|w, _| w.activate_window());
    sent(&wb, cx);
    let input = wb.read_with(cx, |t, _| t.input.clone());
    let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.text().to_string());
    let list = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, cx| {
            let w = t.windows.get(&1).expect("the chat's window").read(cx);
            let s = w.composer_ui.as_ref().and_then(|c| c.suggest.clone());
            s.and_then(|s| match s.body {
                SuggestBody::Rows { rows, cursor, .. } => Some((
                    rows.iter()
                        .map(|r| (r.label.to_string(), r.matched.clone()))
                        .collect::<Vec<_>>(),
                    cursor?,
                )),
                SuggestBody::Message(_) => None,
            })
        })
    };
    let answer = |cx: &mut VisualTestContext, q: &str, files: &[&str]| {
        let ask = Call::ProjectFiles {
            project_id: 1,
            node_id: Some(1),
            query: q.into(),
            limit: Some(50),
        };
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.on_response(&ask, Ok(json!({"files": files})));
                l.dirty = true;
            });
        });
        cx.run_until_parked();
    };
    cx.simulate_keystrokes("enter");
    cx.simulate_input("see @c");
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.simulate_input("r");
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.run_until_parked();
    assert_eq!(sent(&wb, cx), vec![]);
    cx.executor().advance_clock(Duration::from_millis(60));
    cx.run_until_parked();
    let ask = |q: &str| Call::ProjectFiles {
        project_id: 1,
        node_id: Some(1),
        query: q.into(),
        limit: Some(50),
    };
    assert_eq!(
        sent(&wb, cx),
        vec![ask("cr")],
        "once, for the letters typed"
    );
    assert_eq!(list(cx), None);
    answer(cx, "cr", &["src/zcr.rs", "crates/a.rs", "docs/cr.md"]);
    answer(cx, "c", &["old.c"]);
    let (rows, cursor) = list(cx).expect("the files are listed");
    assert_eq!(
        rows,
        [
            ("src/zcr.rs".to_string(), 5..7),
            ("crates/a.rs".to_string(), 0..2),
            ("docs/cr.md".to_string(), 5..7),
        ]
    );
    assert_eq!(cursor, 0);
    cx.simulate_keystrokes("down enter");
    assert_eq!(text(cx), "see @crates/a.rs ");
    assert_eq!(list(cx), None);
    assert_eq!(sent(&wb, cx), vec![]);
    cx.simulate_input("@d");
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(sent(&wb, cx), vec![ask("d")]);
    answer(cx, "d", &["docs/x.md"]);
    assert!(list(cx).is_some());
    cx.simulate_keystrokes("escape");
    assert_eq!((list(cx), text(cx)), (None, "see @crates/a.rs @d".into()));
    assert!(cx.update(|w, cx| input.read(cx).focus.is_focused(w)));
}

#[gpui::test]
fn the_mode_picked_in_an_empty_project_is_its_first_chats(cx: &mut TestAppContext) {
    use clerse_protocol::PermissionMode as P;
    let (wb, cx) = open_empty(cx);
    let first = sent_all(&wb, cx);
    let of_node_0 = |c: &Call| {
        matches!(
            c,
            Call::ChatGetMode { .. } | Call::AgentList { .. } | Call::ShellList { .. }
        )
    };
    assert!(!first.iter().any(of_node_0), "{first:?}");
    let mode = |cx: &mut VisualTestContext| {
        draw(cx);
        wb.read_with(cx, |t, _| t.scene.windows[0].mode.map(|m| m.0))
    };
    assert_eq!(mode(cx), Some(P::Auto));
    click_on(cx, "win-mode-frame-0");
    assert_eq!(mode(cx), Some(P::Bypass));
    assert_eq!(sent(&wb, cx), vec![], "no chat to set it on yet");
    cx.update(|w, _| w.activate_window());
    cx.simulate_keystrokes("enter");
    cx.simulate_input("hi");
    cx.simulate_keystrokes("enter");
    let calls = sent(&wb, cx);
    let [create @ Call::BranchCreate { .. }] = &calls[..] else {
        panic!("{calls:?}");
    };
    let mut made = node(5, None, Role::User);
    made.status = clerse_protocol::NodeStatus::Draft;
    let answer = |cx: &mut VisualTestContext,
                  call: &Call,
                  v: Result<serde_json::Value, clerse_protocol::RpcError>| {
        wb.update_in(cx, |t, w, cx| {
            let mut next = vec![];
            t.with_live(w, cx, |l| {
                next = l.model.on_response(call, v);
                l.dirty = true;
            });
            next
        })
    };
    let next = answer(cx, create, Ok(json!(made)));
    let [set] = &next[..] else {
        panic!("the message waits for the mode: {next:?}");
    };
    assert_eq!(
        *set,
        Call::ChatSetMode {
            node_id: 5,
            mode: P::Bypass,
            account_id: Some(1),
        }
    );
    let mode_and_text = |cx: &mut VisualTestContext| {
        (
            mode(cx),
            wb.read_with(cx, |t, cx| t.input.read(cx).text().to_string()),
        )
    };
    assert_eq!(mode_and_text(cx), (Some(P::Bypass), String::new()));
    let no = clerse_protocol::RpcError::new(clerse_protocol::ErrorCode::Internal, "disk full");
    assert_eq!(answer(cx, set, Err(no)), vec![]);
    assert_eq!(mode_and_text(cx), (Some(P::Bypass), "hi".to_string()));
    sent(&wb, cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&wb, cx), vec![set.clone()], "set again first");
    let done = json!(clerse_protocol::ChatMode {
        node_id: 5,
        mode: P::Bypass,
        bypass_cli: None
    });
    let next = answer(cx, set, Ok(done));
    assert!(
        matches!(&next[..], [Call::TurnSend { node_id: 5, prompt, .. }] if prompt == "hi"),
        "{next:?}"
    );
    assert_eq!(mode_and_text(cx), (Some(P::Bypass), String::new()));
    let first_mode = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.first_mode());
    assert_eq!(first_mode, P::Auto, "only the first chat's");
}

#[gpui::test]
fn an_open_context_panel_keeps_its_numbers_new(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let asked = |cx: &mut VisualTestContext| {
        let mut calls = sent_all(&wb, cx);
        calls.retain(|c| matches!(c, Call::ContextRefresh { .. } | Call::UsageRefresh { .. }));
        calls
    };
    let reply = wb.update_in(cx, |t, w, cx| {
        t._tasks.push(crate::chat::connection::run_ticker(w, cx));
        let mut reply = None;
        t.with_live(w, cx, |l| {
            l.model.connected = true;
            let last = (l.model.nodes.iter()).rfind(|n| n.role == Role::Assistant);
            reply = last.map(|n| n.id);
        });
        reply.expect("a reply")
    });
    cx.run_until_parked();
    let minutes = |cx: &mut VisualTestContext, n: u64| {
        for _ in 0..n * 60 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            cx.run_until_parked();
        }
    };
    cx.update(|w, _| w.activate_window());
    minutes(cx, 6);
    assert!(wb.read_with(cx, |t, _| t.in_front));
    assert_eq!(asked(cx), [], "nothing is on screen");

    let refresh = Call::ContextRefresh { node_id: reply };
    cx.simulate_keystrokes("ctrl-g");
    draw(cx);
    assert_eq!(asked(cx), std::slice::from_ref(&refresh), "as it opens");
    assert!(cx.debug_bounds("ctx-panel").is_some());
    assert!(cx.debug_bounds("ctx-age").is_none(), "no numbers yet");
    let answer = clerse_protocol::ContextUsage {
        node_id: reply,
        captured_at: crate::chat::live::unix_ms() - 2 * 60_000,
        model: "m".into(),
        total_tokens: 20_000,
        max_tokens: 100_000,
        auto_compact_threshold: None,
        categories: None,
    };
    let shut = cx.debug_bounds("ctx-panel").unwrap();
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&refresh, Ok(json!(answer)));
            l.dirty = true;
        });
    });
    draw(cx);
    assert!(
        cx.debug_bounds("ctx-age").is_none(),
        "nothing came after it"
    );
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let mut next = l
                .model
                .nodes
                .iter()
                .find(|n| n.id == reply)
                .unwrap()
                .clone();
            (next.id, next.parent_id) = (reply + 1_000, Some(reply));
            next.role = Role::User;
            l.on_incoming(Incoming::msg(ServerMsg::event(Event::NodeCreated {
                node: next,
            })));
        });
    });
    draw(cx);
    assert!(cx.debug_bounds("ctx-age").is_some());
    assert_eq!(cx.debug_bounds("ctx-panel").unwrap().right(), shut.right());
    let ages = wb.read_with(cx, |t, _| {
        let ages = t.scene.windows.iter().filter_map(|w| match &w.body {
            Body::Thread {
                composer: Composer::Full { context, .. },
                ..
            } => Some(context.age.clone()),
            _ => None,
        });
        ages.filter(|a| !a.is_empty()).collect::<Vec<_>>()
    });
    assert_eq!(ages, ["2 min ago"], "only of the open one");

    minutes(cx, 4);
    assert_eq!(asked(cx), []);
    minutes(cx, 1);
    assert_eq!(
        asked(cx),
        std::slice::from_ref(&refresh),
        "five minutes later"
    );
    cx.deactivate_window();
    minutes(cx, 11);
    assert_eq!(asked(cx), [], "behind other windows");
    cx.update(|w, _| w.activate_window());
    minutes(cx, 1);
    assert_eq!(asked(cx), [refresh]);
    cx.simulate_keystrokes("ctrl-g");
    minutes(cx, 6);
    assert_eq!(asked(cx), [], "shut");
}

#[gpui::test]
fn the_end_of_a_reply_asks_for_its_accounts_limits(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    let end = |node_id| {
        Incoming::msg(ServerMsg::event(Event::Result {
            node_id,
            text: "ok".into(),
            cost_usd: None,
            usage: json!(null),
            is_error: false,
            reason: None,
        }))
    };
    let (reply, account) = wb.update_in(cx, |t, w, cx| {
        let l = t.live_mut().unwrap();
        l.outbox.clear();
        let last = (l.model.nodes.iter()).rfind(|n| n.role == Role::Assistant);
        let (id, account) = last.map(|n| (n.id, n.account_id)).unwrap();
        t.with_live(w, cx, |l| {
            l.on_incoming(end(id));
            l.on_incoming(end(9_999));
        });
        (id, account)
    });
    let calls = sent_all(&wb, cx);
    let asked: Vec<_> = (calls.iter())
        .filter(|c| matches!(c, Call::UsageRefresh { .. }))
        .collect();
    let once = Call::UsageRefresh {
        account_id: Some(account),
    };
    assert_eq!(asked, [&once], "after reply {reply}");
}

#[gpui::test]
fn the_context_after_a_failed_reply_falls_back_to_the_last_whole_one(cx: &mut TestAppContext) {
    use clerse_protocol::NodeStatus;
    let (wb, cx) = open_live(cx);
    let (whole, failed) = wb.update_in(cx, |t, w, cx| {
        let mut ids = (0, 0);
        t.with_live(w, cx, |l| {
            l.model.connected = true;
            let i = (l.model.nodes.iter())
                .rposition(|n| n.role == Role::Assistant)
                .unwrap();
            let mut failed = l.model.nodes[i].clone();
            ids = (failed.id, failed.id + 1_000);
            (failed.id, failed.parent_id) = (ids.1, Some(ids.0));
            failed.status = NodeStatus::Error;
            l.on_incoming(Incoming::msg(ServerMsg::event(Event::NodeCreated {
                node: failed,
            })));
        });
        ids
    });
    draw(cx);
    sent_all(&wb, cx);
    cx.simulate_keystrokes("ctrl-g");
    draw(cx);
    let mut calls = sent_all(&wb, cx);
    calls.retain(|c| matches!(c, Call::ContextRefresh { .. } | Call::ContextUsage { .. }));
    let own = Call::ContextRefresh { node_id: failed };
    assert_eq!(calls, [own, Call::ContextUsage { node_id: whole }]);
}

#[gpui::test]
fn the_context_meter_shows_the_share_and_what_a_branch_began_with(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(2300.), px(1000.)));
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let mut head = node(3, Some(2), Role::User);
        head.content.branch_head = true;
        l.model.nodes.push(head);
        l.dirty = true;
    });
    let meters = |cx: &mut VisualTestContext| {
        wb.read_with(cx, |t, _| {
            let meter = |w: &Win| match &w.body {
                Body::Thread {
                    composer:
                        Composer::Full {
                            context_tokens,
                            context_fill,
                            context_base,
                            ..
                        },
                    ..
                } => Some((context_tokens.clone(), *context_fill, *context_base)),
                _ => None,
            };
            (t.scene.windows.iter())
                .filter_map(meter)
                .collect::<Vec<_>>()
        })
    };
    draw(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    draw(cx);
    let unknown = (String::new(), 0., None);
    assert_eq!(meters(cx), [unknown.clone(), unknown]);
    let lit = |cx: &mut VisualTestContext| {
        let fill = drawn_in(cx, "composer-context", " quad ", clerse_theme::tokens::TEXT);
        fill.first().map(|[_, _, w, _]| *w)
    };
    assert_eq!(lit(cx), None, "nothing is known");
    let usage = |total_tokens| clerse_protocol::ContextUsage {
        node_id: 2,
        captured_at: 0,
        model: "m".into(),
        total_tokens,
        max_tokens: 1_000_000,
        auto_compact_threshold: None,
        categories: None,
    };
    let told = |cx: &mut VisualTestContext, total: u64| {
        wb.update(cx, |t, cx| {
            let l = t.live_mut().unwrap();
            l.model.context.insert(2, usage(total));
            l.dirty = true;
            cx.notify();
        });
        draw(cx);
    };
    told(cx, 500_000);
    let half = |base| ("500k".to_string(), 0.5, base);
    assert_eq!(meters(cx), [half(None), half(Some(0.5))]);
    if !clerse_theme::motion::disabled() {
        let start = lit(cx).unwrap();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        draw(cx);
        assert!(start < lit(cx).unwrap(), "it glides");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        draw(cx);
    }
    let full = lit(cx).unwrap();
    told(cx, 250_000);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    draw(cx);
    let quarter = lit(cx).unwrap();
    assert!((full - 2. * quarter).abs() < 0.1, "{full} {quarter}");
}

fn told_context(
    wb: &gpui::Entity<Workbench>,
    cx: &mut VisualTestContext,
    total_tokens: u64,
    auto_compact_threshold: Option<u64>,
) {
    told_usage(wb, cx, usage_of(total_tokens, auto_compact_threshold));
}

pub(super) fn usage_of(
    total_tokens: u64,
    auto_compact_threshold: Option<u64>,
) -> clerse_protocol::ContextUsage {
    clerse_protocol::ContextUsage {
        node_id: 2,
        captured_at: 0,
        model: "claude-haiku-5-5".into(),
        total_tokens,
        max_tokens: 1_000_000,
        auto_compact_threshold,
        categories: None,
    }
}

pub(super) fn categories_of(total_tokens: u64) -> Vec<clerse_protocol::ContextCategory> {
    use clerse_protocol::ContextKind::{Buffer, Deferred, Free, Used};
    [
        ("system_prompt", "System prompt", 3_500, Used),
        ("system_tools", "System tools", 8_300, Used),
        ("skills", "Skills", 2_500, Used),
        ("messages", "Messages", total_tokens - 14_300, Used),
        (
            "system_tools_deferred",
            "System tools (deferred)",
            15_800,
            Deferred,
        ),
        ("autocompact_buffer", "Autocompact buffer", 33_000, Buffer),
        ("free_space", "Free space", 967_000 - total_tokens, Free),
    ]
    .map(
        |(id, name, tokens, kind)| clerse_protocol::ContextCategory {
            id: Some(id.into()),
            name: name.into(),
            tokens,
            kind,
            items: vec![],
        },
    )
    .into()
}

pub(super) fn told_usage(
    wb: &gpui::Entity<Workbench>,
    cx: &mut VisualTestContext,
    usage: clerse_protocol::ContextUsage,
) {
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.context.insert(2, usage);
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    draw(cx);
}

pub(super) fn drawn_in(
    cx: &mut VisualTestContext,
    sel: &'static str,
    kind: &str,
    ink: u32,
) -> Vec<[f32; 4]> {
    let scale = cx.update(|w, _| w.scale_factor());
    let within = cx.debug_bounds(sel).unwrap_or_else(|| panic!("{sel}"));
    let within = within.map(|v| f32::from(v) * scale);
    let ink = format!("{:?}", clerse_theme::tokens::color(ink));
    let ink = ink.split(" a:").next().unwrap();
    let scene = cx.scene();
    (scene.iter().filter_map(|line| super::drawn_at(line)))
        .filter(|(_, look)| look.contains(kind) && look.contains(ink))
        .map(|(at, _)| at)
        .filter(|[x, y, w, h]| within.contains(&point(x + w / 2., y + h / 2.)))
        .collect()
}

fn glyphs_in(cx: &mut VisualTestContext, sel: &'static str) -> Vec<String> {
    let scale = cx.update(|w, _| w.scale_factor());
    let within = cx.debug_bounds(sel).unwrap_or_else(|| panic!("{sel}"));
    let within = within.map(|v| f32::from(v) * scale);
    let scene = cx.scene();
    let mut glyphs: Vec<_> = (scene.iter().filter_map(|line| super::drawn_at(line)))
        .filter(|([x, y, w, h], look)| {
            look.contains(" sprite ") && within.contains(&point(x + w / 2., y + h / 2.))
        })
        .map(|([x, y, ..], look)| {
            let [x, y] = [x - within.origin.x, y - within.origin.y].map(|v| v.round() as i32);
            (y, x, look.rsplit(' ').next().unwrap().to_string())
        })
        .collect();
    glyphs.sort();
    glyphs.into_iter().map(|(.., glyph)| glyph).collect()
}

fn names_after_picks(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    picks: [usize; 2],
) -> ([[Vec<String>; 2]; 2], [[bool; 2]; 2]) {
    let mut heads = picks.map(|_| [false; 2]);
    let mut seen = heads.iter_mut();
    let names = picks.map(|model| {
        pick_model(wb, cx, 0, PickAt::Model(model));
        click_on(cx, "composer-context");
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        draw(cx);
        let drawn = ["ctx-panel", "composer-model-name"].map(|sel| glyphs_in(cx, sel));
        *seen.next().unwrap() = HEADS.map(|sel| cx.debug_bounds(sel).is_some());
        click_on(cx, "composer-context");
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        draw(cx);
        drawn
    });
    (names, heads)
}

const HEADS: [&str; 2] = [
    "ctx-whose: Haiku 5.5 · 1M window",
    "ctx-whose: Sonnet 5.5 · 1M window",
];

#[gpui::test]
fn the_context_window_names_the_model_of_its_numbers(cx: &mut TestAppContext) {
    let [sonnet_row, haiku_row] = [2, 3];
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update(cx, |t, _| {
        let nodes = &mut t.live_mut().unwrap().model.nodes;
        nodes[1].content.model = Some("claude-haiku-5-5".into());
    });
    told_context(&wb, cx, 100_000, Some(367_000));
    let ([[of_haiku, haiku], [window, button]], heads) =
        names_after_picks(&wb, cx, [haiku_row, sonnet_row]);
    assert_eq!(
        heads,
        [[true, false]; 2],
        "Haiku heads the window, never Sonnet"
    );
    let picked = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).composer_ui.clone());
    assert_eq!(picked.unwrap().model, "Sonnet 5.5");
    assert_ne!(button, haiku, "the button names the pick");
    assert_eq!(window, of_haiku, "the window still names Haiku");
    wb.update(cx, |t, _| {
        t.live_mut().unwrap().model.model_name = Some("opus".into());
    });
    let sonnet = clerse_protocol::ContextUsage {
        model: "claude-sonnet-5-5".into(),
        ..usage_of(100_000, Some(367_000))
    };
    told_usage(&wb, cx, sonnet);
    let ([[of_sonnet, _], _], heads) = names_after_picks(&wb, cx, [haiku_row, sonnet_row]);
    assert_ne!(of_sonnet, of_haiku, "the drawn name is the report's");
    assert_eq!(heads, [[false, true]; 2], "Sonnet heads its own");
}

#[gpui::test]
fn the_context_window_of_a_new_chat_names_the_picked_model(cx: &mut TestAppContext) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_empty(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    incoming(
        &wb,
        cx,
        Incoming::msg(ServerMsg::event(Event::AccountsUpdated {
            accounts: crate::fixtures::accounts(),
        })),
    );
    let ([[one, _], [other, _]], _) = names_after_picks(&wb, cx, [2, 3]);
    assert_ne!(one, other, "no numbers: the window follows the pick");
}

#[gpui::test]
fn the_context_window_marks_where_claude_shortens_the_chat(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    told_context(&wb, cx, 800_000, None);
    click_on(cx, "composer-context");
    draw(cx);
    assert!(cx.debug_bounds("ctx-panel").is_some());
    assert_eq!(cx.debug_bounds("ctx-limit"), None, "no limit is known");
    assert_eq!(cx.debug_bounds("ctx-limit-words"), None);
    for total in [100_000, 300_000, 400_000] {
        told_context(&wb, cx, total, Some(367_000));
        let mark = cx.debug_bounds("ctx-limit").expect("a mark in the bar");
        let bar = cx.debug_bounds("ctx-bar").unwrap();
        let at = (mark.center().x - bar.left()) / bar.size.width;
        assert!((at - 0.367).abs() < 0.005, "{total}: {at}");
        let words = cx.debug_bounds("ctx-limit-words").expect("what it means");
        assert!(words.top() >= mark.bottom(), "{words:?} {mark:?}");
        assert!(words.right() <= bar.right(), "{words:?} {bar:?}");
    }
    told_context(&wb, cx, 100_000, Some(1_000_000));
    let words = cx.debug_bounds("ctx-limit-words").unwrap();
    let bar = cx.debug_bounds("ctx-bar").unwrap();
    assert!(words.right() <= bar.right() + px(0.5), "{words:?} {bar:?}");
}

#[gpui::test]
fn the_words_about_the_limit_are_centered_in_the_whole_bar(cx: &mut TestAppContext) {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    told_context(&wb, cx, 100_000, None);
    click_on(cx, "composer-context");
    for limit in [1, 367_000, 500_000, 967_000, 1_000_000] {
        told_context(&wb, cx, 100_000, Some(limit));
        let [words, bar] = ["ctx-limit-words", "ctx-bar"].map(|sel| cx.debug_bounds(sel).unwrap());
        let off = (words.center().x - bar.center().x).abs();
        assert!(off <= px(1.), "{limit}: {words:?} {bar:?}");
        assert!(words.size.width < bar.size.width / 2., "the words alone");
    }
}

#[gpui::test]
fn near_the_limit_only_the_number_of_the_context_meter_turns_amber(cx: &mut TestAppContext) {
    use clerse_theme::tokens::{CTX_MSG, TEXT, TEXT_SECONDARY, WARN_AMBER};
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let drawn = |cx: &mut VisualTestContext, sel, ink| {
        [" quad ", " sprite "].map(|kind| !drawn_in(cx, sel, kind, ink).is_empty())
    };
    told_context(&wb, cx, 275_000, Some(367_000));
    click_on(cx, "composer-context");
    draw(cx);
    let [nothing, words, bars] = [[false, false], [false, true], [true, false]];
    for sel in ["composer-context", "ctx-panel"] {
        assert_eq!(drawn(cx, sel, WARN_AMBER), nothing, "{sel}: far");
    }
    for categories in [None, Some(categories_of(276_000))] {
        let has_rows = categories.is_some();
        let near = clerse_protocol::ContextUsage {
            categories,
            ..usage_of(276_000, Some(367_000))
        };
        told_usage(&wb, cx, near);
        let amber = ["composer-context", "ctx-panel"].map(|sel| drawn(cx, sel, WARN_AMBER));
        assert_eq!(
            amber,
            [words, nothing],
            "the meter's number, not the window"
        );
        assert_eq!(drawn(cx, "composer-context", TEXT), bars, "still white");
        let messages = drawn_in(cx, "ctx-panel", " quad ", CTX_MSG).len();
        let part_and_row = if has_rows { 2 } else { 0 };
        assert_eq!(messages, part_and_row, "Messages keeps its colour");
        let bar = cx.debug_bounds("ctx-bar").unwrap();
        let scale = cx.update(|w, _| w.scale_factor());
        let quiet = drawn_in(cx, "ctx-panel", " sprite ", TEXT_SECONDARY);
        let share = quiet.iter().filter(|[x, y, _, h]| {
            x / scale > f32::from(bar.center().x) && (y + h) / scale < f32::from(bar.top())
        });
        assert_eq!(share.count(), "28%used".len(), "\"28% used\" is quiet");
    }
}

#[gpui::test]
fn many_small_rows_do_not_push_the_bar_past_the_mark(cx: &mut TestAppContext) {
    use clerse_protocol::{ContextCategory, ContextKind, ContextUsage};
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    told_context(&wb, cx, 100_000, None);
    click_on(cx, "composer-context");
    let mut fill = |rows: [u64; 6]| {
        let used = rows.iter().sum::<u64>();
        let row = |(i, tokens): (usize, &u64)| ContextCategory {
            id: None,
            name: format!("Row {i}"),
            tokens: *tokens,
            kind: ContextKind::Used,
            items: vec![],
        };
        let usage = ContextUsage {
            node_id: 2,
            captured_at: 0,
            model: "claude-haiku-5-5".into(),
            total_tokens: used,
            max_tokens: 1_000_000,
            auto_compact_threshold: Some(367_000),
            categories: Some(rows.iter().enumerate().map(row).collect()),
        };
        told_usage(&wb, cx, usage);
        let bar = cx.debug_bounds("ctx-bar").unwrap();
        let segs = (0..6).map(|i| cx.debug_bounds(sel(format!("ctx-seg-{i}"))).unwrap());
        let segs: Vec<_> = segs.collect();
        assert!(segs.iter().all(|s| s.size.width >= px(1.)), "{segs:?}");
        let long = (segs[5].right() - bar.left()) / bar.size.width;
        (long - used as f32 / 1_000_000.) * f32::from(bar.size.width)
    };
    let past = fill([352_000, 8_000, 3_000, 1_000, 1_000, 1_000]);
    assert!(past.abs() <= 1., "{past} px past its share");
    fill([1_000; 6]);
}

const METER_BARS: usize = 9;

fn at_zoom(wb: &gpui::Entity<Workbench>, cx: &mut VisualTestContext, zoom: f32) {
    wb.update(cx, |t, cx| {
        t.glide = None;
        t.camera_auto = false;
        t.camera.zoom = zoom;
        t.camera.pan = point(100., -100.);
        cx.notify();
    });
    draw(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    draw(cx);
}

#[gpui::test]
fn the_context_meter_has_the_mark_of_the_context_window(cx: &mut TestAppContext) {
    use clerse_theme::tokens::{METER_H, METER_W, TEXT, TEXT_SECONDARY};
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    told_context(&wb, cx, 100_000, None);
    let quads = |cx: &mut VisualTestContext, ink| drawn_in(cx, "composer-context", " quad ", ink);
    assert!(quads(cx, TEXT_SECONDARY).is_empty(), "no limit is known");
    for scale in [1., 1.5, 2.] {
        cx.simulate_scale(scale);
        for zoom in [1., 0.9, 0.7565, 0.556, 0.4, 0.25] {
            at_zoom(&wb, cx, zoom);
            for limit in [367_000, 800_000, 967_000, 1_000_000] {
                told_context(&wb, cx, 100_000, Some(limit));
                let marks = quads(cx, TEXT_SECONDARY);
                let at = format!("{limit} at scale {scale}, zoom {zoom}: {marks:?}");
                let [[x, _, w, _]] = marks[..] else {
                    panic!("one mark: {at}")
                };
                let whole = |v: f32| (v - v.round()).abs() < 0.02;
                assert!(whole(x) && whole(w) && w > 0.9, "on whole pixels: {at}");
                let [start, _, _, high] = quads(cx, TEXT)[0];
                let long = METER_W * high / METER_H;
                let share = limit as f32 / 1_000_000.;
                assert!((x + w / 2. - start - share * long).abs() < 1.6, "{at}");
            }
        }
    }
}

#[gpui::test]
fn the_mark_in_the_context_window_is_seen_at_every_zoom(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.simulate_scale(1.);
    told_context(&wb, cx, 100_000, Some(367_000));
    click_on(cx, "composer-context");
    for zoom in [1., 0.556, 0.4, 0.25, 0.2] {
        at_zoom(&wb, cx, zoom);
        for limit in [367_000, 500_000, 800_000, 967_000] {
            told_context(&wb, cx, 100_000, Some(limit));
            let ink = clerse_theme::tokens::TEXT_SECONDARY;
            let mut quads = drawn_in(cx, "ctx-panel", " quad ", ink);
            quads.retain(|[_, _, w, h]| h > w);
            let wide = quads.iter().any(|[_, _, w, _]| *w > 0.9);
            assert!(wide, "{limit} at zoom {zoom}: {quads:?}");
        }
    }
}

#[gpui::test]
fn a_context_meter_with_a_mark_draws_no_more_than_its_bars_and_a_fill(cx: &mut TestAppContext) {
    use clerse_theme::tokens::{METER_TRACK, TEXT, TEXT_SECONDARY};
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let mut quads = |total, limit| {
        told_context(&wb, cx, total, limit);
        let of = |ink| drawn_in(cx, "composer-context", " quad ", ink).len();
        [METER_TRACK, TEXT, TEXT_SECONDARY].map(of)
    };
    for total in [0, 11_800, 100_000, 300_000, 900_000] {
        let marked = quads(total, Some(367_000));
        assert_eq!(marked[1..], [1, 1], "the fill and the mark");
        let drawn: usize = marked.iter().sum();
        assert!(drawn <= METER_BARS + 1, "{total}: {marked:?}");
    }
}

#[gpui::test]
fn the_context_meter_has_all_its_bars_as_soon_as_its_share_is_gone(cx: &mut TestAppContext) {
    use clerse_theme::tokens::{METER_TRACK, TEXT};
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let quads =
        |cx: &mut VisualTestContext, ink| drawn_in(cx, "composer-context", " quad ", ink).len();
    told_context(&wb, cx, 900_000, None);
    assert_eq!(quads(cx, TEXT), 1, "the fill");
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.context.remove(&2);
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    assert_eq!(quads(cx, TEXT), 0, "no share is known");
    assert_eq!(quads(cx, METER_TRACK), METER_BARS, "no bar is missing");
}

#[gpui::test]
fn the_context_panel_stands_on_the_box_when_its_rows_come_and_go(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    told_context(&wb, cx, 100_000, None);
    click_on(cx, "composer-context");
    told_context(&wb, cx, 100_000, None);
    let shut = cx.debug_bounds("ctx-panel").unwrap();
    assert!(shut.bottom() < cx.debug_bounds("composer-box").unwrap().top());
    for limit in [Some(367_000), None] {
        told_context(&wb, cx, 100_000, limit);
        let now = cx.debug_bounds("ctx-panel").unwrap();
        let moved = (now.bottom() - shut.bottom()).abs();
        assert!(moved < px(1.), "{limit:?}: {now:?} {shut:?}");
        assert_eq!(now.size.height > shut.size.height, limit.is_some());
    }
}

#[gpui::test]
fn the_context_meters_bars_are_even(cx: &mut TestAppContext) {
    let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
    for zoom in [1., 0.9, 0.7565, 0.556, 0.4] {
        wb.update(cx, |t, cx| {
            t.camera.zoom = zoom;
            cx.notify();
        });
        draw(cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        draw(cx);
        let track = clerse_theme::tokens::METER_TRACK;
        let bars: Vec<(f32, f32)> = (drawn_in(cx, "composer-context", " quad ", track).iter())
            .map(|[x, _, w, _]| (*x, *w))
            .collect();
        let fills = drawn_in(cx, "composer-context", " quad ", clerse_theme::tokens::TEXT);
        let first = fills.iter().filter(|f| f[0] + 1. < bars[0].0).count();
        assert_eq!(first + bars.len(), METER_BARS, "{zoom}: {bars:?}");
        let whole = &bars[..bars.len() - 1];
        let on_pixels = |v: f32| (v - v.round()).abs() < 0.02;
        let all_on = whole.iter().all(|b| on_pixels(b.0) && on_pixels(b.1));
        assert!(all_on, "{zoom}: {bars:?}");
        assert!(whole.iter().all(|b| b.1 == whole[0].1), "{zoom}: {bars:?}");
        let gaps = whole.windows(2).map(|b| b[1].0 - b[0].0);
        let (least, most) = gaps.fold((f32::MAX, 0f32), |(a, b), g| (a.min(g), b.max(g)));
        assert!(most - least <= 1., "{zoom}: {bars:?}");
    }
}

#[gpui::test]
fn the_message_boxs_caret_has_the_accent(cx: &mut TestAppContext) {
    let (_wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(2300.), px(1000.)));
    let carets = |cx: &mut VisualTestContext| {
        draw(cx);
        let ink = clerse_theme::tokens::color(clerse_theme::tokens::ACCENT_TEXT);
        let ink = format!("{ink:?}");
        let ink = ink.split(" a:").next().unwrap();
        (cx.scene().iter()).filter(|l| l.contains(ink)).count()
    };
    cx.update(|w, _| w.activate_window());
    let before = carets(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("a");
    assert_eq!(carets(cx), before + 1);
}

#[gpui::test]
fn a_composer_button_is_clicked_though_its_window_is_drawn_between(cx: &mut TestAppContext) {
    for button in ["composer-stop", "composer-model", "composer-send"] {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        camera_saved(&wb, cx);
        if button == "composer-send" {
            cx.simulate_keystrokes("enter");
            cx.simulate_input("next");
        } else {
            super::stream::start_turn(&wb, cx);
        }
        let draw = |cx: &mut VisualTestContext| {
            if button == "composer-send" {
                let win = wb.read_with(cx, |t, _| t.windows[&1].clone());
                win.update(cx, |_, cx| cx.notify());
                cx.run_until_parked();
            } else {
                let delta = Event::AssistantDelta {
                    node_id: 4,
                    text: "some more words\n\n".into(),
                    offset: None,
                };
                incoming(&wb, cx, Incoming::msg(ServerMsg::event(delta)));
                advance_chats(cx, 0.5);
            }
        };
        draw(cx);
        sent(&wb, cx);
        let (none, left) = (Modifiers::default(), MouseButton::Left);
        let at = cx.debug_bounds(button).expect(button).center();
        cx.simulate_mouse_down(at, left, none);
        draw(cx);
        for at in [at - point(px(0.), px(200.)), at] {
            cx.simulate_mouse_move(at, left, none);
            draw(cx);
        }
        cx.simulate_mouse_up(at, left, none);
        cx.run_until_parked();
        let calls = sent(&wb, cx);
        let open = wb.read_with(cx, |t, _| t.controls.open);
        match button {
            "composer-stop" => assert_eq!(calls, [Call::TurnCancel { node_id: Some(4) }]),
            "composer-model" => assert_eq!(open, Some((Menu::Model, 1))),
            _ => assert!(
                matches!(&calls[..], [Call::TurnSend { prompt, .. }] if prompt == "next"),
                "{calls:?}"
            ),
        }
    }
}

#[gpui::test]
fn a_long_name_leaves_the_send_button_in_its_box(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let narrow = crate::canvas::layout::CHAT_MIN_W;
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.model.layout = Some(clerse_protocol::CanvasLayout {
            sections: vec![
                crate::canvas::section::Home::new((narrow, 300.), false).layout(1, (0., 0.)),
            ],
            ..Default::default()
        });
        l.dirty = true;
    });
    pick_model(&wb, cx, 0, PickAt::Model(1));
    pick_model(&wb, cx, 0, PickAt::Level(2));
    cx.run_until_parked();
    let (the_box, send) = ("composer-box", "composer-send");
    let right = |cx: &mut VisualTestContext, s| cx.debug_bounds(s).unwrap().right();
    assert!(cx.debug_bounds("composer-effort").is_some());
    assert!(right(cx, send) < right(cx, the_box), "Opus 5.5 High");
    let mut accounts = crate::fixtures::accounts();
    accounts[1].name = "Work account of the Berlin team".into();
    let named = ServerMsg::event(Event::AccountsUpdated { accounts });
    incoming(&wb, cx, Incoming::msg(named));
    pick_model(&wb, cx, 1, PickAt::Model(0));
    cx.run_until_parked();
    let at = |cx: &mut VisualTestContext, s: &'static str| cx.debug_bounds(s).expect(s);
    let name = at(cx, "composer-model-name");
    let (the_box, send) = (at(cx, "composer-box"), at(cx, "composer-send"));
    let w = wb.read_with(cx, |t, _| t.scene.windows[0].rect.w);
    assert_eq!(w, narrow);
    assert!(send.right() < the_box.right(), "{send:?} in {the_box:?}");
    assert!(name.right() < send.left(), "{name:?} before {send:?}");
    let whole = "text-tip: Fable 5.2 \u{b7} Work account of the Berlin team";
    assert!(super::tips::hover_shows(cx, "composer-model", whole));
    wb.update_in(cx, |t, w, cx| t.open_menu(Menu::Model, w, cx));
    cx.run_until_parked();
    assert_eq!(at(cx, "composer-model-name"), name, "under the open picker");
    assert_eq!(at(cx, "composer-send"), send);
    let whole = "text-tip: Work account of the Berlin team";
    assert!(super::tips::hover_shows(cx, "picker-account-1", whole));
}

#[gpui::test]
fn the_model_name_stays_where_it_is_while_its_picker_is_open(cx: &mut TestAppContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    let place = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        ["composer-model", "composer-context", "composer-send"]
            .map(|s| cx.debug_bounds(s).expect(s))
    };
    for (account, model) in [(0, 1), (1, 0)] {
        pick_model(&wb, cx, account, PickAt::Model(model));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.update(|w, _| w.refresh());
        let closed = place(cx);
        wb.update_in(cx, |t, w, cx| t.open_menu(Menu::Model, w, cx));
        assert_eq!(place(cx), closed, "account {account}");
    }
}

#[gpui::test]
fn a_bypass_for_another_cli_is_none_here(cx: &mut TestAppContext) {
    use clerse_protocol::{Driver, PermissionMode as P};
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    draw(cx);
    let shown = |cx: &mut VisualTestContext, cli| {
        let is = Event::ChatModeUpdated {
            node_id: 1,
            mode: P::Bypass,
            bypass_cli: Some(cli),
        };
        incoming(&wb, cx, Incoming::msg(ServerMsg::event(is)));
        draw(cx);
        wb.read_with(cx, |t, cx| {
            let w = t.windows[&1].read(cx);
            assert_eq!(w.win.mode.unwrap().0, P::Bypass);
            match w.modes.unwrap().not_its_bypass {
                true => P::Auto,
                false => P::Bypass,
            }
        })
    };
    assert_eq!(shown(cx, Driver::Claude), P::Bypass);
    assert_eq!(shown(cx, Driver::Codex), P::Auto);
    sent(&wb, cx);
    click_on(cx, "win-mode-frame-1");
    let picks = sent(&wb, cx);
    assert!(
        matches!(
            picks[..],
            [Call::ChatSetMode {
                mode: P::Bypass,
                account_id: Some(1),
                ..
            }]
        ),
        "{picks:?}"
    );
}
