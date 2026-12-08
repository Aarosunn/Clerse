use super::*;
use clerse_protocol::AllowRule;

// ---- settings -------------------------------------------------------------------------------

fn sheet(l: &Live, st: &MenuState) -> Settings {
    let sc = scene(l, st);
    assert_eq!(sc.validate(), Ok(()));
    match sc.overlay {
        Some(Overlay::Settings(s)) => *s,
        o => panic!("{o:?}"),
    }
}

fn perms(l: &Live, st: &MenuState) -> Permissions {
    match sheet(l, st).page {
        Page::Permissions(p) => *p,
        p => panic!("{p:?}"),
    }
}

/// The sheet open on `section`, the keys in the section list.
fn opened(section: Section) -> MenuState {
    let mut st = MenuState::default();
    open_settings(&mut st, Some(section));
    st
}

/// The sheet open on Permissions with the keys on its page.
fn on_page() -> MenuState {
    let mut st = opened(Section::Permissions);
    key(&mut st, &live(vec![]), "l");
    assert_eq!(st.sheet.zone, SheetZone::Page);
    st
}

fn labels(s: &Settings) -> Vec<&str> {
    s.nav.iter().map(|(_, n)| n.label.as_str()).collect()
}

/// Two workspaces and three always-allowed tools, newest first (as `allow_rule.list` gives them):
/// two today, one three days back.
fn with_rules() -> Live {
    let mut l = live(vec![
        (project(1, "clerse", 0), vec![]),
        (project(2, "dotfiles", 0), vec![]),
    ]);
    let rule = |id, project_id, tool: &str, created_at| AllowRule {
        id,
        project_id,
        tool: tool.into(),
        created_at,
    };
    l.allow_rules = vec![
        rule(7, 1, "Bash", NOW - 30 * MIN),
        rule(6, 1, "Edit", NOW - 2 * 60 * MIN),
        rule(5, 2, "WebFetch", NOW - 3 * 24 * 60 * MIN),
    ];
    l
}

fn rules_of(p: &Permissions) -> Vec<(&str, &str, &str, bool)> {
    p.rules
        .iter()
        .map(|r| {
            (
                r.tool.as_str(),
                r.project.as_str(),
                r.since.as_str(),
                r.leaving,
            )
        })
        .collect()
}

/// H7b (menu.js `makePerms` 659-725): the card's timeout, timeout choice and the live model row,
/// then the always-allowed tools. Nothing is focused until the keys are on the page.
#[test]
fn the_permissions_page_is_the_timeout_its_choice_the_model_and_the_rules() {
    let mut l = with_rules();
    let st = opened(Section::Permissions);
    let s = sheet(&l, &st);
    assert_eq!(
        s.subtitle,
        "How long Claude waits, and what it can do without asking."
    );
    let p = perms(&l, &st);
    let t = &p.timeout;
    assert_eq!(
        (t.label.as_str(), t.description.as_str()),
        ("Approval timeout", "10 to 120 s")
    );
    assert_eq!(
        (t.min, t.max, t.step, t.value, t.shown),
        (10, 120, 5, 60, 60)
    );
    let w = &p.when_passes;
    assert_eq!(w.label, "When the timeout passes");
    assert_eq!(
        w.options,
        [
            (
                "Deny and keep going".into(),
                "Claude carries on without it.".into()
            ),
            (
                "Deny and stop".into(),
                "The turn stops until you're back.".into()
            ),
        ]
    );
    assert_eq!((w.selected, w.open), (0, None));
    assert_eq!(p.model.as_ref().unwrap().value, "claude's default");
    assert!(!format!("{p:?}").contains("claude_bin"));
    assert_eq!(
        rules_of(&p),
        [
            ("Bash", "clerse", "15:30", false),
            ("Edit", "clerse", "14:00", false),
            ("WebFetch", "dotfiles", "Nov 21", false),
        ]
    );
    assert_eq!(
        p.rules.iter().map(|r| r.glyph).collect::<Vec<_>>(),
        [Glyph::Terminal, Glyph::FileDiff, Glyph::BookOpen]
    );
    let focused = |p: &Permissions| {
        (
            p.timeout.focused,
            p.when_passes.focused,
            p.model.as_ref().unwrap().focused,
        )
    };
    assert_eq!(focused(&p), (false, false, false));
    assert!(p.rules.iter().all(|r| !r.focused));
    // The stored choice; any other tool gets the wrench.
    l.on_timeout = Some("stop".into());
    l.allow_rules[0].tool = "mcp__db__query".into();
    let p = perms(&l, &st);
    assert_eq!(p.when_passes.selected, 1);
    assert_eq!(p.rules[0].glyph, Glyph::Wrench);
    // No rules: an empty list (the page shows "Nothing yet").
    l.allow_rules.clear();
    assert!(perms(&l, &st).rules.is_empty());
}

