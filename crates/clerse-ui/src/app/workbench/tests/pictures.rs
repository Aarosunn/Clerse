//! The pictures of sent messages (`chat::pictures`).
use super::*;
use clerse_protocol::{AttachmentKind, AttachmentRef, ErrorCode, Node, RpcError};

/// `n`, sent with picture `id`.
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

/// The pictures the daemon was asked for since the last look.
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

/// On screen it is asked for once and drawn at its size; off screen it is freed, and it comes back
/// in a place of the same size.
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
    // Its edges stand on whole device pixels, so where it is moves its size by up to one.
    let back = cx.debug_bounds("sent-picture-7").unwrap().size;
    let off = (back.width - drawn.width)
        .abs()
        .max((back.height - drawn.height).abs());
    assert!(off <= px(1.), "{back:?} {drawn:?}");
    assert_eq!(asked(&wb, cx), [7], "asked for again");
}

/// A long chat opens at its end: the picture far above is not asked for, though its message is
/// measured.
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
            })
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

/// Lost with the connection it is asked for again; refused it is not, and no error shows.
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
            l.model.on_lost(1, &Call::AttachmentGet { id: 7 })
        });
    });
    draw(cx);
    assert_eq!(asked(&wb, cx), [7]);
    let status = |t: &Workbench| t.live_ref().unwrap().model.status.clone();
    let before = wb.read_with(cx, |t, _| status(t));
    let gone = RpcError {
        code: ErrorCode::NotFound,
        message: "no attachment 7".into(),
    };
    answer(&wb, cx, 7, Err(gone));
    draw(cx);
    assert_eq!(asked(&wb, cx), [0i64; 0]);
    assert_eq!(wb.read_with(cx, |t, _| status(t)), before);
    assert!(
        cx.debug_bounds("sent-picture-7").is_some(),
        "its name stays"
    );
}
