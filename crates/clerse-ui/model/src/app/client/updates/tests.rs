mod stand_in;

use self::stand_in::{App, StandIn};
use crate::state::{LeftPopup, View};
use clerse_protocol::{Call, Event, NodeId, NodeStatus, Request, ServerMsg, ViewState};
use proptest::prelude::*;
use serde_json::json;

fn a_canvas(numbers: bool) -> App {
    let mut daemon = StandIn::new(numbers);
    daemon.says(1, 10, None, "first");
    daemon.says(1, 11, Some(10), "answer");
    daemon.says(2, 20, None, "on another canvas");
    daemon.aside(1, 5, "side");
    daemon.view(1, 7, "card");
    let mut app = App::on(daemon);
    app.settles();
    app.asked();
    app
}

fn reads_lists(asked: &[Call]) -> bool {
    asked.iter().any(|c| {
        matches!(
            c,
            Call::NodeList { .. }
                | Call::ViewList { .. }
                | Call::AsideList { .. }
                | Call::ProjectList {}
        )
    })
}

fn resumes(asked: &[Call]) -> usize {
    let is = |c: &&Call| matches!(c, Call::EventsResume { .. });
    asked.iter().filter(is).count()
}

fn comes_back(app: &mut App) -> Vec<Call> {
    app.connects();
    app.settles();
    app.asked()
}

fn is_as_if_opened_now(mut app: App) -> Result<(), TestCaseError> {
    let shown = app.shows();
    let open = app.live.model.project.unwrap();
    app.is_cut();
    let mut fresh = App::on(app.daemon);
    fresh.settles();
    if fresh.live.model.project != Some(open) {
        fresh.opens(open);
        fresh.settles();
    }
    prop_assert_eq!(shown, fresh.shows());
    Ok(())
}

#[test]
fn of_ten_changes_while_away_just_these_ten_come_in_order() {
    let mut app = a_canvas(true);
    app.is_cut();
    app.daemon.project(3, "renamed");
    app.daemon.collection(9, "work");
    for id in 12..16 {
        app.daemon.says(1, id, Some(id - 1), &format!("new {id}"));
    }
    app.daemon.aside(1, 5, "side, longer");
    app.daemon.aside(1, 6, "second");
    app.daemon.view(1, 8, "new card");
    app.daemon.drops_view(7);

    app.connects();
    while app.can_answer() {
        app.daemon.answers_one();
    }
    let asked = app.asked();
    assert!(!reads_lists(&asked), "{asked:?}");
    assert_eq!(resumes(&asked), 1, "{asked:?}");
    let before = app.live.model.nodes.len();
    let mut came = vec![];
    while app.daemon.waits_to_go_out() > 0 {
        app.takes_one();
        came.push(app.live.model.nodes.len() - before);
    }
    came.dedup();
    assert_eq!(came, [0, 1, 2, 3, 4], "one after the other");
    app.settles();
    assert!(!reads_lists(&app.asked()));
    is_as_if_opened_now(app).unwrap();
}

#[test]
fn an_event_that_comes_twice_counts_once() {
    let mut app = a_canvas(true);
    app.daemon.twice = true;
    for letter in ["a", "b", "b"] {
        app.daemon.writes(11, letter);
    }
    app.settles();
    assert_eq!(app.text(11), Some("answerabb"));

    app.daemon.twice = false;
    app.daemon.says(1, 11, Some(10), "changed");
    app.settles();
    let n = Some(app.daemon.n - 1);
    let mut node = app.daemon.kept.nodes[&11].clone();
    node.content.text = "as it was before".into();
    let mut late = clerse_protocol::EventMsg::from(Event::NodeUpdated { node });
    late.n = n;
    let late = ServerMsg::Event(Box::new(late));
    app.live
        .on_incoming(crate::app::client::Incoming::msg(late));
    assert_eq!(
        app.text(11),
        Some("changed"),
        "an older number changes nothing"
    );
}

#[test]
fn what_is_told_whole_and_then_goes_on_is_not_doubled() {
    let mut app = a_canvas(true);
    app.daemon.writes(11, " one");
    app.settles();
    app.is_cut();
    app.daemon.writes(11, " two");
    app.connects();
    app.daemon.answers_one();
    app.daemon.writes(11, " three");
    app.settles();
    assert_eq!(app.text(11), Some("answer one two three"));
    assert!(!reads_lists(&app.asked()));
}

