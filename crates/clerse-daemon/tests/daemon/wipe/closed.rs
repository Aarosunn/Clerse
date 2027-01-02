use super::*;

const NAME: &str = "Lagoon";
const NO_CHAT_ABOVE: &str = "The wiped chat cannot come back: the chat above it is deleted.";

async fn close(c: &mut Client, pid: i64, node: i64) -> (i64, i64) {
    let whole = json!({"node_id": node, "keep_window": false});
    let wiped = c.ask("chat.wipe", whole).await;
    let number = |key: &str| wiped[key].as_i64().unwrap();
    let (wipe, heir) = (number("wipe_id"), number("heir_id"));
    let shown = seen(c, pid).await;
    let heir_is = |list: &Value, key: &str| ids(list, key).contains(&heir);
    assert!(!heir_is(&shown["node.list"], "id"), "an empty chat is left");
    assert!(!heir_is(&shown["canvas.chats"]["chats"], "chat_id"));
    (wipe, heir)
}

struct Alone {
    w: World,
    chat: i64,
    reply: i64,
}

async fn alone() -> Alone {
    let mut w = world().await;
    let chat = w.c.new_chat(w.pid).await;
    let reply = w.c.turn(chat, NAME).await;
    let title = json!({"node_id": chat, "by": "owner", "title": NAME});
    w.c.call("chat.update", title).await;
    let bypass = json!({"node_id": chat, "mode": "bypass"});
    w.c.call("chat.set_mode", bypass).await;
    let pin = json!({"node_id": chat, "pinned": true});
    w.c.call("canvas.pin", pin).await;
    let sections = [section(chat, 999), section(w.chat, w.branch)];
    lay_out(
        &mut w.c,
        w.pid,
        json!({"sections": sections, "selected": chat}),
    )
    .await
    .unwrap();
    w.c.parked().await;
    Alone { w, chat, reply }
}

async fn lay_out(c: &mut Client, pid: i64, layout: Value) -> Result<Value, (String, String)> {
    let set = json!({"project_id": pid, "layout": layout});
    c.try_ask("canvas.set", set).await
}

async fn layout(c: &mut Client, pid: i64) -> Value {
    c.ask("canvas.get", json!({"project_id": pid})).await
}

