use super::*;
use crate::fixtures::accounts;

fn controls() -> Controls {
    let mut c = Controls::default();
    c.set_accounts(&accounts());
    c
}

fn own(label: &str) -> Own {
    let first = accounts().into_iter().next().unwrap();
    let id = first.models.into_iter().find(|m| m.name == label);
    Own {
        model: id.map(|m| m.id),
        ..Own::first(label)
    }
}

fn open(c: &mut Controls, win: WinId, label: &str) {
    c.apply(c.hit(Hit::Model, win, own(label)));
    assert_eq!(c.open, Some((Menu::Model, win)));
}

fn key(c: &mut Controls, k: &str) {
    c.apply(popover_key(k).unwrap());
}

fn keys(c: &mut Controls, ks: &str) {
    ks.split(' ').for_each(|k| key(c, k));
}

fn at(c: &Controls) -> (usize, PickAt) {
    let v = c.picker().expect("the picker is open");
    (v.shown, v.cursor)
}

fn picked(account: i64, model: &str, effort: Option<&str>) -> TurnOptions {
    TurnOptions {
        account_id: Some(account),
        model: Some(model.into()),
        effort: effort.map(Into::into),
    }
}

use PickAt::{Account as Acct, Effort, Level, Model as Mod};

#[test]
fn the_picker_opens_on_the_chats_model_and_a_pick_is_that_chats_alone() {
    let mut c = controls();
    assert_eq!(c.model_label(1, own("Opus 5.5")), "Opus 5.5");
    open(&mut c, 1, "Opus 5.5");
    assert_eq!(at(&c), (0, Mod(1)));
    let v = c.composer(1, own("Opus 5.5")).picker.unwrap();
    assert_eq!((v.rows.account, v.rows.model), (Some(0), Some(1)));
    assert_eq!(c.composer(2, own("Opus 5.5")).picker, None);
    keys(&mut c, "j j enter");
    assert_eq!(c.open, None);
    assert_eq!(c.options(1), picked(1, "haiku", None));
    assert_eq!(c.model_label(1, own("Opus 5.5")), "Haiku 5.5");
    assert_eq!(
        c.options(2),
        TurnOptions::default(),
        "untouched sends nothing"
    );
    open(&mut c, 2, "Model");
    assert_eq!(at(&c), (0, Mod(0)));
    c.apply(UiAction::PickRow(Mod(2)));
    assert_eq!(c.model_label(2, own("Model")), "Sonnet 5.5");
    open(&mut c, 2, "Model");
    c.apply(c.hit(Hit::Model, 2, own("Model")));
    assert_eq!((c.open, c.composer(2, own("")).picker), (None, None));
}

#[test]
fn a_click_on_an_account_shows_its_models_and_chooses_nothing() {
    let mut c = controls();
    open(&mut c, 1, "Opus 5.5");
    c.apply(UiAction::Point(Acct(1)));
    assert_eq!(
        at(&c),
        (0, Mod(1)),
        "the pointer over an account does nothing"
    );
    c.apply(UiAction::PickRow(Acct(1)));
    assert_eq!(at(&c), (1, Acct(1)));
    assert_eq!(c.options(1), TurnOptions::default());
    let rows = c.picker().unwrap().rows;
    assert_eq!((rows.account, rows.model), (Some(0), Some(1)));
    c.apply(UiAction::PickRow(Mod(1)));
    assert_eq!(c.options(1), picked(2, "opus", None));
    let label = "Opus 5.5 \u{b7} Claude 2";
    assert_eq!(c.model_label(1, own("Opus 5.5")), label);
    open(&mut c, 1, "Opus 5.5");
    assert_eq!(at(&c), (1, Mod(1)), "opens on its own account");
}

#[test]
fn an_untouched_chat_of_a_later_account_finds_its_row_by_its_model() {
    let mut c = controls();
    let own = Own {
        account: 2,
        label: "Opus 5.5 \u{b7} Claude 2".into(),
        model: Some("opus".into()),
    };
    c.apply(c.hit(Hit::Model, 1, own.clone()));
    assert_eq!(at(&c), (1, Mod(1)));
    let inherited = TurnOptions {
        account_id: Some(2),
        ..Default::default()
    };
    c.seed(1, inherited);
    assert_eq!(c.model_label(1, own.clone()), own.label);
    c.seed(3, picked(2, "opus", None));
    let mut renamed = accounts();
    renamed[1].name = "Work".into();
    c.set_accounts(&renamed);
    assert_eq!(c.model_label(3, own), "Opus 5.5 \u{b7} Work");
}

