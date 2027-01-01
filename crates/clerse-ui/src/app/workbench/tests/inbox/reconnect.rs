use super::*;

fn on_model<R>(wb: &Entity<Workbench>, cx: Cx, f: impl FnOnce(&mut Model) -> R) -> R {
    let out = wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.dirty = true;
        f(&mut l.model)
    });
    draw(cx);
    out
}

#[gpui::test]
fn what_waits_is_the_same_after_a_reconnect(cx: &mut TestAppContext) {
    let (wb, cx) = three_chats(cx);
    let paused = ChatInbox {
        paused: Some(Pause::Restart),
        ..inbox(&two())
    };
    let asked = on_model(&wb, cx, |m| {
        m.on_closed("restart");
        m.on_connected()
    });
    assert!(asked.contains(&Call::MessageWaiting {}), "{asked:?}");
    for waiting in [vec![paused], vec![]] {
        on_model(&wb, cx, |m| {
            m.on_response(&Call::MessageWaiting {}, Ok(json!(waiting)))
        });
        advance_chats(cx, 1.);
        for name in ["waits-halt-1", "waits-from-7", "waits-from-8"] {
            assert_eq!(is_there(cx, name), !waiting.is_empty(), "{name}");
        }
    }
}