/// menu.js 689-690: h / l move the timeout by 5 inside 10-120 s. A stored value outside the
/// track (the daemon takes 1 s to 24 h) shows its own number with the thumb at the end; a key
/// brings it back inside.
#[test]
fn the_timeout_steps_by_five_inside_10_to_120_and_shows_a_value_outside_as_it_is() {
    let mut l = live(vec![]);
    let mut st = on_page();
    assert_eq!(
        key(&mut st, &l, "l"),
        Some(set("permission_timeout_secs", json!(65)))
    );
    l.timeout_secs = Some(10);
    assert_eq!(
        key(&mut st, &l, "left"),
        Some(set("permission_timeout_secs", json!(10)))
    );
    for (stored, thumb, h, l_) in [(3, 10, 10, 10), (300, 120, 120, 120), (37, 37, 32, 42)] {
        l.timeout_secs = Some(stored);
        let t = perms(&l, &st).timeout;
        assert_eq!((t.value, t.shown), (thumb, stored as u32), "{stored}");
        assert_eq!(
            key(&mut st, &l, "h"),
            Some(set("permission_timeout_secs", json!(h)))
        );
        assert_eq!(
            key(&mut st, &l, "l"),
            Some(set("permission_timeout_secs", json!(l_)))
        );
    }
    // A drag lands on the 5 s grid.
    assert_eq!(slider_value(0.5, 10, 120, 5), 65);
    assert_eq!(slider_value(0.52, 10, 120, 5), 65);
    assert_eq!(slider_value(0.55, 10, 120, 5), 70);
}

/// j / k walk the card's three rows, then the rules; they stop at the ends. The focus mark is
/// the scene's one cursor.
#[test]
fn j_and_k_walk_the_card_then_the_rules_and_stop_at_the_ends() {
    let l = with_rules();
    let mut st = on_page();
    keys(&mut st, &l, &["j", "j", "j", "down"]);
    assert_eq!(scene(&l, &st).cursors(), ["Edit"]);
    keys(&mut st, &l, &["j"; 5]);
    assert_eq!(scene(&l, &st).cursors(), ["WebFetch"]);
    keys(&mut st, &l, &["k"; 4]);
    assert_eq!(scene(&l, &st).cursors(), ["When the timeout passes"]);
    keys(&mut st, &l, &["up"; 4]);
    assert_eq!(scene(&l, &st).cursors(), ["Approval timeout"]);
    // Without rules the model row is the last.
    let mut st = on_page();
    keys(&mut st, &live(vec![]), &["j"; 6]);
    assert_eq!(scene(&live(vec![]), &st).cursors(), ["Model"]);
}

/// menu.js 693-697: Enter on the choice opens it on the current option; then it has every key:
/// j / k move, Enter picks (the setting is sent only when it changes), Esc closes only it.
#[test]
fn enter_opens_the_timeout_choice_which_takes_the_keys_until_a_pick_or_esc() {
    let mut l = with_rules();
    let mut st = on_page();
    keys(&mut st, &l, &["j", "enter"]);
    assert_eq!(perms(&l, &st).when_passes.open, Some(0));
    // Keys of the page do nothing while it is open.
    assert_eq!(keys(&mut st, &l, &["l", "d", "d", "u", "?"]), []);
    assert!(!st.sheet.keys);
    keys(&mut st, &l, &["j", "j"]);
    assert_eq!(perms(&l, &st).when_passes.open, Some(1));
    assert_eq!(
        key(&mut st, &l, "enter"),
        Some(set("permission_on_timeout", json!("stop")))
    );
    assert_eq!(perms(&l, &st).when_passes.open, None);
    // It opens on the stored choice; picking it again sends nothing.
    l.on_timeout = Some("stop".into());
    key(&mut st, &l, "enter");
    assert_eq!(perms(&l, &st).when_passes.open, Some(1));
    assert_eq!(key(&mut st, &l, "enter"), None);
    // Esc closes the list, not the page; ctrl-h closes it with the page.
    keys(&mut st, &l, &["enter", "k", "escape"]);
    assert_eq!(
        (st.layer, st.sheet.zone, perms(&l, &st).when_passes.open),
        (Layer::Settings, SheetZone::Page, None)
    );
    keys(&mut st, &l, &["enter", "ctrl-h"]);
    assert_eq!((st.sheet.zone, st.sheet.when), (SheetZone::Nav, None));
}