fn without(seen: &Value, chat: i64, messages: &[i64]) -> Value {
    let mut left = seen.clone();
    let mut keep = |at: &str, key: &str, gone: &[i64]| {
        let list = left.pointer_mut(at).unwrap().as_array_mut().unwrap();
        list.retain(|one| !gone.contains(&one[key].as_i64().unwrap()));
    };
    keep("/node.list", "id", messages);
    keep("/canvas.chats/chats", "chat_id", &[chat]);
    keep("/canvas.get/sections", "root", &[chat]);
    if left["canvas.get"]["selected"] == chat {
        let layout = left["canvas.get"].as_object_mut().unwrap();
        layout.remove("selected");
    }
    left
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Meanwhile {
    Nothing,
    Restart,
    AnotherWindowMovesASection,
}

#[tokio::test]
async fn a_closed_window_comes_back_whole() {
    use Meanwhile::{AnotherWindowMovesASection, Nothing, Restart};
    for meanwhile in [Nothing, Restart, AnotherWindowMovesASection] {
        let Alone { mut w, chat, reply } = alone().await;
        let mut other = w.env.client().await;
        layout(&mut other, w.pid).await;
        let mut before = seen(&mut w.c, w.pid).await;
        let of_chat = |c: &&Value| c["chat_id"] == chat;
        let chats = before["canvas.chats"]["chats"].as_array().unwrap();
        assert_eq!(chats.iter().find(of_chat).unwrap()["pinned"], true);

        let (wipe, heir) = close(&mut w.c, w.pid, reply).await;
        if meanwhile == Restart {
            w.env.restart().await;
            w.c = listener(&w.env, w.pid).await;
        }
        let after = seen(&mut w.c, w.pid).await;
        assert_eq!(after, without(&before, chat, &[chat, reply]));
        let waits = waiting(&mut w.c).await;
        assert_eq!(ids(&waits, "wipe_id"), [wipe]);
        assert_eq!(ids(&waits, "heir_id"), [heir]);
        assert_eq!(waits[0]["title"], NAME);

        if meanwhile == AnotherWindowMovesASection {
            let mut moved = section(w.chat, w.branch);
            moved["x"] = json!(50.0);
            let sections = json!({"sections": [moved]});
            let old = lay_out(&mut other, w.pid, sections.clone()).await;
            assert_eq!(old.unwrap_err().0, "conflict");
            layout(&mut other, w.pid).await;
            lay_out(&mut other, w.pid, sections).await.unwrap();
            before["canvas.get"] = json!({"sections": [moved, section(chat, 999)]});
        }
        undo(&mut w.c, wipe).await;
        assert_eq!(seen(&mut w.c, w.pid).await, before, "{meanwhile:?}");
        assert_eq!(waiting(&mut w.c).await, json!([]));
        let mode = w.c.ask("chat.get_mode", json!({"node_id": chat})).await;
        assert_eq!(mode["mode"], "bypass");
        w.c.turn(reply, "go on").await;
    }
}

#[tokio::test]
async fn a_closed_branch_leaves_no_empty_one_and_comes_back_at_its_message() {
    for restarts in [false, true] {
        let mut w = world().await;
        let before = seen(&mut w.c, w.pid).await;
        let nodes = w.c.nodes(w.pid).await;
        let below = |n: &&Node| n.parent_id == Some(w.branch);
        let answer = nodes.iter().find(below).unwrap().id;
        let (wipe, _) = close(&mut w.c, w.pid, w.branch).await;
        if restarts {
            w.env.restart().await;
            w.c = listener(&w.env, w.pid).await;
        }
        let after = seen(&mut w.c, w.pid).await;
        assert_eq!(after, without(&before, w.branch, &[w.branch, answer]));
        undo(&mut w.c, wipe).await;
        assert_eq!(seen(&mut w.c, w.pid).await, before);
    }
}

#[tokio::test]
async fn undo_on_a_full_canvas_pushes_nobody() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, chat) = c.setup(&env.proj()).await;
    c.turn(chat, NAME).await;
    c.parked().await;
    let pin = json!({"node_id": chat, "pinned": true});
    c.call("canvas.pin", pin).await;
    let mut others = vec![];
    for _ in 0..4 {
        others.push(c.new_chat(pid).await);
    }
    let (wipe, _) = close(&mut c, pid, chat).await;
    others.push(c.new_chat(pid).await);
    let before = seen(&mut c, pid).await;
    let mut stand = ids(&before["canvas.chats"]["chats"], "chat_id");
    stand.sort_unstable();
    assert_eq!(stand, others);

    undo(&mut c, wipe).await;
    let after = seen(&mut c, pid).await;
    assert_eq!(after["canvas.chats"], before["canvas.chats"]);
    let back = node(&after, chat);
    assert_eq!(back["content"]["off_canvas"], true);
    for other in others {
        assert_eq!(node(&after, other), node(&before, other));
    }
    let show = json!({"project_id": pid, "node_id": chat});
    let shown = c.ask("canvas.show", show).await;
    let of_chat = |c: &&Value| c["chat_id"] == chat;
    let shown = shown["chats"].as_array().unwrap().iter().find(of_chat);
    assert_eq!(shown.unwrap()["pinned"], true);
}