#[test]
fn two_models_of_one_name_open_on_the_chats_own() {
    let mut list = accounts();
    list[0].models[3].name = "Opus 5.5".into();
    let mut c = Controls::default();
    c.set_accounts(&list);
    let haiku = Own {
        model: Some("haiku".into()),
        ..Own::first("Opus 5.5")
    };
    c.apply(c.hit(Hit::Model, 1, haiku));
    assert_eq!(at(&c), (0, Mod(3)));
}

#[test]
fn a_model_the_cli_names_in_full_opens_on_its_row() {
    let mut c = controls();
    let full = Own {
        model: Some("claude-sonnet-5-5".into()),
        ..Own::first("Sonnet 5.5")
    };
    c.apply(c.hit(Hit::Model, 1, full));
    assert_eq!(at(&c), (0, Mod(2)));
}

#[test]
fn the_rows_are_the_same_for_every_account_shown_and_the_levels_the_own_models() {
    let mut c = controls();
    open(&mut c, 1, "Opus 5.5");
    let rows = c.picker().unwrap().rows;
    let five = ["Low", "Medium", "High", "Extra high", "Max"];
    for i in 0..4 {
        c.apply(UiAction::PickRow(Acct(i)));
        let v = c.picker().unwrap();
        assert!(
            std::sync::Arc::ptr_eq(&v.rows, &rows),
            "nothing is made again"
        );
        assert_eq!(v.rows.levels, five.map(gpui::SharedString::from));
    }
    assert_eq!((rows.level_rows, rows.effort.as_ref()), (5, "default"));
    c.apply(UiAction::PickRow(Mod(0)));
    open(&mut c, 1, "Opus 5.5");
    let rows = c.picker().unwrap().rows;
    assert_eq!((rows.levels.len(), rows.level_rows), (4, 5));
}

#[test]
fn an_effort_the_new_model_lacks_becomes_its_highest() {
    let mut c = controls();
    open(&mut c, 1, "Opus 5.5");
    c.apply(UiAction::PickRow(Level(4)));
    assert_eq!(c.open, None);
    let max = TurnOptions {
        effort: Some("max".into()),
        ..Default::default()
    };
    assert_eq!(c.options(1), max, "the model is untouched");
    assert_eq!(c.model_label(1, own("Opus 5.5")), "Opus 5.5");
    open(&mut c, 1, "Opus 5.5");
    c.apply(UiAction::PickRow(Acct(3)));
    c.apply(UiAction::PickRow(Mod(0)));
    assert_eq!(c.options(1), picked(4, "gpt-5.6-sol", Some("xhigh")));
    assert_eq!(c.composer(1, own("")).effort.as_deref(), Some("Extra high"));
}

#[test]
fn a_model_without_levels_sends_none_and_effort_cannot_be_entered() {
    let mut list = accounts();
    list[3].models[0].efforts.clear();
    let mut c = Controls::default();
    c.set_accounts(&list);
    c.seed(1, picked(1, "opus", Some("high")));
    open(&mut c, 1, "x");
    c.apply(UiAction::PickRow(Acct(3)));
    c.apply(UiAction::PickRow(Mod(0)));
    assert_eq!(c.options(1), picked(4, "gpt-5.6-sol", None));
    open(&mut c, 1, "x");
    c.apply(UiAction::PickRow(Effort));
    assert_eq!(at(&c), (3, Effort));
    key(&mut c, "l");
    assert_eq!(at(&c), (3, Effort));
}

