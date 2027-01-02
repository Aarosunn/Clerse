use super::*;
use clerse_protocol::{AttachmentKind, AttachmentRef, ErrorCode, Node, RpcError};

fn with_picture(mut n: Node, id: i64) -> Node {
    n.content.text = "What is this?".into();
    n.content.attachments = vec![AttachmentRef {
        id,
        kind: AttachmentKind::Image,
        name: format!("{id}.png"),
        media_type: Some("image/png".into()),
        size: 8,
        view_id: None,
    }];
    n
}

fn open_with(
    nodes: Vec<Node>,
    cx: &mut TestAppContext,
) -> (Entity<Workbench>, &mut VisualTestContext) {
    let (wb, cx) = open_live(cx);
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model
                .on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        });
    });
    draw(cx);
    (wb, cx)
}

fn asked(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<i64> {
    (sent_all(wb, cx).iter())
        .filter_map(|c| match c {
            Call::AttachmentGet { id } => Some(*id),
            _ => None,
        })
        .collect()
}

fn answer(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    id: i64,
    got: Result<String, RpcError>,
) {
    let got =
        got.map(|data| json!({"id": id, "kind": "image", "name": "p", "size": 8, "data": data}));
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_response(&Call::AttachmentGet { id }, got);
        });
    });
    draw(cx);
}

#[gpui::test]
fn a_sent_picture_is_there_while_its_message_is_on_screen(cx: &mut TestAppContext) {
    let nodes = vec![
        with_picture(node(1, None, Role::User), 7),
        node(2, Some(1), Role::Assistant),
    ];
    let (wb, cx) = open_with(nodes, cx);
    assert_eq!(asked(&wb, cx), [7]);
    draw(cx);
    assert_eq!(asked(&wb, cx), [0i64; 0], "once");
    let chip = cx.debug_bounds("sent-picture-7").expect("its name").size;
    answer(&wb, cx, 7, Ok(fixtures::picture(400, 200)));
    let made = wb
        .read_with(cx, |t, cx| t.pictures.read(cx).shown(7))
        .expect("made");
    let drawn = cx.debug_bounds("sent-picture-7").unwrap().size;
    assert!(drawn.height > chip.height * 3., "{chip:?} {drawn:?}");

    let freed = std::sync::Arc::downgrade(&made);
    drop(made);
    let pan = wb.read_with(cx, |t, _| t.camera.pan);
    let to = |cx: &mut VisualTestContext, pan| {
        wb.update(cx, |t, cx| {
            t.glide = None;
            t.camera.pan = pan;
            cx.notify();
        });
        // Two frames: gpui holds the last drawn one.
        draw(cx);
        draw(cx);
    };
    to(cx, point(pan.x + 90_000., pan.y));
    assert_eq!(wb.read_with(cx, |t, cx| t.pictures.read(cx).kept()), 0);
    assert!(freed.upgrade().is_none(), "nothing holds the picture");
    to(cx, pan);
    let back = cx.debug_bounds("sent-picture-7").unwrap().size;
    let off = (back.width - drawn.width)
        .abs()
        .max((back.height - drawn.height).abs());
    assert!(off <= px(1.), "{back:?} {drawn:?}");
    assert_eq!(asked(&wb, cx), [7], "asked for again");
}

#[gpui::test]
fn a_picture_far_from_the_view_is_not_asked_for(cx: &mut TestAppContext) {
    let mut nodes = vec![with_picture(node(1, None, Role::User), 7)];
    for i in 2..=80 {
        let role = if i % 2 == 0 {
            Role::Assistant
        } else {
            Role::User
        };
        let mut n = node(i, Some(i - 1), role);
        n.content.text = "A paragraph of some length. ".repeat(20);
        nodes.push(n);
    }
    let (wb, cx) = open_with(nodes, cx);
    let end = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
        wb.update(cx, |t, cx| {
            t.windows[&1].update(cx, |w, cx| {
                w.follow_tail = true;
                cx.notify();
            });
        });
        draw(cx);
    };
    end(&wb, cx);
    asked(&wb, cx);
    for _ in 0..12 {
        end(&wb, cx);
    }
    assert_eq!(asked(&wb, cx), [0i64; 0]);
    assert_eq!(wb.read_with(cx, |t, cx| t.pictures.read(cx).kept()), 0);
}

