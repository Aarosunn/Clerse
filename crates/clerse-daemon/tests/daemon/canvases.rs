use crate::harness::{Client, Env};
use crate::messages::from_another_chat;
use clerse_protocol::{CanvasFull, ErrorCode, Event, Node, Outcome};
use serde_json::{Value, json};
use std::collections::BTreeSet;

async fn on_canvas(c: &mut Client, pid: i64) -> BTreeSet<i64> {
    let canvas = c.call("canvas.chats", json!({"project_id": pid})).await;
    let chats = canvas["chats"].as_array().unwrap();
    chats
        .iter()
        .map(|c| c["chat_id"].as_i64().unwrap())
        .collect()
}

async fn show(c: &mut Client, pid: i64, chat: i64) {
    c.call("canvas.show", json!({"project_id": pid, "node_id": chat}))
        .await;
}

async fn moved(c: &mut Client, chat: i64, off: bool) {
    let is = |n: &Node| n.id == chat && n.content.off_canvas == off;
    c.wait_event(|e| matches!(e, Event::NodeUpdated { node } if is(node)))
        .await;
}

#[tokio::test]
async fn the_sixth_chat_sends_the_oldest_away_and_a_message_brings_it_back() {
    let env = Env::new("allow").await;
    let mut c = env.client().await;
    let (pid, first) = c.setup(&env.proj()).await;
    let mut chats = vec![first];
    for _ in 0..4 {
        chats.push(c.new_chat(pid).await);
    }
    let mut replies = vec![];
    for chat in &chats {
        replies.push(c.turn(*chat, "hi").await);
    }
    let mut other = env.client().await;
    show(&mut other, pid, chats[1]).await;

    let sixth = c.new_chat(pid).await;
    moved(&mut c, first, true).await;
    c.turn(sixth, "hi").await;
    show(&mut c, pid, sixth).await;
    c.start(replies[0], "are you there?").await.unwrap();
    moved(&mut c, first, false).await;
    moved(&mut c, chats[2], true).await;
    let left = [first, chats[1], chats[3], chats[4], sixth];
    assert_eq!(on_canvas(&mut c, pid).await, left.into());
}

#[tokio::test]
async fn a_message_to_a_chat_that_left_waits_while_the_five_work() {
    let env = Env::new("deny").await;
    let mut c = env.client().await;
    let (pid, first) = c.setup(&env.proj()).await;
    for n in 0..5 {
        let chat = c.new_chat(pid).await;
        c.start(chat, &n.to_string()).await.unwrap();
    }
    moved(&mut c, first, true).await;
    let before = on_canvas(&mut c, pid).await;

    let send = json!({"node_id": first, "prompt": "x"});
    let line = json!({"id": 900, "method": "turn.send", "params": send});
    let Outcome::Error(refused) = c.raw(&format!("{line}\n")).await.outcome else {
        panic!("it was sent")
    };
    assert_eq!(refused.code, ErrorCode::CanvasFull);
    let why = "the canvas is full: 5 work. Wait, or close a chat.";
    assert_eq!(refused.message, why);
    let full = CanvasFull {
        busy: 5,
        ..CanvasFull::default()
    };
    assert_eq!(refused.full, Some(full));
    let nodes: Value = c.call("node.list", json!({"project_id": pid})).await;
    let kept = nodes.as_array().unwrap().iter().find(|n| n["id"] == first);
    assert_eq!(kept.unwrap()["status"], "draft", "it can be sent again");
    let e = c
        .try_call("branch.create", json!({"project_id": pid}))
        .await;
    assert_eq!(e.unwrap_err().0, "canvas_full");
    assert_eq!(on_canvas(&mut c, pid).await, before);

    let set = |n: i64| json!({"scope": "global", "key": "max_canvas_chats", "value": n});
    for wrong in [0, 6] {
        let e = c.try_call("settings.set", set(wrong)).await;
        assert_eq!(e.unwrap_err().0, "bad_request");
    }
    c.call("settings.set", set(5)).await;
    let ends = *before.last().unwrap();
    c.call("turn.cancel", json!({"node_id": ends})).await;
    c.wait_event(|e| matches!(e, Event::Result { .. } | Event::Error { .. }))
        .await;
    c.start(first, "x").await.unwrap();
    assert_eq!(on_canvas(&mut c, pid).await.len(), 5);
}