#[test]
fn a_chat_on_an_older_model_keeps_it_and_no_row_offers_it() {
    let mut list = accounts();
    list[0].older_models = vec![clerse_protocol::Model {
        id: "claude-opus-4-6".into(),
        name: "Opus 4.6".into(),
        efforts: vec!["low".into(), "max".into()],
    }];
    let mut c = Controls::default();
    c.set_accounts(&list);
    let own = |label: &str| Own {
        model: Some("claude-opus-4-6".into()),
        ..Own::first(label)
    };
    let open = |c: &mut Controls, win, label: &str| {
        c.apply(c.hit(Hit::Model, win, own(label)));
        assert_eq!(c.open, Some((Menu::Model, win)));
    };
    for choice in [None, Some(picked(1, "claude-opus-4-6", None))] {
        if let Some(choice) = choice {
            c.seed(1, choice);
        }
        assert_eq!(c.model_label(1, own("Opus 4.6")), "Opus 4.6");
        open(&mut c, 1, "Opus 4.6");
        let rows = c.picker().unwrap().rows;
        assert_eq!(rows.accounts[0].models.len(), 4);
        assert_eq!((rows.account, rows.model), (Some(0), None));
        assert_eq!(rows.levels, ["Low", "Max"], "its own levels");
        key(&mut c, "escape");
    }
    open(&mut c, 1, "Opus 4.6");
    c.apply(UiAction::PickRow(Effort));
    c.apply(UiAction::PickRow(Level(1)));
    assert_eq!(c.options(1), picked(1, "claude-opus-4-6", Some("max")));
}

#[test]
fn an_account_whose_models_are_not_known_can_be_picked() {
    let mut list = accounts();
    list[3].models.clear();
    let mut c = Controls::default();
    c.set_accounts(&list);
    open(&mut c, 1, "Opus 5.5");
    let rows = c.picker().unwrap().rows;
    assert_eq!(rows.accounts[3].models, ["Default"]);
    c.apply(UiAction::PickRow(Acct(3)));
    c.apply(UiAction::PickRow(Mod(0)));
    let codex = TurnOptions {
        account_id: Some(4),
        ..Default::default()
    };
    assert_eq!(c.options(1), codex);
    assert_eq!(c.model_label(1, own("Opus 5.5")), "Codex");
}

#[test]
fn a_chat_whose_account_has_no_list_yet_has_its_own_model_ticked() {
    let mut list = accounts();
    list[3].models.clear();
    let mut c = Controls::default();
    c.set_accounts(&list);
    let on_codex = |label: &str, model: Option<&str>| Own {
        account: list[3].id,
        label: label.into(),
        model: model.map(Into::into),
    };
    let row = |c: &mut Controls, own: Own| {
        c.apply(c.hit(Hit::Model, 1, own));
        let rows = c.picker().unwrap().rows;
        assert_eq!((rows.account, rows.model), (Some(3), Some(0)));
        let names = rows.accounts[3].models.clone();
        key(c, "escape");
        names
    };
    assert_eq!(
        row(&mut c, on_codex("gpt-6.2-sol", Some("gpt-6.2-sol"))),
        ["gpt-6.2-sol"]
    );
    let unknown = on_codex(&list[3].name, None);
    assert_eq!(row(&mut c, unknown), ["Default"], "a new chat");
    c.seed(1, picked(4, "gpt-6.3-astra", None));
    assert_eq!(
        row(&mut c, on_codex("gpt-6.2-sol", Some("gpt-6.2-sol"))),
        ["gpt-6.3-astra"]
    );
    c.apply(c.hit(Hit::Model, 1, on_codex("gpt-6.2-sol", Some("gpt-6.2-sol"))));
    c.apply(UiAction::PickRow(Mod(0)));
    assert_eq!(c.options(1), picked(4, "gpt-6.3-astra", None));
    let full = accounts();
    let last = full[3].models.len() - 1;
    c.seed(2, picked(4, &full[3].models[last].id, None));
    c.apply(c.hit(Hit::Model, 2, on_codex("gpt-6.2-sol", Some("gpt-6.2-sol"))));
    c.set_accounts(&full);
    let view = c.picker().unwrap();
    assert!(last > 0 && view.rows.model == Some(0));
    assert_eq!(view.cursor, Mod(0));
    let name = |m: usize| full[3].models[m].name.clone();
    assert_eq!(view.rows.accounts[3].models, [name(last), name(0)]);
    c.apply(UiAction::PickRow(Mod(0)));
    assert_eq!(c.options(2), picked(4, &full[3].models[last].id, None));
    c.apply(c.hit(Hit::Model, 2, on_codex("gpt-6.2-sol", Some("gpt-6.2-sol"))));
    let rows = c.picker().unwrap().rows;
    assert_eq!(rows.accounts[3].models, [name(0), name(last)]);
    assert_eq!(rows.model, Some(last));
}