/// menu.js 683-688, 698: `d d` on a rule removes it (undoable, with the toast); `u` and ctrl-r
/// ask the Hub's stack. Any key between the two d's cancels; `d` elsewhere does nothing.
#[test]
fn d_d_removes_a_rule_with_its_undo_and_toast_and_u_asks_the_hub_stack() {
    let l = with_rules();
    let mut st = on_page();
    assert_eq!(keys(&mut st, &l, &["d", "d"]), [], "not on a rule");
    keys(&mut st, &l, &["j", "j", "j", "j"]);
    assert_eq!(keys(&mut st, &l, &["d", "k", "j", "d"]), []);
    let out = key(&mut st, &l, "d");
    assert_eq!(
        out,
        Some(Action::Do {
            label: "Edit in clerse".into(),
            undo: vec![Call::AllowRuleRestore { rule_id: 6 }],
            redo: vec![Call::AllowRuleDelete { rule_id: 6 }],
        })
    );
    assert_eq!(st.toast_text(), Some("Edit in clerse asks again. u undoes"));
    assert_eq!(key(&mut st, &l, "u"), Some(Action::Undo));
    assert_eq!(key(&mut st, &l, "ctrl-r"), Some(Action::Redo));
}

/// menu.js 683-686: the removed row collapses where it was. It is drawn (leaving, never
/// focused) once the daemon's list no longer has it, until the next key; the count and the
/// cursor already go by the rules that stay.
#[test]
fn a_removed_rule_collapses_where_it_was_until_the_next_key() {
    let mut l = with_rules();
    let mut st = on_page();
    keys(&mut st, &l, &["j", "j", "j", "j", "d", "d"]);
    // The daemon has not answered: the row is as it was.
    assert_eq!(
        rules_of(&perms(&l, &st))[1],
        ("Edit", "clerse", "14:00", false)
    );
    l.allow_rules.remove(1);
    let p = perms(&l, &st);
    assert_eq!(
        rules_of(&p),
        [
            ("Bash", "clerse", "15:30", false),
            ("Edit", "clerse", "14:00", true),
            ("WebFetch", "dotfiles", "Nov 21", false),
        ]
    );
    assert!(!p.rules[1].focused && p.rules[2].focused);
    assert_eq!(scene(&l, &st).cursors(), ["WebFetch"]);
    key(&mut st, &l, "k");
    assert_eq!(rules_of(&perms(&l, &st)).len(), 2);
    // The last rule removed: the cursor stays on the last row there is.
    let mut st = on_page();
    let mut one = with_rules();
    one.allow_rules.truncate(1);
    keys(&mut st, &one, &["j", "j", "j", "d", "d"]);
    one.allow_rules.clear();
    assert_eq!(scene(&one, &st).cursors(), ["Model"]);
}

/// menu.js 714-722: a click on the choice opens it (the keys go to the page, on its row), an
/// option picks it, `x` removes a rule, a click on a row puts the keys there; a press outside
/// closes an open choice before it closes the sheet.
#[test]
fn clicks_open_and_pick_the_choice_remove_a_rule_and_put_the_keys_on_the_page() {
    let l = with_rules();
    let mut st = opened(Section::Permissions);
    assert_eq!(click(&mut st, &l, Click::When(true)), None);
    assert_eq!(
        (st.sheet.zone, st.row, st.sheet.when),
        (SheetZone::Page, 1, Some(0))
    );
    assert_eq!(
        click(&mut st, &l, Click::WhenPick(1)),
        Some(set("permission_on_timeout", json!("stop")))
    );
    assert_eq!(st.sheet.when, None);
    click(&mut st, &l, Click::When(true));
    assert_eq!(click(&mut st, &l, Click::Dismiss), None);
    assert_eq!((st.layer, st.sheet.when), (Layer::Settings, None));
    let mut st = opened(Section::Permissions);
    assert_eq!(click(&mut st, &l, Click::PageRow(4)), None);
    assert_eq!((st.sheet.zone, st.row), (SheetZone::Page, 4));
    assert_eq!(
        click(&mut st, &l, Click::RemoveRule(5)),
        Some(Action::Do {
            label: "WebFetch in dotfiles".into(),
            undo: vec![Call::AllowRuleRestore { rule_id: 5 }],
            redo: vec![Call::AllowRuleDelete { rule_id: 5 }],
        })
    );
    assert_eq!(st.row, 5);
    // Off the Permissions page these clicks do nothing.
    let mut st = opened(Section::Daemon);
    assert_eq!(click(&mut st, &l, Click::RemoveRule(5)), None);
    assert_eq!(click(&mut st, &l, Click::When(true)), None);
    assert_eq!(st.sheet.when, None);
}