#[tokio::test]
async fn a_hidden_heir_takes_no_orders() {
    let Alone { mut w, chat, reply } = alone().await;
    let before = seen(&mut w.c, w.pid).await;
    let (wipe, heir) = close(&mut w.c, w.pid, reply).await;
    let after = seen(&mut w.c, w.pid).await;
    let restored = w.c.ask("node.restore", json!({"node_id": heir})).await;
    assert_eq!(restored, json!([]));
    let note = json!({"kind": "note", "title": "n", "text": "x"});
    for (call, params) in [
        ("turn.send", json!({"node_id": heir, "prompt": "hello"})),
        ("chat.wipe", json!({"node_id": heir})),
        ("chat.clear", json!({"node_id": heir})),
        ("chat.nodes", json!({"node_id": heir})),
        (
            "chat.update",
            json!({"node_id": heir, "by": "owner", "title": "t"}),
        ),
        ("chat.canvas", json!({"node_id": heir, "off_canvas": false})),
        ("canvas.show", json!({"project_id": w.pid, "node_id": heir})),
        ("canvas.pin", json!({"node_id": heir, "pinned": true})),
        ("inbox.save", json!({"node_id": heir, "text": "later"})),
        (
            "view.create",
            json!({"project_id": w.pid, "node_id": heir, "item": note}),
        ),
    ] {
        let no = w.c.try_ask(call, params).await;
        assert_eq!(no.unwrap_err().0, "not_found", "{call}");
    }
    assert_eq!(seen(&mut w.c, w.pid).await, after);
    undo(&mut w.c, wipe).await;
    assert_eq!(seen(&mut w.c, w.pid).await, before);
    assert_eq!(node(&before, chat)["content"]["title"], NAME);
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Need {
    Branch,
    Card,
    DeletedCard,
    LinkedCard,
    ChatCutLoose,
}

#[tokio::test]
async fn a_needed_heir_stays() {
    use Need::{Branch, Card, ChatCutLoose, DeletedCard, LinkedCard};
    for need in [Branch, Card, DeletedCard, LinkedCard, ChatCutLoose] {
        let Alone { mut w, chat, reply } = alone().await;
        let c = &mut w.c;
        if [Branch, ChatCutLoose].contains(&need) {
            let draft = draft_below(c, w.pid, reply).await;
            c.turn_with(draft, "another way", json!({})).await;
            c.parked().await;
        }
        if need == ChatCutLoose {
            c.call("chat.clear", json!({"node_id": chat})).await;
        }
        let (owner, linked) = match need {
            LinkedCard => (w.last, Some(reply)),
            _ => (reply, None),
        };
        let mut card = None;
        if [Card, DeletedCard, LinkedCard].contains(&need) {
            let new = json!({"project_id": w.pid, "node_id": owner, "linked_id": linked,
                "item": note("mine")});
            card = c.call("view.create", new).await["id"].as_i64();
        }
        if need == DeletedCard {
            c.call("view.delete", json!({"view_id": card})).await;
        }
        let before = seen(c, w.pid).await;
        let whole = json!({"node_id": chat, "keep_window": false});
        let wiped = c.ask("chat.wipe", whole).await;
        let heir = wiped["heir_id"].as_i64().unwrap();

        let after = seen(c, w.pid).await;
        assert_eq!(node(&after, heir)["status"], "draft", "{need:?}");
        let stand = ids(&after["canvas.chats"]["chats"], "chat_id");
        assert!(stand.contains(&heir) && !stand.contains(&chat), "{need:?}");
        let sections = json!([section(heir, 999), section(w.chat, w.branch)]);
        assert_eq!(after["canvas.get"]["sections"], sections);
        assert_eq!(after["canvas.get"]["selected"], heir);
        let undo_wipe = wiped["wipe_id"].as_i64().unwrap();
        if need == DeletedCard {
            let restored = c.ask("view.restore", json!({"view_id": card})).await;
            assert_eq!(restored["node_id"], heir);
            c.call("view.delete", json!({"view_id": card})).await;
        }
        undo(c, undo_wipe).await;
        assert_eq!(seen(c, w.pid).await, before, "{need:?}");
    }
}

async fn told_until(c: &mut Client, last: &str) -> Vec<Value> {
    let mut told = vec![];
    loop {
        let event = c.wait_event(|_| true).await;
        let event = serde_json::to_value(event).unwrap();
        let is_last = event["event"] == last;
        told.push(event);
        if is_last {
            return told;
        }
    }
}

fn kinds(told: &[Value]) -> Vec<&str> {
    told.iter().map(|e| e["event"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn another_window_hears_that_no_new_chat_came() {
    let Alone { mut w, chat, reply } = alone().await;
    let second = second_canvas(&mut w).await;
    lay_out(&mut w.c, second, json!({"selected": chat}))
        .await
        .unwrap();
    let mut other = listener(&w.env, w.pid).await;
    let (wipe, heir) = close(&mut w.c, w.pid, reply).await;
    undo(&mut w.c, wipe).await;

    let mut wiped = json!({"event": "chat_wiped", "wipe_id": wipe, "project_id": w.pid,
        "node_id": chat, "heir_id": heir, "undone": false, "chats": [],
        "canvases": [w.pid, second]});
    let told = told_until(&mut other, "canvas_chats_updated").await;
    assert_eq!(kinds(&told), ["chat_wiped", "canvas_chats_updated"]);
    assert_eq!(told[0], wiped);
    let told = told_until(&mut other, "chat_mode_updated").await;
    let back = ["chat_wiped", "canvas_chats_updated", "chat_mode_updated"];
    assert_eq!(kinds(&told), back);
    wiped["undone"] = json!(true);
    wiped["chats"] = json!([chat]);
    assert_eq!(told[0], wiped);
    assert_eq!(told[2]["node_id"], chat);
}

#[tokio::test]
async fn a_closed_window_tells_the_cards_that_show_its_chat_in_both_directions() {
    let mut s = shown_elsewhere().await;
    let branch = json!({"node_id": s.w.branch});
    s.w.c.call("node.delete", branch).await;
    let cards = [s.in_branch, s.elsewhere, s.steps];
    let before = s.w.views(&cards).await;
    let mut other = listener(&s.w.env, s.w.pid).await;
    let (wipe, _) = close(&mut s.w.c, s.w.pid, s.w.chat).await;
    let told = views_told_before(&mut other, "canvas_chats_updated").await;
    assert_eq!(told, s.w.views(&cards).await);
    s.assert_have_content(&told);
    undo(&mut s.w.c, wipe).await;
    let told = views_told_before(&mut other, "canvas_chats_updated").await;
    assert_eq!(told, before);
    assert_eq!(told, s.w.views(&cards).await);
}

fn section_with(chat: i64, card: i64) -> Value {
    let mut section = section(chat, 999);
    section["windows"] = json!([{"id": 1, "number": 1, "cards": [card]}]);
    section
}

fn cards_by_chat(layout: &Value) -> Vec<(i64, Value)> {
    let sections = layout["sections"].as_array().unwrap().iter();
    let cards = |s: &Value| s["windows"][0]["cards"].clone();
    let of = |s: &Value| (s["root"].as_i64().unwrap(), cards(s));
    sections.map(of).collect()
}

#[tokio::test]
async fn a_stale_section_of_a_closed_chat_spoils_no_layout() {
    let Alone { mut w, chat, .. } = alone().await;
    let has_the_card = json!({"sections": [section_with(chat, w.card), section(w.chat, 1)]});
    lay_out(&mut w.c, w.pid, has_the_card).await.unwrap();
    let (wipe, _) = close(&mut w.c, w.pid, chat).await;

    let mut never_read = w.env.client().await;
    let mut stale = section(chat, 7);
    stale["x"] = json!(70.0);
    let old = json!({"sections": [stale, section_with(w.chat, w.card)]});
    lay_out(&mut never_read, w.pid, old).await.unwrap();
    let there = layout(&mut never_read, w.pid).await;
    assert_eq!(cards_by_chat(&there), [(w.chat, json!([w.card]))]);

    undo(&mut w.c, wipe).await;
    let back = layout(&mut never_read, w.pid).await;
    let one_place = [(w.chat, json!([w.card])), (chat, Value::Null)];
    assert_eq!(cards_by_chat(&back), one_place);
    assert_eq!(back["sections"][1]["x"], 5.0, "where it stood");
    let unread = "SELECT count(*) FROM settings WHERE key LIKE 'canvas_layout_unread:%'";
    assert_eq!(w.env.db().value::<i64>(unread, []), 0);
}

#[tokio::test]
async fn a_terminal_put_free_while_its_chat_waits_stays_free() {
    let Alone { mut w, chat, .. } = alone().await;
    let mut of_chat = section(chat, 999);
    of_chat["windows"] =
        json!([{"id": 1, "number": 1, "cards": [{"terminal": 3}, {"terminal": 4}]}]);
    let laid = lay_out(&mut w.c, w.pid, json!({"sections": [of_chat]})).await;
    assert!(laid.is_ok(), "{laid:?}");
    let (wipe, _) = close(&mut w.c, w.pid, chat).await;
    let place = json!({"x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0});
    let free = json!({"free_cards": [{"terminal": 3, "place": place}]});
    layout(&mut w.c, w.pid).await;
    lay_out(&mut w.c, w.pid, free.clone()).await.unwrap();
    assert_eq!(layout(&mut w.c, w.pid).await, free);

    undo(&mut w.c, wipe).await;
    let back = layout(&mut w.c, w.pid).await;
    assert_eq!(back["free_cards"], free["free_cards"]);
    assert_eq!(cards_by_chat(&back), [(chat, json!([{"terminal": 4}]))]);
}

fn cut_from(seen: &Value, branch: i64) -> &Value {
    let branch = node(seen, branch);
    assert_eq!(branch["parent_id"], Value::Null);
    &branch["content"]["detached_from"]
}

#[tokio::test]
async fn a_closed_branch_comes_back_after_its_chat_was_cleared() {
    let mut w = world().await;
    let (of_branch, _) = close(&mut w.c, w.pid, w.branch).await;
    let mut other = listener(&w.env, w.pid).await;
    w.c.call("chat.clear", json!({"node_id": w.chat})).await;
    let told = told_until(&mut other, "chat_cleared").await;
    let of_the_branch = |e: &&Value| e["node"]["id"] == w.branch;
    assert_eq!(told.iter().find(of_the_branch), None, "nobody sees it");
    let cleared = seen(&mut w.c, w.pid).await;
    assert!(!ids(&cleared["node.list"], "id").contains(&w.branch));

    undo(&mut w.c, of_branch).await;
    let told = told_until(&mut other, "chat_wiped").await;
    assert_eq!(kinds(&told), ["chat_wiped"], "the clear changed no canvas");
    assert_eq!(told[0]["chats"], json!([w.branch]));
    let back = seen(&mut w.c, w.pid).await;
    assert_eq!(cut_from(&back, w.branch), w.chat);
    let stand = ids(&back["canvas.chats"]["chats"], "chat_id");
    assert!(stand.contains(&w.branch), "{stand:?}");
}

#[tokio::test]
async fn a_closed_branch_comes_back_after_its_chat_was_wiped() {
    for chat_first in [false, true] {
        let mut w = world().await;
        let before = seen(&mut w.c, w.pid).await;
        let (of_branch, _) = close(&mut w.c, w.pid, w.branch).await;
        let (of_chat, heir) = wipe(&mut w.c, w.chat).await;
        let mut order = [of_branch, of_chat];
        if chat_first {
            order.reverse();
        }
        undo(&mut w.c, order[0]).await;
        if !chat_first {
            let back = seen(&mut w.c, w.pid).await;
            assert_eq!(cut_from(&back, w.branch), heir);
        }
        undo(&mut w.c, order[1]).await;
        assert_eq!(seen(&mut w.c, w.pid).await, before);
    }

    let mut w = world().await;
    let (of_branch, _) = close(&mut w.c, w.pid, w.branch).await;
    let (of_chat, heir) = wipe(&mut w.c, w.chat).await;
    w.c.turn(heir, "new start").await;
    w.c.parked().await;
    undo(&mut w.c, of_branch).await;
    let back = seen(&mut w.c, w.pid).await;
    assert_eq!(cut_from(&back, w.branch), heir);
    let no =
        w.c.try_ask("chat.unwipe", json!({"wipe_id": of_chat}))
            .await;
    assert_eq!(no.unwrap_err().0, "bad_request");
}

#[tokio::test]
async fn a_closed_branch_waits_for_its_closed_chat() {
    let Alone { mut w, chat, reply } = alone().await;
    let draft = draft_below(&mut w.c, w.pid, reply).await;
    let (branch, _) = w.c.turn_with(draft, "another way", json!({})).await;
    w.c.parked().await;
    let before = seen(&mut w.c, w.pid).await;
    let (of_branch, _) = close(&mut w.c, w.pid, branch).await;
    let (of_chat, _) = close(&mut w.c, w.pid, chat).await;
    let closed = seen(&mut w.c, w.pid).await;
    let no =
        w.c.try_ask("chat.unwipe", json!({"wipe_id": of_branch}))
            .await;
    assert_eq!(
        no.unwrap_err(),
        ("bad_request".into(), NO_CHAT_ABOVE.into())
    );
    assert_eq!(seen(&mut w.c, w.pid).await, closed);
    undo(&mut w.c, of_chat).await;
    undo(&mut w.c, of_branch).await;
    assert_eq!(seen(&mut w.c, w.pid).await, before);
}

#[tokio::test]
async fn a_closed_window_is_erased() {
    let Alone { mut w, chat, .. } = alone().await;
    let (wipe, heir) = close(&mut w.c, w.pid, chat).await;
    let closed = seen(&mut w.c, w.pid).await;
    let stored = "SELECT count(*) FROM settings, json_each(value_json, '$.sections') s
        WHERE settings.key = 'canvas_layout' AND s.value ->> '$.root' = ?1";
    let on_canvas = "SELECT count(*) FROM canvas_chats WHERE chat_id = ?1";
    let place = |w: &World| [stored, on_canvas].map(|sql| w.env.db().value::<i64>(sql, [chat]));
    assert_eq!(place(&w), [1, 1]);

    a_day_goes_by(&mut w).await;
    assert_eq!(place(&w), [0, 0]);
    let undone = w.c.try_ask("chat.unwipe", json!({"wipe_id": wipe})).await;
    let erased = "The wiped chat cannot come back: it was erased for good.";
    assert_eq!(undone.unwrap_err(), ("bad_request".into(), erased.into()));
    for gone in [heir, chat] {
        let restored = w.c.ask("node.restore", json!({"node_id": gone})).await;
        assert_eq!(restored, json!([]));
    }
    assert_eq!(seen(&mut w.c, w.pid).await, closed);
    for file in ["clerse.db", "clerse.db-wal"] {
        let bytes = std::fs::read(w.env.dir.path().join("data").join(file)).unwrap();
        let mut all = bytes.windows(NAME.len());
        assert!(!all.any(|at| at == NAME.as_bytes()), "{NAME} in {file}");
    }
}