fn before_the_cli_names_them() -> Vec<clerse_protocol::Account> {
    let mut list = accounts();
    for m in &mut list[0].models {
        m.name = m.name.split(' ').next().unwrap().into();
    }
    list
}

fn open_before_the_names(levels: bool) -> Controls {
    let mut c = Controls::default();
    c.set_accounts(&before_the_cli_names_them());
    let own = Own {
        model: Some("claude-haiku-5-5-20251001".into()),
        ..Own::first("Haiku 5.5")
    };
    let win = 1;
    c.apply(UiAction::TogglePicker { win, own, levels });
    c
}

#[test]
fn an_open_picker_lights_the_chats_model_when_the_list_arrives() {
    let mut c = open_before_the_names(false);
    c.apply(UiAction::Point(Acct(1)));
    c.set_accounts(&accounts());
    let view = c.picker().unwrap();
    assert_eq!((view.rows.account, view.rows.model), (Some(0), Some(3)));
    assert_eq!((view.shown, view.cursor), (0, Mod(3)));
    key(&mut c, "enter");
    assert_eq!(c.options(1), picked(1, "haiku", None));
}

#[test]
fn a_mark_the_user_moved_stays_when_the_list_arrives() {
    let moves: [(UiAction, PickAt); 4] = [
        (UiAction::Point(Mod(0)), Mod(0)),
        (UiAction::Move(1), Mod(1)),
        (UiAction::Side(-1), Acct(0)),
        (UiAction::PickRow(Acct(0)), Acct(0)),
    ];
    for (moved, want) in moves {
        let mut c = open_before_the_names(false);
        c.apply(moved);
        c.set_accounts(&accounts());
        assert_eq!(at(&c), (0, want));
    }
    let mut c = open_before_the_names(true);
    key(&mut c, "escape");
    c.set_accounts(&accounts());
    assert_eq!(at(&c), (0, Effort), "out of the levels");
}

#[test]
fn a_key_that_moves_nothing_leaves_the_mark_to_the_chats_model() {
    let mut c = open_before_the_names(false);
    key(&mut c, "right");
    c.set_accounts(&accounts());
    assert_eq!(at(&c), (0, Mod(3)));
}

#[test]
fn the_levels_of_a_list_that_arrives_open_on_the_chats_or_the_usual() {
    let mut unknown = accounts();
    unknown[3].models.clear();
    for (effort, want) in [(Some("medium"), 1), (None, 2)] {
        let open = |levels: bool| {
            let mut c = Controls::default();
            c.set_accounts(&unknown);
            c.seed(1, picked(4, "gpt-5.6-sol", effort));
            let (win, own) = (1, own(""));
            c.apply(UiAction::TogglePicker { win, own, levels });
            c
        };
        let mut c = open(true);
        assert_eq!(at(&c), (3, Effort));
        c.set_accounts(&accounts());
        assert_eq!(at(&c), (3, Level(want)));
        let mut c = open(false);
        key(&mut c, "down");
        c.set_accounts(&accounts());
        assert_eq!(at(&c), (3, Effort));
        key(&mut c, "enter");
        assert_eq!(at(&c), (3, Level(want)));
    }
}