#[gpui::test]
fn a_lost_picture_is_asked_for_again_a_refused_one_is_not(cx: &mut TestAppContext) {
    let nodes = vec![
        with_picture(node(1, None, Role::User), 7),
        node(2, Some(1), Role::Assistant),
    ];
    let (wb, cx) = open_with(nodes, cx);
    assert_eq!(asked(&wb, cx), [7]);
    wb.update_in(cx, |t, w, cx| {
        t.with_live(w, cx, |l| {
            l.model.on_lost(1, &Call::AttachmentGet { id: 7 });
        });
    });
    draw(cx);
    assert_eq!(asked(&wb, cx), [7]);
    let status = |t: &Workbench| t.live_ref().unwrap().model.status.clone();
    let before = wb.read_with(cx, |t, _| status(t));
    let gone = RpcError::new(ErrorCode::NotFound, "no attachment 7");
    answer(&wb, cx, 7, Err(gone));
    draw(cx);
    assert_eq!(asked(&wb, cx), [0i64; 0]);
    assert_eq!(wb.read_with(cx, |t, _| status(t)), before);
    assert!(
        cx.debug_bounds("sent-picture-7").is_some(),
        "its name stays"
    );
}

fn open_image_view(
    cx: &mut TestAppContext,
) -> (
    Entity<Workbench>,
    &mut VisualTestContext,
    WinId,
    std::sync::Arc<gpui::Image>,
) {
    let scene = fixtures::load("canvas-image").unwrap();
    let (id, bytes) = (scene.windows.iter())
        .find_map(|w| match &w.body {
            Body::Image { bytes, .. } => Some((w.id, bytes.0.to_vec())),
            _ => None,
        })
        .unwrap();
    let (wb, cx) = open(scene, cx);
    draw(cx);
    draw(cx);
    let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes);
    (wb, cx, id, std::sync::Arc::new(image))
}

fn decoded(
    image: &std::sync::Arc<gpui::Image>,
    cx: &mut VisualTestContext,
) -> std::sync::Weak<gpui::RenderImage> {
    let picture = cx.update(|w, cx| image.clone().get_render_image(w, cx));
    std::sync::Arc::downgrade(&picture.expect("decoded when it was drawn"))
}

fn with_windows(
    wb: &Entity<Workbench>,
    cx: &mut VisualTestContext,
    then: std::time::Duration,
    change: impl FnOnce(&mut Vec<Win>),
) {
    wb.update(cx, |t, cx| {
        change(&mut t.scene.windows);
        t.sync(cx);
        cx.notify();
    });
    draw(cx);
    draw(cx);
    cx.executor().advance_clock(then);
    draw(cx);
}

const LONG: std::time::Duration = std::time::Duration::from_secs(60);

#[gpui::test]
fn the_picture_of_an_image_view_goes_with_the_last_window_that_shows_it(cx: &mut TestAppContext) {
    let (wb, cx, id, image) = open_image_view(cx);
    let picture = decoded(&image, cx);
    let twin = id + 1000;
    with_windows(&wb, cx, LONG, |all| {
        let mut second = all.iter().find(|w| w.id == id).unwrap().clone();
        second.id = twin;
        all.push(second);
    });
    with_windows(&wb, cx, LONG, |all| all.retain(|w| w.id != id));
    assert!(picture.upgrade().is_some(), "the other still shows it");
    with_windows(&wb, cx, LONG, |all| all.retain(|w| w.id != twin));
    assert!(picture.upgrade().is_none(), "nothing holds the picture");
}