const TOLD: &str = "canvas_chats_updated";

async fn five(env: &Env) -> (Client, i64, [i64; 5]) {
    let mut c = env.client().await;
    let (pid, first) = c.setup(&env.proj()).await;
    let mut chats = [first; 5];
    for chat in &mut chats[1..] {
        *chat = c.new_chat(pid).await;
    }
    (c, pid, chats)
}

async fn canvas(c: &mut Client, pid: i64) -> Value {
    c.ask("canvas.chats", json!({"project_id": pid})).await
}

async fn spots(c: &mut Client, pid: i64, chats: &[i64]) -> Vec<Value> {
    let canvas = canvas(c, pid).await;
    let on = canvas["chats"].as_array().unwrap();
    let spot = |chat: &i64| {
        let there = on.iter().find(|c| c["chat_id"] == *chat);
        there.map_or(json!("off"), |c| json!([c["number"], c["place"]]))
    };
    chats.iter().map(spot).collect()
}

fn five_spots() -> Vec<Value> {
    [[1, 1], [2, 2], [3, 3], [4, 4], [5, 0]]
        .map(|spot| json!(spot))
        .into()
}

#[tokio::test]
async fn a_send_swaps_with_the_middle() {
    let env = Env::new("allow").await;
    let (mut c, pid, chats) = five(&env).await;
    assert_eq!(spots(&mut c, pid, &chats).await, five_spots());

    let told = env.db().events(TOLD).len();
    let reply = c.turn(chats[1], "hi").await;
    let swapped = [[1, 1], [2, 0], [3, 3], [4, 4], [5, 2]].map(|spot| json!(spot));
    assert_eq!(spots(&mut c, pid, &chats).await, swapped);
    assert_eq!(env.db().events(TOLD).len(), told + 1);

    c.parked().await;
    let (sent, _) = c.turn_with(reply, "and in the middle", json!({})).await;
    assert_eq!(spots(&mut c, pid, &chats).await, swapped);

    c.parked().await;
    let first = c.turn(chats[0], "hi").await;
    let swapped = [[1, 0], [2, 1], [3, 3], [4, 4], [5, 2]].map(|spot| json!(spot));
    assert_eq!(spots(&mut c, pid, &chats).await, swapped);

    c.parked().await;
    c.resent(json!({"node_id": sent})).await;
    let back = [[1, 1], [2, 0], [3, 3], [4, 4], [5, 2]].map(|spot| json!(spot));
    assert_eq!(spots(&mut c, pid, &chats).await, back, "a retry is a send");

    c.parked().await;
    let waits = json!({"node_id": first, "text": "mine, from the inbox"});
    c.ask("message.post", waits).await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert_eq!(spots(&mut c, pid, &chats).await, swapped);
}

#[tokio::test]
async fn a_sixth_chat_takes_the_middle_and_the_number_that_became_free() {
    let env = Env::new("allow").await;
    let (mut c, pid, mut chats) = five(&env).await;
    let gone = std::mem::replace(&mut chats[0], c.new_chat(pid).await);
    let now = [[1, 0], [2, 2], [3, 3], [4, 4], [5, 1]].map(|spot| json!(spot));
    assert_eq!(spots(&mut c, pid, &chats).await, now);
    assert_eq!(spots(&mut c, pid, &[gone]).await, ["off"]);

    for chat in &chats[1..] {
        c.call("canvas.pin", json!({"node_id": chat, "pinned": true}))
            .await;
    }
    let was_in_the_middle = std::mem::replace(&mut chats[0], c.new_chat(pid).await);
    assert_eq!(spots(&mut c, pid, &chats).await, now, "nobody else moves");
    assert_eq!(spots(&mut c, pid, &[was_in_the_middle]).await, ["off"]);
}

#[tokio::test]
async fn a_look_changes_nothing() {
    let env = Env::new("allow").await;
    let (mut c, pid, chats) = five(&env).await;
    let before = canvas(&mut c, pid).await;
    let told = env.db().events(TOLD).len();
    for chat in [chats[0], chats[1]] {
        let look = json!({"project_id": pid, "node_id": chat});
        assert_eq!(c.ask("canvas.show", look).await, before);
    }
    assert_eq!(canvas(&mut c, pid).await, before);
    assert_eq!(env.db().events(TOLD).len(), told);

    let sixth = c.new_chat(pid).await;
    let of = [chats[0], chats[1], sixth];
    let left_again = [json!("off"), json!([2, 2]), json!([1, 0])];
    assert_eq!(spots(&mut c, pid, &of).await, left_again);
}