#[test]
fn no_row_of_an_open_picker_moves_when_the_accounts_change() {
    let mut c = controls();
    c.seed(1, picked(1, "opus", Some("xhigh")));
    open(&mut c, 1, "Opus 5.5");
    c.apply(UiAction::Point(Mod(2)));
    let mut list = accounts();
    let named = |id: &str, name: &str| clerse_protocol::Model {
        id: id.into(),
        name: name.into(),
        efforts: ["low", "medium", "high", "max"].map(Into::into).into(),
    };
    list[0].models = vec![
        named("opus", "Opus 5.6"),
        named("new", "New"),
        named("sonnet", "Sonnet 5.6"),
        named("fable", "Fable 5.3"),
    ];
    list.reverse();
    c.set_accounts(&list);
    let view = c.picker().unwrap();
    let names: Vec<_> = view.rows.accounts.iter().map(|a| a.name.clone()).collect();
    assert_eq!(names, ["Claude", "Claude 2", "Antigravity", "Codex"]);
    let models = ["Fable 5.3", "Opus 5.6", "Sonnet 5.6", "Haiku 5.5", "New"];
    assert_eq!(view.rows.accounts[0].models, models);
    assert_eq!((view.shown, view.cursor), (0, Mod(2)));
    assert_eq!(view.rows.model_rows, 4, "the box is as big");
    let levels = ["Low", "Medium", "High", "Extra high", "Max"];
    assert_eq!(view.rows.levels, levels);
    let mut other = c.clone();
    other.apply(UiAction::PickRow(Mod(2)));
    assert_eq!(other.options(1), picked(1, "sonnet", Some("max")));
    c.apply(UiAction::PickRow(Level(3)));
    assert_eq!(c.options(1), picked(1, "opus", Some("max")));
}

#[test]
fn the_keys_go_round_a_column_and_step_between_the_three() {
    let mut c = controls();
    open(&mut c, 1, "Fable 5.2");
    let mut go = |ks: &str, want| {
        keys(&mut c, ks);
        assert_eq!(at(&c), want, "after {ks}");
    };
    go("k", (0, Effort));
    go("j", (0, Mod(0)));
    go("l", (0, Mod(0)));
    go("h", (0, Acct(0)));
    go("h", (0, Acct(0)));
    go("k", (3, Acct(3)));
    go("j", (0, Acct(0)));
    go("j j", (2, Acct(2)));
    go("enter", (2, Mod(0)));
    go("up", (2, Effort));
    go("left", (2, Acct(2)));
    go("right", (2, Mod(0)));
    go("j j", (2, Effort));
    go("enter", (2, Level(2)));
    go("j j j", (2, Level(0)));
    go("k", (2, Level(4)));
    go("h", (2, Effort));
    go("l", (2, Level(4)));
    go("escape", (2, Effort));
    key(&mut c, "escape");
    assert_eq!(c.open, None);
    assert_eq!(c.options(1), TurnOptions::default());
    assert_eq!(popover_key("x"), None, "other keys are swallowed");
}

#[test]
fn the_pointer_moves_the_cursor_over_models_effort_and_levels() {
    let mut c = controls();
    open(&mut c, 1, "Fable 5.2");
    for to in [Mod(2), Effort, Level(3)] {
        c.apply(UiAction::Point(to));
        assert_eq!(at(&c), (0, to));
    }
    assert_eq!(c.options(1), TurnOptions::default());
}

#[test]
fn an_open_picker_follows_its_rows_when_the_accounts_change() {
    let mut c = controls();
    open(&mut c, 1, "Opus 5.5");
    c.apply(UiAction::PickRow(Acct(1)));
    c.apply(UiAction::Point(Mod(2)));
    let mut list = accounts();
    let mut first = list[1].models[0].clone();
    first.id = "new".into();
    list[1].models.insert(0, first);
    list.insert(0, crate::fixtures::account(9, "Other"));
    c.set_accounts(&list);
    assert_eq!(at(&c), (1, Mod(2)));
    list.remove(2);
    c.set_accounts(&list);
    assert_eq!(at(&c), (0, Mod(2)));
    c.set_accounts(&[]);
    assert_eq!(c.open, None);
    c.apply(c.hit(Hit::Model, 1, own("Opus 5.5")));
    assert_eq!(c.open, None);
}

#[test]
fn picking_what_a_chat_runs_on_already_changes_nothing_for_its_cache() {
    let mut c = controls();
    let own = own("Opus 5.5");
    let before = c.now(1, &own);
    open(&mut c, 1, "Opus 5.5");
    assert_eq!(c.picking(), Some((1, &own)));
    c.apply(UiAction::PickRow(Mod(1)));
    assert_eq!(c.now(1, &own), before);
    open(&mut c, 1, "Opus 5.5");
    c.apply(UiAction::PickRow(Acct(1)));
    c.apply(UiAction::PickRow(Mod(1)));
    assert_ne!(c.now(1, &own), before);
}