#[test]
fn the_model_row_takes_a_typed_model() {
    let mut l = live(vec![]);
    let mut st = on_page();
    // The model: j j, Enter, edit, Enter.
    l.model = Some("opus".into());
    keys(
        &mut st,
        &l,
        &[
            "j",
            "j",
            "enter",
            "backspace",
            "backspace",
            "backspace",
            "backspace",
        ],
    );
    keys(&mut st, &l, &["h", "a", "i", "k", "u"]);
    let m = perms(&l, &st).model.unwrap();
    assert!(m.editing && m.focused);
    assert_eq!(m.value, "haiku");
    assert_eq!(
        key(&mut st, &l, "enter"),
        Some(set("model", json!("haiku")))
    );
    // Clearing it sends null: claude's default.
    st.editing = Editing::Model;
    st.text.clear();
    assert_eq!(key(&mut st, &l, "enter"), Some(set("model", Value::Null)));
    // h / l on the model row change nothing.
    assert_eq!(keys(&mut st, &l, &["h", "l"]), []);
}

#[test]
fn the_sheet_has_four_sections_and_opens_on_daemon() {
    let l = live(vec![]);
    let mut st = MenuState::default();
    assert_eq!(click(&mut st, &l, Click::Settings), None);
    let s = sheet(&l, &st);
    assert_eq!(labels(&s), ["Daemon", "Permissions", "Usage", "Cost"]);
    assert_eq!(
        s.nav.iter().map(|(_, n)| n.current).collect::<Vec<_>>(),
        [true, false, false, false]
    );
    assert_eq!((s.title.as_str(), s.subtitle.as_str()), ("Daemon", ""));
    // The Usage and Cost pages are their titles only for now.
    for (section, page) in [(Section::Usage, Page::Usage), (Section::Cost, Page::Cost)] {
        let st = opened(section);
        assert_eq!(sheet(&l, &st).page, page);
        assert_eq!(sheet(&l, &st).title, format!("{section:?}"));
    }
}

#[test]
fn j_and_k_pick_a_section_and_stop_at_the_ends() {
    let l = live(vec![]);
    let mut st = opened(Section::Daemon);
    key(&mut st, &l, "k");
    assert_eq!(st.sheet.section, Section::Daemon);
    keys(&mut st, &l, &["j", "down", "j"]);
    assert_eq!(st.sheet.section, Section::Cost);
    key(&mut st, &l, "j");
    assert_eq!(st.sheet.section, Section::Cost);
    keys(&mut st, &l, &["k", "up"]);
    assert_eq!(st.sheet.section, Section::Permissions);
    // A click on a row picks it and leaves the keys in the section list.
    click(&mut st, &l, Click::Section(Section::Usage));
    assert_eq!(
        (st.sheet.section, st.sheet.zone),
        (Section::Usage, SheetZone::Nav)
    );
}

#[test]
fn the_sheet_reopens_on_the_last_section_and_the_daemon_card_on_daemon() {
    let l = live(vec![]);
    let mut st = MenuState::default();
    click(&mut st, &l, Click::Settings);
    keys(&mut st, &l, &["j", "j", "escape"]);
    assert_eq!(st.layer, Layer::None);
    click(&mut st, &l, Click::Settings);
    assert_eq!(st.sheet.section, Section::Usage);
    // The card opens Daemon (Enter on it is in the sidebar tests).
    key(&mut st, &l, "escape");
    click(&mut st, &l, Click::Daemon);
    assert_eq!(
        (st.layer, st.sheet.section),
        (Layer::Settings, Section::Daemon)
    );
    // The sheet reopens in the section list whatever place it was closed from.
    keys(&mut st, &l, &["j", "l", "escape"]);
    click(&mut st, &l, Click::Dismiss);
    assert_eq!(st.layer, Layer::None);
    click(&mut st, &l, Click::Settings);
    assert_eq!(
        (st.sheet.section, st.sheet.zone),
        (Section::Permissions, SheetZone::Nav)
    );
}