#[tokio::test]
async fn words_of_others_move_nothing() {
    let env = Env::new("allow").await;
    let (mut c, pid, chats) = five(&env).await;
    let before = canvas(&mut c, pid).await;
    let told = env.db().events(TOLD).len();
    from_another_chat(&env, chats[1], "not the user's");
    c.ask("message.go_on", json!({"node_id": chats[1]})).await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    assert_eq!(canvas(&mut c, pid).await, before);
    assert_eq!(env.db().events(TOLD).len(), told);

    for chat in [chats[4], chats[2]] {
        let close = json!({"node_id": chat, "off_canvas": true});
        c.call("chat.canvas", close).await;
    }
    from_another_chat(&env, chats[2], "not the user's");
    c.ask("message.go_on", json!({"node_id": chats[2]})).await;
    c.wait_event(|e| matches!(e, Event::Result { .. })).await;
    let mut now = five_spots();
    now[4] = json!("off");
    assert_eq!(
        spots(&mut c, pid, &chats).await,
        now,
        "back on a free arm, though the middle is empty"
    );
    let used = |canvas: &Value| {
        let on = canvas["chats"].as_array().unwrap().iter();
        let of = on.into_iter().find(|c| c["chat_id"] == chats[2]).unwrap();
        of["used_at"].clone()
    };
    assert_eq!(used(&canvas(&mut c, pid).await), used(&before));
}

#[tokio::test]
async fn an_archived_chat_frees_its_number_and_place() {
    let env = Env::new("allow").await;
    let (mut c, pid, chats) = five(&env).await;
    let told = env.db().events(TOLD).len();
    let state = |state: &str| json!({"node_id": chats[1], "state": state, "by": "owner"});
    c.call("chat.update", state("archived")).await;
    let mut now = five_spots();
    now[1] = json!("off");
    assert_eq!(spots(&mut c, pid, &chats).await, now);
    assert_eq!(env.db().events(TOLD).len(), told + 1);

    c.turn(chats[1], "it stays in the archive").await;
    assert_eq!(spots(&mut c, pid, &chats).await, now);
    assert_eq!(env.db().events(TOLD).len(), told + 1);

    c.call("chat.update", state("active")).await;
    let back = [[1, 1], [2, 0], [3, 3], [4, 4], [5, 2]].map(|spot| json!(spot));
    assert_eq!(spots(&mut c, pid, &chats).await, back);
}

#[tokio::test]
async fn a_canvas_from_before_keeps_five_at_the_first_start() {
    let mut env = Env::new("allow").await;
    let mut c = env.client().await;
    let project = json!({"path": env.proj()});
    let pid = c.call("project.add", project).await["id"].as_i64().unwrap();
    let old = "INSERT INTO nodes (project_id, role, status, content_json, created_at, updated_at)
               VALUES (?1, 'user', 'done', '{\"text\":\"old\"}', ?2, ?2)";
    let chats = [80, 70, 60, 50, 40, 30, 20, 10].map(|at| env.db().insert(old, [pid, at]));
    let [mut on, off] = [&chats[..5], &chats[5..]].map(<[i64]>::to_vec);
    let mut kept: Vec<_> = (1..=5).map(|n| json!([n, n - 1])).collect();
    for _ in 0..2 {
        env.restart().await;
        c = env.client().await;
        assert_eq!(spots(&mut c, pid, &on).await, kept);
        assert_eq!(spots(&mut c, pid, &off).await, ["off"; 3]);
    }
    let nodes = c.nodes(pid).await;
    let is_off = |n: &Node| (n.id, n.content.off_canvas, n.content.text == "old");
    let all = chats.map(|chat| (chat, off.contains(&chat), true));
    assert_eq!(
        nodes.iter().map(is_off).collect::<BTreeSet<_>>(),
        all.into()
    );

    let close = json!({"node_id": on.remove(0), "off_canvas": true});
    c.call("chat.canvas", close).await;
    kept.remove(0);
    env.restart().await;
    c = env.client().await;
    assert_eq!(spots(&mut c, pid, &on).await, kept, "an empty middle stays");
}