#[test]
fn read_anew_is_obeyed() {
    for why in ["old", "other", "another machine"] {
        let mut app = a_canvas(true);
        app.is_cut();
        app.daemon.says(1, 11, Some(10), "changed");
        app.daemon.drops(20);
        match why {
            "old" => app.daemon.forgets_what_changed(),
            "other" => app.daemon.another_database(),
            _ => app.daemon.machine = 'b',
        }
        let asked = comes_back(&mut app);
        let asks_first = usize::from(why != "another machine");
        assert!(resumes(&asked) > asks_first, "{why}: {asked:?}");
        assert!(reads_lists(&asked), "{why}: {asked:?}");
        assert_eq!(app.text(11), Some("changed"), "{why}");

        app.is_cut();
        let asked = comes_back(&mut app);
        assert!(!reads_lists(&asked), "{why}, then a place again: {asked:?}");
        is_as_if_opened_now(app).unwrap();
    }
}

#[test]
fn a_canvas_with_too_many_changes_is_read_anew_alone() {
    let mut app = a_canvas(true);
    app.is_cut();
    app.daemon.says(1, 11, Some(10), "changed");
    app.daemon.collection(9, "work");
    app.daemon.too_many_on = Some(1);
    let asked = comes_back(&mut app);
    assert_eq!(resumes(&asked), 1, "{asked:?}");
    assert!(
        asked.contains(&Call::NodeList { project_id: 1 }),
        "{asked:?}"
    );
    assert!(!asked.contains(&Call::ProjectList {}), "{asked:?}");
    app.daemon.too_many_on = None;
    app.is_cut();
    assert!(!reads_lists(&comes_back(&mut app)));
    is_as_if_opened_now(app).unwrap();
}

#[test]
fn what_does_not_read_among_the_missed_has_all_read_anew() {
    let mut app = a_canvas(true);
    app.is_cut();
    app.daemon.says(1, 11, Some(10), "changed");
    app.daemon.view(1, 8, "new card");
    app.daemon.garbles = true;
    app.connects();
    app.settles();
    let asked = app.asked();
    assert!(asked.contains(&Call::ProjectList {}), "{asked:?}");
    assert!(
        asked.contains(&Call::NodeList { project_id: 1 }),
        "{asked:?}"
    );
    assert_eq!(app.text(11), Some("changed"));

    app.daemon.garbles = false;
    app.is_cut();
    assert!(!reads_lists(&comes_back(&mut app)));
    is_as_if_opened_now(app).unwrap();
}

#[test]
fn what_does_not_read_while_live_is_made_good_at_the_next_line() {
    let mut app = a_canvas(true);
    app.daemon.garbles = true;
    app.daemon.says(1, 11, Some(10), "changed");
    app.settles();
    app.daemon.garbles = false;
    app.daemon.says(1, 12, Some(11), "after it");
    app.settles();
    app.is_cut();
    assert!(reads_lists(&comes_back(&mut app)));
    is_as_if_opened_now(app).unwrap();
}

#[test]
fn a_list_that_was_refused_leaves_no_place() {
    let mut daemon = StandIn::new(true);
    daemon.says(1, 10, None, "first");
    daemon.aside(1, 5, "side");
    daemon.fails = Some(Call::AsideList { project_id: 1 });
    let mut app = App::on(daemon);
    app.settles();
    assert!(app.live.model.asides.is_empty());
    app.is_cut();
    app.daemon.fails = None;
    app.asked();
    let asked = comes_back(&mut app);
    assert!(
        asked.contains(&Call::AsideList { project_id: 1 }),
        "{asked:?}"
    );
    is_as_if_opened_now(app).unwrap();
}

#[test]
fn a_daemon_without_numbers_is_read_as_ever() {
    let mut app = a_canvas(false);
    app.is_cut();
    app.daemon.says(1, 12, Some(11), "new");
    let asked = comes_back(&mut app);
    assert_eq!(resumes(&asked), 0);
    for list in [
        Call::ProjectList {},
        Call::EventsSubscribe { project_id: 1 },
        Call::NodeList { project_id: 1 },
        Call::AsideList { project_id: 1 },
        Call::ViewList { project_id: 1 },
    ] {
        assert!(asked.contains(&list), "{list:?} in {asked:?}");
    }
    is_as_if_opened_now(app).unwrap();
}