#[test]
fn only_a_page_with_rows_takes_the_keys_and_esc_and_ctrl_h_come_back() {
    let l = live(vec![]);
    // Daemon, Usage and Cost are read-only for now: no way into the page.
    for section in [Section::Daemon, Section::Usage, Section::Cost] {
        let mut st = opened(section);
        keys(&mut st, &l, &["l", "right", "enter", "ctrl-l"]);
        assert_eq!(st.sheet.zone, SheetZone::Nav, "{section:?}");
    }
    for into in ["l", "right", "enter", "ctrl-l"] {
        let mut st = opened(Section::Permissions);
        key(&mut st, &l, into);
        assert_eq!(st.sheet.zone, SheetZone::Page, "{into}");
        // The focus mark shows on the page only.
        assert!(perms(&l, &st).timeout.focused);
        key(&mut st, &l, "ctrl-h");
        assert_eq!(st.sheet.zone, SheetZone::Nav);
        assert!(!perms(&l, &st).timeout.focused);
    }
    // Esc: page, then sections, then closed.
    let mut st = on_page();
    key(&mut st, &l, "escape");
    assert_eq!((st.layer, st.sheet.zone), (Layer::Settings, SheetZone::Nav));
    key(&mut st, &l, "escape");
    assert_eq!(st.layer, Layer::None);
}

#[test]
fn ctrl_h_leaves_the_page_even_with_the_model_list_or_field_open() {
    let l = live(vec![]);
    let mut st = on_page();
    key(&mut st, &l, "m");
    assert!(st.ui.open.is_some());
    key(&mut st, &l, "ctrl-h");
    assert_eq!((st.sheet.zone, st.ui.open), (SheetZone::Nav, None));
    let mut st = on_page();
    keys(&mut st, &l, &["j", "j", "enter", "x"]);
    assert_eq!(st.editing, Editing::Model);
    key(&mut st, &l, "ctrl-h");
    assert_eq!((st.sheet.zone, st.editing), (SheetZone::Nav, Editing::None));
    assert!(st.text.is_empty());
}

#[test]
fn ctrl_l_on_the_page_changes_nothing() {
    let l = live(vec![]);
    let mut st = on_page();
    keys(&mut st, &l, &["j", "m"]);
    assert_eq!((st.row, st.ui.open), (1, Some(0)));
    // menu.js: ctrl l on the page does nothing; the row and the open list stay.
    key(&mut st, &l, "ctrl-l");
    assert_eq!(
        (st.sheet.zone, st.row, st.ui.open),
        (SheetZone::Page, 1, Some(0))
    );
}

#[test]
fn a_click_on_the_model_row_puts_the_keys_on_it() {
    let l = live(vec![]);
    let mut st = opened(Section::Permissions);
    click(&mut st, &l, Click::Ui(UiAction::Open));
    assert_eq!(
        (st.sheet.zone, st.row, st.ui.open),
        (SheetZone::Page, 2, Some(0))
    );
    assert!(perms(&l, &st).model.unwrap().focused);
}

#[test]
fn the_keys_sheet_takes_the_keys_from_a_field_open_under_it() {
    let l = live(vec![]);
    let mut st = on_page();
    keys(&mut st, &l, &["j", "j", "enter", "x"]);
    click(&mut st, &l, Click::SheetKeys);
    // The typed text is dropped with the field: Esc closes the keys sheet, not a field.
    assert_eq!((st.sheet.keys, st.editing), (true, Editing::None));
    assert!(st.text.is_empty());
    key(&mut st, &l, "escape");
    assert_eq!((st.layer, st.sheet.keys), (Layer::Settings, false));
}

#[test]
fn a_press_on_the_scrim_closes_the_sheet_and_drops_a_half_typed_model() {
    let l = live(vec![]);
    let mut st = on_page();
    keys(&mut st, &l, &["j", "j", "enter", "x"]);
    assert_eq!(click(&mut st, &l, Click::Dismiss), None);
    assert_eq!((st.layer, st.editing), (Layer::None, Editing::None));
    assert!(st.text.is_empty());
}

