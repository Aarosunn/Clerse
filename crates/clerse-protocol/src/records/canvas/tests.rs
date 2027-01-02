use super::CanvasLayout;
use crate::events::{Event, EventMsg};
use crate::records::PROTOCOL;
use serde_json::{Value, json};

const OLD: &str = concat!(
    r#"{"camera":{"x":-5.0,"y":3.0,"zoom":0.5},"selected":4,"sections":[{"root":1,"x":-4.0,"#,
    r#""y":8.5,"w":1800.0,"h":900.0,"chat_w":777.0,"col":{"leaf":"chat"},"tree":{"split":"#,
    r#"{"dir":"row","share":0.6,"a":{"leaf":{"branch":5}},"b":{"leaf":{"views":2}}}},"#,
    r#""widths":[{"tile":"chat","w":777.0},{"tile":{"views":2},"w":620.5}],"#,
    r#""away":[{"tile":{"agents":1},"beside":[],"side":"right","share":0.5,"#,
    r#""section":{"w":1500.0,"chat_w":860.0}}],"windows":[{"id":1,"number":1,"#,
    r#""name":"Notes","empty":false,"minimised":true,"used":3,"cards":[3,6],"#,
    r#""tree":{"leaf":3},"away":[{"tile":6,"beside":[3],"side":"bottom","share":0.5}]},"#,
    r#"{"id":2,"number":2,"name":"","empty":true,"minimised":false,"used":4}],"#,
    r#""stacks":[{"tabs":[1,2],"shown":2}]}]}"#,
);

const WITH_TERMINALS: &str = concat!(
    r#"{"sections":[{"root":1,"x":0.0,"y":0.0,"w":900.0,"h":600.0,"chat_w":400.0,"#,
    r#""col":{"leaf":"chat"},"windows":[{"id":1,"number":1,"name":"","empty":false,"#,
    r#""minimised":false,"used":1,"cards":[3],"tree":{"leaf":3}},"#,
    r#"{"id":2,"number":1,"name":"","empty":false,"minimised":false,"used":2,"#,
    r#""cards":[{"terminal":3},{"terminal":4}],"tree":{"leaf":{"terminal":3}},"#,
    r#""away":[{"tile":{"terminal":4},"beside":[{"terminal":3}],"side":"left","share":0.5}]}]}],"#,
    r#""free":[{"id":7,"place":{"x":1.0,"y":2.0,"w":300.0,"h":200.0},"minimised":true,"#,
    r#""shown":1,"tabs":[{"id":1,"number":2,"name":"Server","empty":false,"minimised":false,"#,
    r#""used":0,"cards":[{"terminal":5}]}]}],"#,
    r#""free_cards":[{"terminal":6,"place":{"x":-1.0,"y":0.0,"w":300.0,"h":200.0}}]}"#,
);

fn written_back(text: &str) -> String {
    match serde_json::from_str::<CanvasLayout>(text) {
        Ok(layout) => serde_json::to_string(&layout).unwrap(),
        Err(e) => format!("it does not read: {e}"),
    }
}

fn read(layout: Value) -> CanvasLayout {
    let layout = serde_json::from_value(layout);
    assert!(layout.is_ok(), "it does not read: {layout:?}");
    layout.unwrap()
}

fn section(root: i64, windows: &[&[Value]]) -> Value {
    let windows: Vec<_> = (windows.iter().enumerate())
        .map(|(i, cards)| json!({"id": i + 1, "cards": cards}))
        .collect();
    json!({"root": root, "x": 0.0, "y": 0.0, "w": 900.0, "h": 600.0, "chat_w": 400.0,
        "windows": windows})
}

fn terminal(id: i64) -> Value {
    json!({ "terminal": id })
}