#[test]
fn what_is_typed_and_shown_stays_through_a_reconnect() {
    let mut app = a_canvas(true);
    let m = &mut app.live.model;
    m.prompt.set("half typed");
    m.select(Some(11));
    m.left_popup = Some(LeftPopup::Views);
    let layout = m.layout.clone();
    app.is_cut();
    app.daemon.says(1, 12, Some(11), "new");
    app.daemon.says(1, 13, Some(12), "");
    app.daemon.writes(13, "a reply that runs");

    let asked = comes_back(&mut app);
    assert!(!reads_lists(&asked), "{asked:?}");
    let m = &app.live.model;
    assert_eq!(m.prompt.text, "half typed");
    assert_eq!(
        m.selected,
        Some(11),
        "a reply that was missed takes nothing over"
    );
    assert_eq!(m.left_popup, Some(LeftPopup::Views));
    assert_eq!(m.layout, layout);
    assert_eq!(app.text(13), Some("a reply that runs"));
}

#[test]
fn a_line_that_breaks_among_what_was_missed_gets_all_of_it_again() {
    let mut app = a_canvas(true);
    app.is_cut();
    for id in 12..18 {
        app.daemon.says(1, id, Some(id - 1), "new");
    }
    app.connects();
    while app.can_answer() {
        app.daemon.answers_one();
    }
    let first = app.asked();
    let resume = |of: &[Call]| (of.iter()).find(|c| resumes(&[(*c).clone()]) == 1).cloned();
    assert!(resume(&first).is_some(), "{first:?}");
    while app.live.model.nodes.len() < 5 {
        app.takes_one();
    }
    app.is_cut();
    app.connects();
    while app.can_answer() {
        app.daemon.answers_one();
    }
    let again = app.asked();
    assert_eq!(resume(&again), resume(&first), "the place did not move");
    app.settles();
    is_as_if_opened_now(app).unwrap();
}

#[test]
fn another_canvas_is_heard_by_a_resume_and_its_lists_are_read() {
    let mut app = a_canvas(true);
    app.opens(2);
    app.settles();
    let asked = app.asked();
    let hears = Call::EventsResume {
        project_id: Some(2),
        common: None,
        projects: vec![],
    };
    assert_eq!(asked.first(), Some(&hears), "{asked:?}");
    assert!(asked.contains(&Call::NodeList { project_id: 2 }));
    app.is_cut();
    app.daemon.says(2, 21, Some(20), "new");
    let asked = comes_back(&mut app);
    assert!(!reads_lists(&asked), "{asked:?}");
    assert_eq!(app.text(21), Some("new"));
}

#[test]
fn a_canvas_that_is_gone_is_left() {
    let mut app = a_canvas(true);
    app.is_cut();
    app.daemon.kept.projects.remove(&1);
    app.daemon.kept.nodes.retain(|_, n| n.project_id != 1);
    let asked = comes_back(&mut app);
    assert_eq!(
        resumes(&asked),
        2,
        "once for what it had, once for the next: {asked:?}"
    );
    assert_eq!(app.live.model.project, Some(2));
    assert_eq!(app.text(20), Some("on another canvas"));
}

fn opens_the_hub(app: &mut App) -> Vec<Call> {
    app.live.model.view = View::Menu;
    let calls = app.live.model.menu_refresh();
    app.live.send_all(calls);
    app.settles();
    app.asked()
}

fn hub_has_all(app: &App) -> Result<(), TestCaseError> {
    for (project, nodes) in &app.live.model.menu_nodes {
        let kept = app.daemon.kept.nodes.values().cloned();
        let mut kept: Vec<_> = kept.filter(|n| n.project_id == *project).collect();
        let mut nodes = nodes.clone();
        nodes.sort_by_key(|n| n.id);
        kept.sort_by_key(|n| n.id);
        prop_assert_eq!(nodes, kept);
    }
    Ok(())
}

#[test]
fn the_hub_reads_only_what_changed_on_the_other_canvases() {
    let mut app = a_canvas(true);
    opens_the_hub(&mut app);
    app.daemon.says(2, 21, Some(20), "new");
    app.daemon.says(2, 22, Some(21), "goes again");
    app.daemon.drops(22);
    let asked = opens_the_hub(&mut app);
    let whole = |c: &Call| matches!(c, Call::NodeList { .. });
    assert!(!asked.iter().any(whole), "{asked:?}");
    assert_eq!(app.live.model.menu_nodes[&2].len(), 2);
    hub_has_all(&app).unwrap();

    app.opens(2);
    app.settles();
    assert_eq!(app.text(21), Some("new"));
    app.asked();
    app.daemon
        .says(1, 12, Some(11), "on the canvas that was left");
    let asked = opens_the_hub(&mut app);
    assert!(!asked.iter().any(whole), "{asked:?}");
    hub_has_all(&app).unwrap();
}