fn terminal(id: i64) -> Value {
    json!({ "terminal": id })
}

fn cards(id: i64, cards: &[Value]) -> Value {
    let mut window =
        json!({"id": id, "number": 1, "name": "", "empty": false, "minimised": false, "used": 0});
    if !cards.is_empty() {
        window["cards"] = json!(cards);
    }
    window
}

fn section(root: i64, windows: &[Value]) -> Value {
    json!({"root": root, "x": 0.0, "y": 0.0, "w": 900.0, "h": 600.0, "chat_w": 400.0,
        "col": {"leaf": "chat"}, "windows": windows})
}

fn stacked(root: i64, windows: &[Value], tabs: &[i64]) -> Value {
    let mut section = section(root, windows);
    section["stacks"] = json!([{"tabs": tabs, "shown": tabs[0]}]);
    section
}

fn place(w: f64) -> Value {
    json!({"x": -7.5, "y": 0.0, "w": w, "h": 200.0})
}

fn free(id: i64, tabs: &[Value]) -> Value {
    json!({"id": id, "place": place(300.0), "minimised": false, "shown": tabs[0]["id"],
        "tabs": tabs})
}

fn free_card(id: i64) -> Value {
    json!({"terminal": id, "place": place(300.0)})
}

struct Canvas {
    env: Env,
    c: Client,
    pid: i64,
    chat: i64,
}

impl Canvas {
    async fn new() -> Self {
        let env = Env::new("allow").await;
        let mut c = env.client().await;
        let (pid, chat) = c.setup(&env.proj()).await;
        Canvas { env, c, pid, chat }
    }

    async fn get(&mut self) -> Value {
        let of = json!({"project_id": self.pid});
        self.c.call("canvas.get", of).await
    }

    async fn takes(&mut self, layout: Value) {
        let set = json!({"project_id": self.pid, "layout": layout});
        let set = self.c.try_ask("canvas.set", set).await;
        assert!(set.is_ok(), "{layout}: {set:?}");
        assert_eq!(self.get().await, layout);
    }

    async fn refuses(&mut self, layout: Value, why: &str) {
        let before = self.get().await;
        let set = json!({"project_id": self.pid, "layout": layout});
        let Err((code, said)) = self.c.try_ask("canvas.set", set).await else {
            panic!("it was taken: {layout}")
        };
        assert_eq!(code, "bad_request", "{layout}: {said}");
        assert!(said.contains(why), "{layout}: {said}");
        assert_eq!(self.get().await, before);
    }
}

#[tokio::test]
async fn a_canvas_keeps_its_terminals_across_a_restart() {
    let mut w = Canvas::new().await;
    let mut in_section = cards(2, &[terminal(3), terminal(4)]);
    in_section["tree"] = json!({"split": {"dir": "row", "share": 0.5,
        "a": {"leaf": terminal(3)}, "b": {"leaf": terminal(4)}}});
    let windows = [cards(1, &[json!(3), json!(4)]), in_section];
    let layout = json!({"sections": [section(w.chat, &windows)],
        "free": [free(1, &[cards(1, &[terminal(5)]), cards(2, &[terminal(6)])])],
        "free_cards": [free_card(7)]});
    w.takes(layout.clone()).await;
    w.env.restart().await;
    w.c = w.env.client().await;
    assert_eq!(w.get().await, layout);
}