#[test]
fn a_fork_is_seeded_once_and_a_model_that_is_gone_shows_as_its_id() {
    let mut c = controls();
    let inherited = picked(1, "opus", Some("low"));
    c.seed(2, inherited.clone());
    assert_eq!(c.options(2), inherited);
    assert_eq!(c.model_label(2, own("x")), "Opus 5.5");
    c.seed(2, picked(1, "haiku", None));
    assert_eq!(c.options(2), inherited, "it has a choice");
    c.seed(3, TurnOptions::default());
    assert!(!c.chosen(3));
    c.seed(4, picked(4, "gpt-4", None));
    assert_eq!(c.model_label(4, own("x")), "gpt-4");
    assert_eq!(c.options(4), picked(4, "gpt-4", None), "and is still sent");
}

fn after(c: &mut Controls, tip: NodeId, chat: TurnOptions) -> TurnOptions {
    c.follow(1, tip, || chat);
    c.options(1)
}

#[test]
fn a_picked_level_stays_while_the_model_follows_the_chat() {
    let mut c = controls();
    after(&mut c, 2, picked(1, "opus", Some("low")));
    c.apply(UiAction::TogglePicker {
        win: 1,
        own: own("Opus 5.5"),
        levels: true,
    });
    c.apply(UiAction::PickRow(Level(2)));
    c.picked(1, Some(2));
    let level = c.options(1).effort.unwrap();
    assert_ne!(level, "low");
    let sonnet = picked(1, "sonnet", Some("low"));
    assert_eq!(after(&mut c, 4, sonnet), picked(1, "sonnet", Some(&level)));
    after(&mut c, 6, picked(1, "opus", Some(&level)));
    let next = after(&mut c, 8, picked(1, "opus", Some("low")));
    assert_eq!(next, picked(1, "opus", Some(&level)));
}

#[test]
fn the_effort_of_a_chat_stays_while_the_models_are_not_known() {
    let mut list = accounts();
    let models = std::mem::take(&mut list[3].models);
    let mut c = Controls::default();
    c.set_accounts(&list);
    after(&mut c, 1, TurnOptions::default());
    let chat = picked(4, "gpt-6.3-astra", Some("low"));
    assert_eq!(after(&mut c, 2, chat.clone()), chat);
    open(&mut c, 1, "x");
    c.apply(UiAction::PickRow(Mod(0)));
    assert_eq!(c.options(1), chat, "its only row is the one it runs on");
    list[3].models = models;
    c.set_accounts(&list);
    assert_eq!(after(&mut c, 2, chat.clone()), chat);
}

#[test]
fn a_pick_made_while_the_last_message_is_on_its_way_stays() {
    let mut c = controls();
    let pick = |c: &mut Controls, options: TurnOptions| {
        c.pick_again(1, options);
        c.picked(1, Some(2));
    };
    after(&mut c, 2, picked(1, "opus", None));
    pick(&mut c, picked(2, "opus", None));
    c.sent(1);
    assert_eq!(c.options(1), picked(2, "opus", None), "not back to the old");
    let next = picked(4, "gpt-6.3-astra", None);
    pick(&mut c, next.clone());
    assert_eq!(after(&mut c, 4, picked(2, "opus", None)), next);
}

#[test]
fn an_open_picker_follows_the_chat_to_its_new_account() {
    let mut c = controls();
    after(&mut c, 2, picked(1, "haiku", None));
    open(&mut c, 1, "Haiku 5.5");
    after(&mut c, 4, picked(4, "gpt-5.6-terra", None));
    let rows = c.picker().unwrap().rows;
    assert_eq!(rows.account, Some(3));
    assert!(rows.model.is_some());
}

#[test]
fn a_plus_row_the_cli_does_not_have_is_dim_and_says_so() {
    let mut c = controls();
    c.apply(UiAction::Toggle(Menu::Attach, 1));
    let off = |c: &Controls, own: &Own| -> Vec<_> {
        let (_, rows, _) = c.menu(1, own).unwrap();
        let off = rows.iter().filter(|r| r.disabled);
        off.map(|r| (r.label, r.hint.unwrap())).collect()
    };
    let agy = Own {
        account: 3,
        label: "Gemini 4 Neon".into(),
        model: Some("gemini-4-neon".into()),
    };
    let no = "not with Antigravity";
    assert_eq!(off(&c, &agy), [("Add an image", no), ("btw", no)]);
    assert_eq!(off(&c, &own("Opus 5.5")), []);
    c.choice.insert(
        1,
        TurnOptions {
            account_id: Some(3),
            ..Default::default()
        },
    );
    assert_eq!(off(&c, &own("Opus 5.5")), [("Add an image", no)]);
}