#[gpui::test]
fn the_picture_of_a_view_that_comes_back_is_still_there(cx: &mut TestAppContext) {
    let (wb, cx, id, image) = open_image_view(cx);
    let picture = decoded(&image, cx);
    let mut view = None;
    let at_once = std::time::Duration::ZERO;
    with_windows(&wb, cx, at_once, |all| {
        view = all.iter().position(|w| w.id == id).map(|i| all.remove(i));
    });
    with_windows(&wb, cx, LONG, |all| all.extend(view.take()));
    assert!(picture.upgrade().is_some(), "not decoded again");
}

#[gpui::test]
fn a_replaced_picture_goes(cx: &mut TestAppContext) {
    let (wb, cx, id, image) = open_image_view(cx);
    let picture = decoded(&image, cx);
    use base64::Engine;
    let new = base64::engine::general_purpose::STANDARD
        .decode(fixtures::picture(40, 20))
        .unwrap();
    let bytes: std::sync::Arc<[u8]> = new.clone().into();
    with_windows(&wb, cx, LONG, |all| {
        let view = all.iter_mut().find(|w| w.id == id).unwrap();
        view.body = Body::Image {
            name: "new.png".into(),
            media_type: "image/png".into(),
            bytes: bytes.into(),
        };
    });
    assert!(picture.upgrade().is_none(), "nothing holds the old picture");
    let new = std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, new));
    assert!(decoded(&new, cx).upgrade().is_some());
}

#[gpui::test]
fn drop_here_goes_when_the_file_leaves_the_app(cx: &mut TestAppContext) {
    let (_wb, cx) = open_live(cx);
    draw(cx);
    let position = cx.debug_bounds("win-1").unwrap().center();
    let paths = gpui::ExternalPaths(vec!["/w/a.txt".into()].into());
    cx.simulate_event(gpui::FileDropEvent::Entered { position, paths });
    cx.simulate_event(gpui::FileDropEvent::Pending { position });
    cx.run_until_parked();
    let at = cx.debug_bounds("chat-drop-overlay").expect("drop here");
    let at = cx.update(|w, _| at.origin * w.scale_factor());
    let place = format!("{} {} ", f32::from(at.x), f32::from(at.y));
    let lines = cx.scene();
    let line = lines.iter().find(|l| l.starts_with(&place)).unwrap();
    assert!(line.contains("Dashed"), "{line}");
    cx.simulate_event(gpui::FileDropEvent::Exited);
    cx.run_until_parked();
    assert!(cx.debug_bounds("chat-drop-overlay").is_none());
}

#[gpui::test]
fn copying_a_message_of_only_a_picture_leaves_the_clipboard(cx: &mut TestAppContext) {
    let mut asks = with_picture(node(1, None, Role::User), 7);
    asks.content.text.clear();
    let (wb, cx) = open_with(vec![asks, node(2, Some(1), Role::Assistant)], cx);
    assert!(cx.debug_bounds("sent-picture-7").is_some());
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("mine".into()));
    wb.update(cx, |t, cx| t.copy_message(1, 0, cx));
    let kept = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(kept.as_deref(), Some("mine"));
    let says = wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone());
    assert_eq!(says, "this message has no text to copy");
}

#[gpui::test]
fn a_bubble_of_only_a_picture_has_the_same_room_above_and_below(cx: &mut TestAppContext) {
    let mut asks = with_picture(node(1, None, Role::User), 7);
    asks.content.text.clear();
    let (_wb, cx) = open_with(vec![asks, node(2, Some(1), Role::Assistant)], cx);
    let picture = cx.debug_bounds("sent-picture-7").unwrap();
    let bubble = cx.debug_bounds("msg-1-0").unwrap();
    let (above, below) = (
        picture.top() - bubble.top(),
        bubble.bottom() - picture.bottom(),
    );
    assert!(above > px(0.));
    assert!((above - below).abs() < px(1.), "{above:?} {below:?}");
}