#[test]
fn a_name_another_window_gave_on_a_closed_canvas_stays() {
    let mut app = a_canvas(true);
    app.opens(2);
    app.settles();
    opens_the_hub(&mut app);
    let named = json!({"id": 1, "method": "chat.update",
        "params": {"node_id": 10, "title": "Mine", "by": "owner"}});
    let named: Request = serde_json::from_value(named).unwrap();
    app.live.send_all(vec![named.call]);
    app.is_cut();
    let mut node = app.daemon.kept.nodes[&10].clone();
    node.content.title = Some("Theirs".into());
    node.content.title_by = Some(clerse_protocol::Author::Owner);
    app.daemon.node(node);
    comes_back(&mut app);
    let asked = opens_the_hub(&mut app);
    let names = |c: &Call| matches!(c, Call::ChatUpdate { .. });
    assert!(!asked.iter().any(names), "{asked:?}");
    let named = app.live.model.menu_nodes[&1].iter().find(|n| n.id == 10);
    assert_eq!(named.unwrap().content.title.as_deref(), Some("Theirs"));
}

#[test]
fn an_event_that_overtakes_a_list_comes_again_at_the_next_line() {
    let mut daemon = StandIn::new(true);
    daemon.says(1, 10, None, "first");
    daemon.says(1, 11, Some(10), "answer");
    let mut app = App::on(daemon);
    let nodes = Call::NodeList { project_id: 1 };
    while app.daemon.asked.last() != Some(&nodes) {
        while app.daemon.waits_to_go_out() > 0 {
            app.takes_one();
        }
        app.daemon.answers_one();
    }
    app.daemon.says(1, 11, Some(10), "changed");
    app.daemon.last_goes_first();
    app.settles();
    assert_eq!(app.text(11), Some("answer"), "the list was made before it");
    app.is_cut();
    comes_back(&mut app);
    assert_eq!(app.text(11), Some("changed"));
    is_as_if_opened_now(app).unwrap();
}

#[test]
fn large_lists_are_asked_one_after_the_other() {
    let mut app = a_canvas(true);
    app.is_cut();
    app.daemon.forgets_what_changed();
    app.connects();
    let mut seen = 0;
    while app.can_answer() || app.daemon.waits_to_go_out() > 0 {
        let open = app.live.conn.as_ref().unwrap().unanswered();
        let large = |c: &Call| matches!(c, Call::NodeList { .. } | Call::ViewList { .. });
        let large = open.filter(|(_, c)| large(c)).count();
        assert!(large <= 1, "{large} at once");
        seen += large;
        match app.daemon.waits_to_go_out() {
            0 => app.daemon.answers_one(),
            _ => app.takes_one(),
        }
    }
    assert!(seen > 0);
}

#[test]
fn a_changed_card_says_up_to_where_its_canvas_was_seen() {
    let mut app = a_canvas(true);
    app.is_cut();
    app.daemon.says(1, 12, Some(11), "new");
    comes_back(&mut app);
    let seen = Some(app.daemon.at());
    let item = app.daemon.kept.views[&7].item.clone();
    app.live.send_all(vec![crate::viewer::item_call(7, item)]);
    app.settles();
    let asked = app.asked();
    let told = asked.iter().find_map(|c| match c {
        Call::ViewUpdate { seen, .. } => Some(seen.clone()),
        _ => None,
    });
    assert_eq!(told, Some(seen));
}

#[test]
fn a_card_written_on_while_away_is_laid_over_the_cards_as_they_are() {
    let mut app = a_canvas(true);
    app.is_cut();
    app.live.model.wrote(7, "card, and mine");
    app.daemon.says(1, 12, Some(11), "new");
    let asked = comes_back(&mut app);
    let nodes = Call::NodeList { project_id: 1 };
    assert!(
        asked.contains(&Call::ViewList { project_id: 1 }),
        "{asked:?}"
    );
    assert!(!asked.contains(&nodes), "{asked:?}");
    assert_eq!(app.live.model.note_text(7), Some("card, and mine"));
}