#[tokio::test]
async fn a_window_or_stack_of_views_and_terminals_is_refused() {
    let mut w = Canvas::new().await;
    let (views, terminals) = (cards(1, &[json!(3)]), cards(2, &[terminal(3)]));
    let chat = w.chat;
    let of = |section: Value| json!({ "sections": [section] });
    w.takes(of(section(chat, &[views.clone(), terminals.clone()])))
        .await;
    let more = cards(3, &[terminal(4)]);
    let stack = [views.clone(), terminals.clone(), more, cards(4, &[])];
    w.takes(of(stacked(chat, &stack, &[2, 3, 4]))).await;
    w.takes(of(stacked(chat, &stack, &[1, 4]))).await;

    let why = "Views or terminals";
    w.refuses(
        of(section(chat, &[cards(1, &[json!(3), terminal(4)])])),
        why,
    )
    .await;
    let mut tiled = views.clone();
    tiled["tree"] = json!({"leaf": terminal(4)});
    w.refuses(of(section(chat, &[tiled])), why).await;
    let mut left = terminals.clone();
    left["away"] = json!([{"tile": 4, "beside": [], "side": "left", "share": 0.5}]);
    w.refuses(of(section(chat, &[left])), why).await;
    w.refuses(of(stacked(chat, &stack, &[1, 2])), why).await;
    w.refuses(of(stacked(chat, &stack, &[3, 4, 1])), why).await;
    let mut by_hand = stack.clone();
    by_hand[3]["empty"] = json!(true);
    w.refuses(of(stacked(chat, &by_hand, &[2, 4])), why).await;
    let only = "only terminals";
    let free_view = free(1, std::slice::from_ref(&views));
    w.refuses(json!({"free": [free_view]}), only).await;
    let tabs = free(1, &[terminals, by_hand[3].clone()]);
    w.refuses(json!({"free": [tabs]}), only).await;
}

#[tokio::test]
async fn a_terminal_in_two_places_is_refused() {
    let mut w = Canvas::new().await;
    let window = |id, terminals: &[i64]| {
        let of: Vec<_> = terminals.iter().copied().map(terminal).collect();
        cards(id, &of)
    };
    let chat = w.chat;
    let both = json!({"sections": [section(chat, &[window(1, &[3]), cards(2, &[json!(3)])])],
        "free": [free(1, &[window(1, &[4])])], "free_cards": [free_card(5)]});
    w.takes(both).await;
    let in_section = section(chat, &[window(1, &[3])]);
    let free_window = free(1, &[window(1, &[3])]);
    for layout in [
        json!({"sections": [section(chat, &[window(1, &[3]), window(2, &[3])])]}),
        json!({"sections": [in_section, section(chat + 1, &[window(1, &[3])])]}),
        json!({"sections": [in_section], "free": [free_window]}),
        json!({"sections": [in_section], "free_cards": [free_card(3)]}),
        json!({"free": [free_window], "free_cards": [free_card(3)]}),
        json!({"free": [free_window, free(2, &[window(2, &[3])])]}),
        json!({"free": [free(1, &[window(1, &[3]), window(2, &[3])])]}),
        json!({"free": [free(1, &[window(1, &[3, 3])])]}),
        json!({"free_cards": [free_card(3), free_card(3)]}),
    ] {
        w.refuses(layout, "in one").await;
    }
}

#[tokio::test]
async fn places_and_numbers_of_free_terminals_have_the_limits_of_views() {
    let mut w = Canvas::new().await;
    let window = |id: i64| free(id, &[cards(id, &[terminal(id)])]);
    let layout = json!({"free": [window(1), window(65535)], "free_cards": [free_card(9)]});
    w.takes(layout.clone()).await;
    for (at, wrong, why) in [
        ("/free/0/place/x", json!(null), "invalid"),
        ("/free/0/place/w", json!(0.0), "finite"),
        ("/free/0/place/h", json!(-1.0), "finite"),
        ("/free_cards/0/place/y", json!(null), "invalid"),
        ("/free_cards/0/place/w", json!(-1.0), "finite"),
        ("/free_cards/0/place/h", json!(0.0), "finite"),
        ("/free/0/id", json!(0), "1 to 65535"),
        ("/free/1/id", json!(65536), "1 to 65535"),
        ("/free/1/id", json!(1), "once"),
        ("/free/0/tabs/0/id", json!(65536), "1 to 65535"),
        ("/free/1/tabs/0/id", json!(1), "once"),
        ("/free/0/shown", json!(2), "shows one"),
        ("/free/0/tabs/0/name", json!("n".repeat(81)), "80"),
        ("/free/0/tabs/0/name", json!("a\nb"), "control"),
    ] {
        let mut layout = layout.clone();
        *layout.pointer_mut(at).unwrap() = wrong;
        w.refuses(layout, why).await;
    }
    let many: Vec<_> = (1..=257).map(window).collect();
    w.refuses(json!({"free": many}), "at most 256").await;
    let many: Vec<_> = (1..=4097).map(free_card).collect();
    w.refuses(json!({"free_cards": many}), "at most 4096").await;
}