#[test]
fn the_context_panel_is_one_display_row_popover() {
    let mut c = Controls::default();
    c.apply(c.hit(Hit::Context, 1, own("x")));
    assert_eq!(c.open, Some((Menu::Context, 1)));
    let (m, rows, _) = c.menu(1, &own("x")).unwrap();
    assert!(m == Menu::Context && rows.is_empty());
    key(&mut c, "escape");
    assert_eq!(c.open, None);
}

#[test]
fn plus_rows_are_the_artifacts_four_with_their_notes_and_picking_one_names_its_action() {
    let mut c = controls();
    c.apply(UiAction::Toggle(Menu::Attach, 1));
    let (m, rows, _) = c.menu(1, &own("x")).unwrap();
    assert_eq!(m, Menu::Attach);
    assert_eq!((c.cursor, c.attach_pick(&UiAction::Choose)), (None, None));
    let mut up = c.clone();
    up.apply(UiAction::Move(-1));
    assert_eq!(up.cursor, Some(3));
    c.apply(UiAction::Move(1));
    assert_eq!(c.cursor, Some(0));
    assert_eq!(c.attach_pick(&UiAction::Choose), Some(AttachRow::File));
    let shown: Vec<_> = rows.iter().map(|r| (r.label, r.hint.unwrap())).collect();
    assert_eq!(
        shown,
        [
            ("Upload a file", "any folder"),
            ("Add an image", "or paste one"),
            ("New note", "in a View"),
            ("btw", "a side question"),
        ]
    );
    assert!(rows.iter().all(|r| !r.disabled));
    assert_eq!(c.attach_pick(&UiAction::Pick(1)), Some(AttachRow::Image));
    assert_eq!(c.attach_pick(&UiAction::Pick(2)), Some(AttachRow::Note));
    assert_eq!(c.attach_pick(&UiAction::Pick(9)), None);
    c.apply(UiAction::Move(3));
    assert_eq!(
        c.attach_pick(&UiAction::Choose),
        Some(AttachRow::SideQuestion)
    );
    assert_eq!(c.attach_pick(&UiAction::Move(1)), None);
    open(&mut c, 1, "Opus 5.5");
    assert_eq!(c.attach_pick(&UiAction::Pick(0)), None);
    key(&mut c, "escape");
    assert_eq!(c.open, None);
}

#[test]
fn toggling_the_open_popover_closes_it_and_another_replaces_it() {
    let mut c = controls();
    c.apply(UiAction::Toggle(Menu::Attach, 1));
    c.apply(UiAction::Toggle(Menu::Attach, 1));
    assert_eq!(c.open, None);
    c.apply(UiAction::Toggle(Menu::Attach, 1));
    open(&mut c, 1, "Haiku 5.5");
    assert_eq!(at(&c), (0, Mod(3)));
    c.apply(c.hit(Hit::Attach, 4, own("")));
    let shown = |win| c.composer(win, own("x"));
    assert_eq!(shown(4).menu.map(|m| m.0), Some(Menu::Attach));
    assert_eq!((shown(1).picker, shown(5).menu), (None, None));
    c.apply(c.hit(Hit::Dismiss, 4, own("")));
    assert_eq!(c.open, None);
}

#[test]
fn retain_drops_closed_or_deleted_windows() {
    let mut c = controls();
    for w in [1, 2] {
        c.seed(w, picked(1, "opus", None));
        c.set_cache_reset(w, true);
    }
    c.retain(|w| w == 2);
    assert_eq!(c.options(1).model, None);
    assert_eq!(c.options(2).model.as_deref(), Some("opus"));
    assert_eq!(c.composer(1, own("")).cue, None);
    assert!(c.composer(2, own("")).cue.is_some());
}

#[test]
fn cache_reset_cue_matches_ux_copy() {
    assert_eq!(
        CACHE_RESET_CUE,
        "Next message re-reads the chat (cache reset)"
    );
}