#[test]
fn only_what_the_line_took_along_is_asked_for_again() {
    let mut app = a_canvas(true);
    let asks = |app: &mut App, tip| app.live.model.mode_request(tip);
    let known = asks(&mut app, 10).unwrap();
    app.live.send_all(vec![known]);
    app.settles();
    let lost = asks(&mut app, 11).unwrap();
    app.live.send_all(vec![lost]);
    app.is_cut();
    comes_back(&mut app);
    assert_eq!(asks(&mut app, 10), None);
    assert!(asks(&mut app, 11).is_some());
}

#[test]
fn what_lived_only_in_the_memory_of_a_daemon_ends_with_its_run() {
    for starts_again in [false, true] {
        let mut app = a_canvas(true);
        let asks = |app: &mut App| app.live.model.commands_request(11, 1);
        let commands = asks(&mut app).unwrap();
        app.live.send_all(vec![commands]);
        app.settles();
        app.is_cut();
        if starts_again {
            app.daemon.starts_again();
        }
        let asked = comes_back(&mut app);
        assert!(!reads_lists(&asked), "{asked:?}");
        assert_eq!(asks(&mut app).is_some(), starts_again);
    }
}

fn costs_of_a_reconnect(numbers: bool) -> (usize, usize) {
    let mut daemon = StandIn::new(numbers);
    let words = "what a reply of some length says. ".repeat(50);
    for chat in 0..200 {
        for at in 0..12 {
            let id = 1000 + chat * 100 + at;
            daemon.says(1, id, (at > 0).then_some(id - 1), &words);
        }
    }
    for id in 1..30 {
        daemon.aside(1, id, &words);
        daemon.view(1, id, &words);
    }
    let mut app = App::on(daemon);
    app.settles();
    app.is_cut();
    for id in 1011..1021 {
        app.daemon.says(1, id, Some(id - 1), "short");
    }
    app.daemon.bytes = 0;
    app.connects();
    let rounds = app.settles();
    assert_eq!(app.text(1020), Some("short"));
    (app.daemon.bytes, rounds)
}

#[test]
fn a_reconnect_costs_what_changed_not_what_there_is() {
    let (before, now) = (costs_of_a_reconnect(false), costs_of_a_reconnect(true));
    println!("bytes and round trips: {before:?} without numbers, {now:?} with them");
    assert!(now.0 * 100 < before.0, "{now:?}, and {before:?} without");
    assert!(now.1 <= before.1, "{now:?}, and {before:?} without");
}

#[derive(Debug, Clone)]
enum Step {
    Says(usize, String),
    Writes(usize, String),
    Ends(usize),
    Drops(usize),
    Aside(i64, String),
    Card(i64, String),
    DropsCard(i64),
    Renames(i64, String),
    Opens(i64),
    Hub,
    NamesChat(usize, String),
    Hides(usize),
    Answers,
    Takes(usize),
    Cut,
    StartsAgain,
    TooOld,
    AnotherDatabase,
}

fn step() -> impl Strategy<Value = Step> {
    let word = || "[a-z]{1,6}";
    prop_oneof![
        3 => (0..40usize, word()).prop_map(|(at, w)| Step::Says(at, w)),
        4 => (0..40usize, word()).prop_map(|(at, w)| Step::Writes(at, w)),
        1 => (0..40usize).prop_map(Step::Ends),
        1 => (0..40usize).prop_map(Step::Drops),
        1 => (1..4i64, word()).prop_map(|(id, w)| Step::Aside(id, w)),
        1 => (1..4i64, word()).prop_map(|(id, w)| Step::Card(id, w)),
        1 => (1..4i64).prop_map(Step::DropsCard),
        1 => (1..4i64, word()).prop_map(|(id, w)| Step::Renames(id, w)),
        1 => (1..4i64).prop_map(Step::Opens),
        1 => Just(Step::Hub),
        2 => (0..40usize, word()).prop_map(|(at, w)| Step::NamesChat(at, w)),
        2 => (0..3usize).prop_map(Step::Hides),
        8 => Just(Step::Answers),
        8 => (1..6usize).prop_map(Step::Takes),
        3 => Just(Step::Cut),
        1 => Just(Step::StartsAgain),
        1 => Just(Step::TooOld),
        1 => Just(Step::AnotherDatabase),
    ]
}

