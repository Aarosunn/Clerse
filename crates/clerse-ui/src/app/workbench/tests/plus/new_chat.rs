use super::swap::{at, view};
use super::*;
use crate::app::workbench::GLIDES;

const NEW: NodeId = 60;

type Places<'a> = &'a [(NodeId, u8)];

fn with_motion<'a>(
    cx: &'a mut TestAppContext,
    places: Places,
) -> (Entity<Workbench>, &'a mut VisualTestContext) {
    clerse_theme::motion::force_on();
    clerse_theme::motion::desktop_asks(false);
    GLIDES.set(true);
    let (wb, cx) = chats(cx, LARGE, places);
    look_at(&wb, cx, 1, 0.8);
    advance_chats(cx, 3.);
    at(&wb, cx, 0.);
    (wb, cx)
}

fn places_come(places: Places) -> Incoming {
    let canvas = list(places);
    Incoming::msg(ServerMsg::event(Event::CanvasChatsUpdated { canvas }))
}

fn chosen_is_in_the_middle(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chat: NodeId) {
    let (selected, seen) = wb.read_with(cx, |t, _| {
        let seen = t.drawn_camera().visible(t.last_canvas.unwrap());
        (t.scene.selected, seen)
    });
    assert_eq!(selected, Some(chat as WinId));
    let (is, wants) = (middle_of(seen), middle_of(section(wb, cx, chat)));
    let off = (is.0 - wants.0, is.1 - wants.1);
    assert!(
        off.0.abs() < 1. && off.1.abs() < 40.,
        "{chat} is off by {off:?}"
    );
}

fn way_to_a_new_chat(
    cx: &mut TestAppContext,
    (before, after): (Places, Places),
    leaves: Option<NodeId>,
    refreshes_after_each: bool,
) -> Vec<(f32, f32)> {
    let (wb, cx) = with_motion(cx, before);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            let made = l.model.new_root_chat();
            let chat = node(NEW, None, Role::User);
            l.model.on_response(&made[0], Ok(json!(chat)));
        });
        let left = leaves.map(|id| {
            let mut node = said(id, None, Role::User, "a chat");
            node.content.off_canvas = true;
            Incoming::msg(ServerMsg::event(Event::NodeUpdated { node }))
        });
        for said in left.into_iter().chain([places_come(after)]) {
            if refreshes_after_each {
                t.refresh(cx);
            }
            t.hear(w, cx, [said]);
        }
    });
    let mut way = vec![];
    for ms in (0..=1000).step_by(50) {
        at(&wb, cx, f64::from(ms));
        way.push(view(&wb, cx));
    }
    chosen_is_in_the_middle(&wb, cx, NEW);
    way
}

#[gpui::test]
fn the_view_goes_to_a_new_chat_though_its_place_comes_before_the_next_frame(
    cx: &mut TestAppContext,
) {
    let second = (&[(1, 0)][..], &[(NEW, 0), (1, 1)][..]);
    let third = (&[(1, 0), (20, 1)][..], &[(NEW, 0), (20, 1), (1, 2)][..]);
    let sixth = (
        &PLUS[..],
        &[(NEW, 0), (20, 1), (30, 2), (40, 3), (1, 4)][..],
    );
    for (places, leaves) in [(second, None), (third, None), (sixth, Some(50))] {
        let together = way_to_a_new_chat(cx, places, leaves, false);
        let one_by_one = way_to_a_new_chat(cx, places, leaves, true);
        assert_eq!(one_by_one, together, "{places:?}");
    }
}

#[gpui::test]
fn the_view_goes_to_a_chat_picked_in_the_list_though_it_changes_places_before_the_next_frame(
    cx: &mut TestAppContext,
) {
    let (wb, cx) = with_motion(cx, &PLUS);
    wb.update_in(cx, |t, w, cx| {
        let rows = crate::app::switcher::rows(&t.scene);
        t.switcher = rows.iter().position(|r| r.win == 30);
        t.switcher_key("enter", w, cx);
        t.refresh(cx);
        t.hear(
            w,
            cx,
            [places_come(&[(1, 2), (20, 1), (30, 0), (40, 3), (50, 4)])],
        );
    });
    for ms in (0..=1000).step_by(50) {
        at(&wb, cx, f64::from(ms));
    }
    chosen_is_in_the_middle(&wb, cx, 30);
}

#[gpui::test]
fn focus_brings_the_chosen_chat_back_into_view(cx: &mut TestAppContext) {
    let (wb, cx) = five(cx, LARGE);
    picks(&wb, cx, 40);
    look_at(&wb, cx, 50, 0.8);
    assert_eq!(in_view(&wb, cx), [50]);
    click_on(cx, "bar-Focus");
    draw(cx);
    assert_eq!(in_view(&wb, cx), [40]);
    chosen_is_in_the_middle(&wb, cx, 40);

    look_at(&wb, cx, 50, 0.8);
    let away = view(&wb, cx);
    click_on(cx, "bar-Focus");
    draw(cx);
    assert_eq!(view(&wb, cx), away, "the end of Focus moves nothing");

    look_at(&wb, cx, 40, 0.8);
    wb.update(cx, |t, cx| t.pan_by(300., 100., cx));
    draw(cx);
    let aside = view(&wb, cx);
    click_on(cx, "bar-Focus");
    draw(cx);
    assert_eq!(view(&wb, cx), aside, "it is in view already");
}