fn free(id: i64, cards: &[Value]) -> Value {
    json!({"id": id, "place": {"x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0}, "minimised": false,
        "shown": id, "tabs": [{"id": id, "cards": cards}]})
}

fn free_card(id: i64) -> Value {
    json!({"terminal": id, "place": {"x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0}})
}

fn cards(layout: &CanvasLayout) -> Value {
    let all = |windows: &Value| -> Vec<Value> {
        let windows = windows.as_array().into_iter().flatten();
        let cards = windows.flat_map(|w| w["cards"].as_array().cloned().unwrap_or_default());
        cards.collect()
    };
    let v = serde_json::to_value(layout).unwrap();
    let of = |key: &str, windows: &str| -> Vec<Vec<Value>> {
        let places = v[key].as_array().into_iter().flatten();
        places.map(|p| all(&p[windows])).collect()
    };
    let free_cards = v["free_cards"].as_array().into_iter().flatten();
    let free_cards: Vec<_> = free_cards.map(|c| c["terminal"].clone()).collect();
    json!([of("sections", "windows"), of("free", "tabs"), free_cards])
}

#[test]
fn a_canvas_from_before_terminals_is_written_back_to_the_letter() {
    assert_eq!(written_back(OLD), OLD);
    assert_eq!(written_back("{}"), "{}");
}

#[test]
fn a_canvas_with_terminals_is_written_back_to_the_letter() {
    assert_eq!(written_back(WITH_TERMINALS), WITH_TERMINALS);
}

#[test]
fn view_3_and_terminal_3_both_stay() {
    for windows in [
        [&[json!(3)][..], &[terminal(3)]],
        [&[terminal(3)], &[json!(3)]],
    ] {
        let mut one = read(json!({"sections": [section(1, &windows)]}));
        let mut two =
            read(json!({"sections": [section(1, &windows[..1]), section(2, &windows[1..])]}));
        for layout in [&mut one, &mut two] {
            let before = layout.clone();
            layout.one_place(&[]);
            assert_eq!(*layout, before);
            layout.one_place(&[2]);
            assert_eq!(*layout, before);
        }
    }
    let mut free = read(json!({"sections": [section(1, &[&[json!(3)]])],
        "free_cards": [free_card(3)]}));
    let before = free.clone();
    free.one_place(&[]);
    assert_eq!(free, before);
}

#[test]
fn a_terminal_in_two_places_stays_in_one() {
    let (t, other) = (terminal(3), terminal(4));
    let in_section = |root| section(root, &[&[other.clone(), t.clone()]]);
    let sections =
        || read(json!({"sections": [section(1, &[&[t.clone()]]), section(2, &[&[t.clone()]])]}));
    let window =
        || read(json!({"sections": [in_section(1)], "free": [free(1, std::slice::from_ref(&t))]}));
    let card = || read(json!({"sections": [in_section(1)], "free_cards": [free_card(3)]}));
    let free_both =
        || read(json!({"free": [free(1, std::slice::from_ref(&t))], "free_cards": [free_card(3)]}));
    let free_windows = || {
        read(
            json!({"free": [free(1, std::slice::from_ref(&t)), free(2, std::slice::from_ref(&t))]}),
        )
    };
    let free_cards = || read(json!({"free_cards": [free_card(3), free_card(3)]}));
    let kept = |mut layout: CanvasLayout, first: &[i64]| {
        layout.one_place(first);
        cards(&layout)
    };
    assert_eq!(kept(sections(), &[]), json!([[[t], []], [], []]));
    assert_eq!(kept(sections(), &[2]), json!([[[], [t]], [], []]));
    assert_eq!(kept(window(), &[1]), json!([[[other, t]], [[]], []]));
    assert_eq!(kept(card(), &[1]), json!([[[other, t]], [], []]));
    assert_eq!(kept(window(), &[]), json!([[[other]], [[t]], []]));
    assert_eq!(kept(card(), &[]), json!([[[other]], [], [3]]));
    assert_eq!(kept(free_both(), &[]), json!([[], [[t]], []]));
    assert_eq!(kept(free_windows(), &[]), json!([[], [[t], []], []]));
    assert_eq!(kept(free_cards(), &[]), json!([[], [], [3]]));
}

#[test]
fn a_swap_of_chats_leaves_terminals_alone() {
    let ids = [terminal(1), terminal(2)];
    let layout = |root: i64, other: i64| {
        read(
            json!({"sections": [section(root, &[&ids]), section(other, &[])],
            "free": [free(1, &[terminal(3)]), free(2, &[terminal(4)])],
            "free_cards": [free_card(5)]}),
        )
    };
    let mut swapped = layout(1, 2);
    swapped.swap(1, 2);
    assert_eq!(swapped, layout(2, 1));
}

#[test]
fn what_happens_to_a_terminal_goes_over_the_wire() {
    let terminal = json!({"id": 3, "project_id": 2, "folder": "/a",
        "shell": "0f1e2d3c4b5a69788796a5b4c3d2e1f0", "state": "open", "busy": true,
        "opened_at": 5});
    for wire in [
        json!({"event": "terminal_updated", "terminal": terminal}),
        json!({"event": "terminal_closed", "project_id": 2, "terminal_id": 3}),
    ] {
        let event = serde_json::from_value::<Event>(wire.clone());
        assert!(event.is_ok(), "{event:?}");
        assert_eq!(serde_json::to_value(event.unwrap()).unwrap(), wire);
        let mut numbered = wire;
        numbered["n"] = json!(7);
        let msg: EventMsg = serde_json::from_value(numbered.clone()).unwrap();
        assert_eq!(serde_json::to_value(&msg).unwrap(), numbered);
    }
}

#[test]
fn an_app_that_cannot_read_a_terminal_has_another_protocol_number() {
    assert_eq!(PROTOCOL, 6);
    let doc = include_str!("../../../../../docs/spec/PROTOCOL.md");
    let why = "now 6: since 2027-01-02 a card on the canvas may be a terminal";
    assert!(doc.contains(why), "PROTOCOL.md should say why: {why}");
}