fn nth(app: &App, at: usize) -> Option<NodeId> {
    let ids: Vec<_> = app.daemon.kept.nodes.keys().copied().collect();
    (!ids.is_empty()).then(|| ids[at % ids.len()])
}

fn goes(app: &mut App, step: Step, next: &mut i64) {
    match step {
        Step::Says(at, text) => {
            *next += 1;
            let under = nth(app, at).filter(|_| at % 4 != 0);
            let project = under.map_or(1 + at as i64 % 3, |id| {
                app.daemon.kept.nodes[&id].project_id
            });
            app.daemon.says(project, *next, under, &text);
        }
        Step::Writes(at, text) => {
            if let Some(id) = nth(app, at) {
                app.daemon.writes(id, &text);
            }
        }
        Step::Ends(at) => {
            if let Some(id) = nth(app, at) {
                let mut node = app.daemon.kept.nodes[&id].clone();
                node.status = NodeStatus::Done;
                app.daemon.node(node);
            }
        }
        Step::Drops(at) => {
            if let Some(id) = nth(app, at) {
                app.daemon.drops(id);
            }
        }
        Step::Aside(id, text) => app.daemon.aside(1 + id % 3, id, &text),
        Step::Card(id, text) => app.daemon.view(1 + id % 3, id, &text),
        Step::DropsCard(id) => app.daemon.drops_view(id),
        Step::Renames(id, name) => app.daemon.project(id, &name),
        Step::Opens(id) if app.is_connected() && app.live.model.loaded => app.opens(id),
        Step::Hub if app.is_connected() => {
            app.live.model.view = View::Menu;
            let calls = app.live.model.menu_refresh();
            app.live.send_all(calls);
        }
        Step::Opens(_) | Step::Hub => {}
        Step::NamesChat(at, name) => {
            let nodes = &app.live.model.nodes;
            let chats: Vec<_> = nodes.iter().filter(|n| n.parent_id.is_none()).collect();
            if let Some(chat) = (!chats.is_empty()).then(|| chats[at % chats.len()].id) {
                let named = json!({"id": 1, "method": "chat.update",
                    "params": {"node_id": chat, "title": name, "by": "owner"}});
                let named: Request = serde_json::from_value(named).unwrap();
                app.live.send_all(vec![named.call]);
            }
        }
        Step::Hides(at) => {
            if let Some(id) = app.live.model.views.get(at).map(|v| v.id) {
                let hides = Call::ViewUpdate {
                    view_id: id,
                    state: Some(ViewState::Minimised),
                    item: None,
                    linked_id: None,
                    unlink: false,
                    place: None,
                    tile: false,
                    seen: None,
                };
                app.live.model.show_views(std::slice::from_ref(&hides));
                app.live.send_all(vec![hides]);
            }
        }
        Step::Answers if !app.is_connected() => app.connects(),
        Step::Answers if app.can_answer() => app.daemon.answers_one(),
        Step::Answers => {}
        Step::Takes(many) => {
            for _ in 0..many.min(app.daemon.waits_to_go_out()) {
                app.takes_one();
            }
        }
        Step::Cut | Step::StartsAgain | Step::TooOld | Step::AnotherDatabase => {
            if app.is_connected() {
                app.is_cut();
            }
            match step {
                Step::StartsAgain => app.daemon.starts_again(),
                Step::TooOld => app.daemon.forgets_what_changed(),
                Step::AnotherDatabase => app.daemon.another_database(),
                _ => {}
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..Default::default() })]

    #[test]
    fn a_line_cut_anywhere_ends_as_one_never_cut(steps in prop::collection::vec(step(), 1..60)) {
        let mut app = a_canvas(true);
        let mut next = 100;
        for step in steps {
            goes(&mut app, step, &mut next);
        }
        if !app.is_connected() {
            app.connects();
        }
        app.settles();
        app.is_cut();
        app.asked();
        let mut asked = comes_back(&mut app);
        let open = app.live.model.project.unwrap();
        let of_another = |c: &Call| matches!(c, Call::NodeList { project_id } if *project_id != open);
        asked.retain(|c| !of_another(c));
        prop_assert!(!reads_lists(&asked), "a place after all is read: {asked:?}");
        opens_the_hub(&mut app);
        hub_has_all(&app)?;
        is_as_if_opened_now(app)?;
    }
}