#[test]
fn question_mark_shows_the_keys_sheet_which_takes_every_key_and_esc_closes_it_first() {
    let l = live(vec![]);
    let mut st = opened(Section::Daemon);
    assert!(sheet(&l, &st).keys.is_none());
    key(&mut st, &l, "?");
    let k = sheet(&l, &st).keys.unwrap();
    assert_eq!(k.title, "Keys: Settings");
    assert_eq!(
        k.groups
            .iter()
            .map(|g| g.title.as_str())
            .collect::<Vec<_>>(),
        ["Sections", "On a page", "Everywhere"]
    );
    // Keys under it do nothing, ctrl-h / ctrl-l included.
    keys(&mut st, &l, &["j", "ctrl-h"]);
    assert_eq!(st.sheet.section, Section::Daemon);
    let mut on_perms = opened(Section::Permissions);
    key(&mut on_perms, &l, "?");
    keys(&mut on_perms, &l, &["ctrl-l", "l", "enter"]);
    assert_eq!(on_perms.sheet.zone, SheetZone::Nav);
    key(&mut st, &l, "escape");
    assert_eq!((st.layer, st.sheet.keys), (Layer::Settings, false));
    // `?` hides it too; so does a click on the footer's hint, which also opens it.
    keys(&mut st, &l, &["?", "?"]);
    assert!(!st.sheet.keys);
    click(&mut st, &l, Click::SheetKeys);
    assert!(st.sheet.keys);
    click(&mut st, &l, Click::SheetKeys);
    assert!(!st.sheet.keys);
    // A new opening starts without it.
    key(&mut st, &l, "?");
    click(&mut st, &l, Click::Dismiss);
    assert_eq!(st.layer, Layer::None);
    click(&mut st, &l, Click::Settings);
    assert!(!st.sheet.keys);
}

#[test]
fn the_daemon_page_shows_status_counts_and_the_real_paths() {
    let mut l = three();
    l.socket = "/run/user/1000/clerse/clerse.sock".into();
    l.data_dir = "~/.local/share/clerse".into();
    let st = opened(Section::Daemon);
    let Page::Daemon(rows) = sheet(&l, &st).page else {
        panic!()
    };
    let at = |i: usize| (rows[i].0.as_str(), rows[i].1.as_str());
    assert_eq!(at(0), ("Status", "Running"));
    assert_eq!(at(1), ("Canvases and chats", "3 canvases, 3 chats"));
    assert_eq!(at(2), ("Socket", "/run/user/1000/clerse/clerse.sock"));
    assert_eq!(at(3), ("Data", "~/.local/share/clerse"));
    // The sidebar's card says the same thing, from the same function.
    let card = screen_of(&l, &MenuState::default())
        .shell
        .sidebar
        .daemon_detail;
    assert_eq!(card, rows[1].1);
    l.connected = false;
    let Page::Daemon(rows) = sheet(&l, &st).page else {
        panic!()
    };
    assert_eq!(rows[0].1, "Stopped");
}

#[test]
fn the_timeout_slider_belongs_to_the_permissions_page() {
    let l = live(vec![]);
    let mut st = opened(Section::Daemon);
    assert_eq!(click(&mut st, &l, Click::Timeout(90)), None);
    let mut st = opened(Section::Permissions);
    assert_eq!(
        click(&mut st, &l, Click::Timeout(90)),
        Some(set("permission_timeout_secs", json!(90)))
    );
    // Releasing the slider puts the keys on the page, on its row.
    assert_eq!((st.sheet.zone, st.row), (SheetZone::Page, 0));
}

#[test]
fn fixture_scenes_are_untouched() {
    // The live additions are None / empty in every fixture.
    for n in ["menu-1", "misc-6", "misc-7"] {
        let sc = menu_fixtures::load(n).unwrap();
        assert_eq!(sc.validate(), Ok(()), "{n}");
        assert_ne!(sc.backdrop, Backdrop::Live);
    }
    let Some(Overlay::Settings(s)) = menu_fixtures::load("misc-7").unwrap().overlay else {
        panic!()
    };
    let Page::Permissions(p) = s.page else {
        panic!()
    };
    assert!(p.model.is_none());
}
