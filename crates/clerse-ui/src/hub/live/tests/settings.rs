use super::*;
use clerse_protocol::AllowRule;
use std::path::Path;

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
        driver: clerse_protocol::Driver::Claude,
        id,
        project_id,
        tool: tool.into(),
        kind: crate::fixtures::kind_of(tool),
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
        "How long an agent waits, and what it can do without asking."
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
                "The agent carries on without it.".into()
            ),
            (
                "Deny and stop".into(),
                "The turn stops until you're back; if agents work, only the request is denied."
                    .into()
            ),
        ]
    );
    assert_eq!((w.selected, w.open), (0, None));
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
    let focused = |p: &Permissions| (p.timeout.focused, p.when_passes.focused);
    assert_eq!(focused(&p), (false, false));
    assert!(p.rules.iter().all(|r| !r.focused));
    // The stored choice; any other tool gets the wrench.
    l.on_timeout = Some("stop".into());
    l.allow_rules[0].tool = "mcp__db__query".into();
    l.allow_rules[0].kind = ToolKind::Other;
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
    keys(&mut st, &l, &["j", "j", "down"]);
    assert_eq!(scene(&l, &st).cursors(), ["Edit"]);
    keys(&mut st, &l, &["j"; 5]);
    assert_eq!(scene(&l, &st).cursors(), ["WebFetch"]);
    keys(&mut st, &l, &["k"; 3]);
    assert_eq!(scene(&l, &st).cursors(), ["When the timeout passes"]);
    keys(&mut st, &l, &["up"; 4]);
    assert_eq!(scene(&l, &st).cursors(), ["Approval timeout"]);
    // Without rules "When the timeout passes" is the last row.
    let mut st = on_page();
    keys(&mut st, &live(vec![]), &["j"; 6]);
    assert_eq!(
        scene(&live(vec![]), &st).cursors(),
        ["When the timeout passes"]
    );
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
    // It opens on the stored choice; picking it again sends it again.
    l.on_timeout = Some("stop".into());
    key(&mut st, &l, "enter");
    assert_eq!(perms(&l, &st).when_passes.open, Some(1));
    assert_eq!(
        key(&mut st, &l, "enter"),
        Some(set("permission_on_timeout", json!("stop")))
    );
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
    keys(&mut st, &l, &["j", "j", "j"]);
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
    keys(&mut st, &l, &["j", "j", "j", "d", "d"]);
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
    keys(&mut st, &one, &["j", "j", "d", "d"]);
    one.allow_rules.clear();
    assert_eq!(scene(&one, &st).cursors(), ["When the timeout passes"]);
}

/// Another window can have changed a setting since this one read it, and nobody tells: a click is always
/// sent, also on what is shown as set.
#[test]
fn a_click_on_a_choice_is_sent_whatever_is_shown() {
    let l = with_rules();
    let mut st = opened(Section::Permissions);
    assert!(perms(&l, &st).questions_wait, "the daemon's default");
    assert_eq!(
        click(&mut st, &l, Click::QuestionsWait(true)),
        Some(set("questions_wait", json!(true)))
    );
    assert_eq!(perms(&l, &st).when_passes.selected, 0);
    click(&mut st, &l, Click::When(true));
    assert_eq!(
        click(&mut st, &l, Click::WhenPick(0)),
        Some(set("permission_on_timeout", json!("continue")))
    );
}

#[test]
fn one_click_says_whether_questions_wait() {
    let mut l = with_rules();
    let mut st = opened(Section::Permissions);
    assert_eq!(
        click(&mut st, &l, Click::QuestionsWait(false)),
        Some(set("questions_wait", json!(false)))
    );
    l.questions_wait = Some(false);
    assert!(!perms(&l, &st).questions_wait);
    assert_eq!(
        click(&mut st, &l, Click::QuestionsWait(true)),
        Some(set("questions_wait", json!(true)))
    );
    let mut elsewhere = opened(Section::Usage);
    let there = click(&mut elsewhere, &l, Click::QuestionsWait(true));
    assert_eq!(there, None);
}

/// Questions of agents that a chat started never wait (ADR 0037), and nobody would guess that.
#[test]
fn the_questions_row_says_which_ones_time_out_all_the_same() {
    let waits = QUESTIONS.iter().find(|(_, _, waits)| *waits).unwrap();
    assert_eq!(
        waits.1,
        "A question stays open however long it takes. Those of agents a chat started still time out."
    );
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
    assert_eq!(click(&mut st, &l, Click::PageRow(3)), None);
    assert_eq!((st.sheet.zone, st.row), (SheetZone::Page, 3));
    assert_eq!(
        click(&mut st, &l, Click::RemoveRule(5)),
        Some(Action::Do {
            label: "WebFetch in dotfiles".into(),
            undo: vec![Call::AllowRuleRestore { rule_id: 5 }],
            redo: vec![Call::AllowRuleDelete { rule_id: 5 }],
        })
    );
    assert_eq!(st.row, 4);
    // Off the Permissions page these clicks do nothing.
    let mut st = opened(Section::Daemon);
    assert_eq!(click(&mut st, &l, Click::RemoveRule(5)), None);
    assert_eq!(click(&mut st, &l, Click::When(true)), None);
    assert_eq!(st.sheet.when, None);
}

#[test]
fn m_on_the_permissions_page_does_nothing_and_leaves_it_the_keys() {
    let l = with_rules();
    let mut st = on_page();
    let was = st.clone();
    assert_eq!(key(&mut st, &l, "m"), None);
    assert_eq!(st, was);
    key(&mut st, &l, "j");
    assert_eq!(st.row, 1);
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
    // Cost is still its title only until H7d.
    let st = opened(Section::Cost);
    assert!(matches!(sheet(&l, &st).page, Page::Cost(_)));
    assert_eq!(sheet(&l, &st).title, "Cost");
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
    // Daemon and Cost are read-only: no way into the page.
    for section in [Section::Daemon, Section::Cost] {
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
fn ctrl_h_leaves_the_page_even_with_the_choice_open() {
    let l = live(vec![]);
    let mut st = on_page();
    keys(&mut st, &l, &["j", "enter"]);
    assert!(st.sheet.when.is_some());
    key(&mut st, &l, "ctrl-h");
    assert_eq!((st.sheet.zone, st.sheet.when), (SheetZone::Nav, None));
}

#[test]
fn ctrl_l_on_the_page_changes_nothing() {
    let l = live(vec![]);
    let mut st = on_page();
    keys(&mut st, &l, &["j", "enter"]);
    assert_eq!((st.row, st.sheet.when), (1, Some(0)));
    // menu.js: ctrl l on the page does nothing; the row and the open list stay.
    key(&mut st, &l, "ctrl-l");
    assert_eq!(
        (st.sheet.zone, st.row, st.sheet.when),
        (SheetZone::Page, 1, Some(0))
    );
}

#[test]
fn a_click_on_a_page_row_puts_the_keys_on_it() {
    let l = live(vec![]);
    let mut st = opened(Section::Permissions);
    click(&mut st, &l, Click::PageRow(1));
    assert_eq!((st.sheet.zone, st.row), (SheetZone::Page, 1));
    assert!(perms(&l, &st).when_passes.focused);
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

/// Hfix: an open timeout choice never keeps the keys behind a sheet that closed: the Hub
/// reopening, or Waiting opening, drops it.
#[test]
fn reopening_the_hub_or_opening_waiting_drops_the_open_choice() {
    let l = with_rules();
    let open = || {
        let mut st = on_page();
        keys(&mut st, &l, &["j", "enter"]);
        assert!(st.sheet.when.is_some());
        st
    };
    let mut st = open();
    st.opened();
    assert_eq!(st.sheet.when, None);
    assert_eq!(key(&mut st, &l, "?"), None);
    assert!(st.keys, "the list has the keys, not a dropdown");
    let mut st = open();
    open_waiting(&mut st, &l);
    assert_eq!(st.sheet.when, None);
}

/// Hfix: Settings opens with nothing of the list's still taking the keys: its `?` sheet, a
/// text field and its text close.
#[test]
fn opening_settings_closes_the_lists_keys_sheet_and_field() {
    let l = live(vec![]);
    let mut st = MenuState {
        keys: true,
        editing: Editing::Collection,
        text: "Wor".into(),
        ..MenuState::default()
    };
    open_settings(&mut st, None);
    assert_eq!(
        (st.keys, st.editing, st.text.as_str()),
        (false, Editing::None, "")
    );
    // Its keys go to the sheet: Esc closes it, and the list's sheet does not come back.
    key(&mut st, &l, "escape");
    assert_eq!((st.layer, st.keys), (Layer::None, false));
}

#[test]
fn a_press_on_the_scrim_closes_the_sheet() {
    let l = live(vec![]);
    let mut st = on_page();
    assert_eq!(click(&mut st, &l, Click::Dismiss), None);
    assert_eq!((st.layer, st.editing), (Layer::None, Editing::None));
}

#[test]
fn question_mark_shows_the_keys_sheet_which_takes_every_key_and_esc_closes_it_first() {
    let l = live(vec![]);
    let mut st = opened(Section::Daemon);
    assert!(scene(&l, &st).keys.is_none());
    key(&mut st, &l, "?");
    let k = scene(&l, &st).keys.unwrap();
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
    let Page::Daemon(Daemon { rows, shells }) = sheet(&l, &st).page else {
        panic!()
    };
    assert_eq!(shells, []);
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
    let Page::Daemon(Daemon { rows, .. }) = sheet(&l, &st).page else {
        panic!()
    };
    assert_eq!(rows[0].1, "Stopped");
}

#[test]
fn the_daemon_page_lists_every_running_shell_also_of_a_branch_that_is_gone() {
    use crate::chat::shells::tests::shell;
    use clerse_protocol::{Shell, ShellStatus};
    let mut l = three();
    let project = l.projects[0].clone();
    let chat = l.nodes[&project.id][0].clone();
    let of = |id, parent_node_id, chat_id| Shell {
        project_id: project.id,
        chat_id,
        parent_node_id,
        started_at: l.now_ms - 123_000,
        ..shell(id, ShellStatus::Running)
    };
    l.shells = vec![
        of(1, chat.id, chat.id),
        of(2, 999, chat.id),
        of(3, 999, 998),
    ];
    let mut st = opened(Section::Daemon);
    let Page::Daemon(d) = sheet(&l, &st).page else {
        panic!()
    };
    let places: Vec<_> = d.shells.iter().map(|s| s.place.as_str()).collect();
    let title =
        (chat.content.title.clone()).unwrap_or_else(|| crate::derive::title_of(&chat.content.text));
    assert_eq!(places[0], format!("{} \u{b7} {title}", project.name));
    assert!(places[1].ends_with("its branch was deleted"));
    assert!(places[2].ends_with("its chat was deleted"));
    assert_eq!(
        (&*d.shells[1].command, &*d.shells[1].time),
        ("npm run s2", "2m 3s")
    );
    assert_eq!(
        click(&mut st, &l, Click::StopShell(2)),
        Some(Action::Send(Call::ShellStop { shell_id: 2 }))
    );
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
    for n in ["menu-1", "misc-7"] {
        let sc = menu_fixtures::load(n).unwrap();
        assert_eq!(sc.validate(), Ok(()), "{n}");
        assert_ne!(sc.backdrop, Backdrop::Live);
    }
}

fn usage_page(l: &Live, st: &MenuState) -> Vec<Usage> {
    match sheet(l, st).page {
        Page::Usage(u) => u.accounts,
        p => panic!("{p:?}"),
    }
}

fn add_account_row(l: &Live, st: &MenuState) -> AddAccount {
    match sheet(l, st).page {
        Page::Usage(u) => u.add,
        p => panic!("{p:?}"),
    }
}

fn type_in(st: &mut MenuState, l: &Live, text: &str) {
    for c in text.chars() {
        assert_eq!(key(st, l, &c.to_string()), None);
    }
}

/// A limit of an account: used `used`, resetting `min` minutes from [`NOW`].
fn window(id: &str, label: &str, used: f64, min: i64) -> clerse_protocol::UsageWindow {
    clerse_protocol::UsageWindow {
        id: id.into(),
        label: label.into(),
        group: None,
        used,
        resets_at: Some(NOW + min * MIN),
    }
}

/// `account`'s report, `ago` minutes old.
fn report(
    account: AccountId,
    ago: i64,
    windows: Vec<clerse_protocol::UsageWindow>,
) -> AccountUsage {
    AccountUsage {
        account_id: account,
        windows,
        received_at: NOW - ago * MIN,
        refresh_failed: false,
    }
}

fn row(label: &str, resets: &str, percent: u8) -> UsageRow {
    UsageRow {
        label: label.into(),
        resets: resets.into(),
        percent,
    }
}

/// H7c, P10 (menu.js 739-746): every window the CLI reported is a row, in its order and words,
/// with the models it counts before its label, `updated {ago}`, and the empty state while no
/// report has arrived (one without a window is none).
#[test]
fn the_usage_page_shows_every_reported_window_or_the_empty_state() {
    let mut l = live(vec![]);
    let st = opened(Section::Usage);
    assert_eq!(
        sheet(&l, &st).subtitle,
        "Your plan limits, as each provider's CLI reports them."
    );
    for usage in [vec![], vec![report(1, 0, vec![])]] {
        l.usage = usage;
        let page = usage_page(&l, &st);
        let [empty] = &page[..] else {
            panic!("{page:?}")
        };
        assert_eq!((empty.account, empty.name.as_str()), (1, "Claude Code"));
        assert_eq!((empty.updated.as_str(), empty.summary.as_str()), ("", ""));
        assert!(empty.rows.is_empty() && !empty.shut && !empty.focused);
    }

    // NOW in live tests is 2025-11-24 16:00:00 UTC (Monday).
    let mut windows = vec![
        window("five_hour", "Current session", 0.344, 3 * 60 + 12),
        window("seven_day", "This week", 0.206, 7 * 24 * 60 - 7 * 60),
        window(
            "seven_day_overage_included",
            "This week, extra usage included",
            0.5,
            60,
        ),
        window("weekly", "Weekly limit", 0.12, 90),
    ];
    windows[3].group = Some("Gemini Models".into());
    l.usage = vec![report(1, 2, windows)];
    let page = usage_page(&l, &st);
    assert_eq!(
        (page[0].updated.as_str(), page[0].summary.as_str()),
        ("updated 2 min ago", "")
    );
    assert_eq!(
        page[0].rows,
        [
            row("Current session", "Resets in 3 h 12 min", 34),
            row("This week", "Resets Mon 9:00", 21),
            row("This week, extra usage included", "Resets in 1 h", 50),
            row(
                "Gemini Models \u{00b7} Weekly limit",
                "Resets in 1 h 30 min",
                12
            ),
        ]
    );
}

/// Limits go old by themselves: after 15 minutes, or when their CLI was asked and did not say, they
/// are the last known. The text changes with the minute only.
#[test]
fn old_limits_and_those_that_could_not_be_had_again_are_marked() {
    let mut l = live(vec![]);
    let st = opened(Section::Usage);
    let five = || vec![window("five_hour", "Current session", 0.34, 60)];
    for (min, failed, updated, old) in [
        (0, false, "updated just now", false),
        (15, false, "updated 15 min ago", false),
        (16, false, "last known 16 min ago", true),
        (2, true, "last known 2 min ago", true),
    ] {
        l.usage = vec![report(1, min, five())];
        l.usage[0].refresh_failed = failed;
        let page = usage_page(&l, &st);
        assert_eq!((page[0].updated.as_str(), page[0].old), (updated, old));
        assert_eq!(page[0].rows[0].percent, 34, "the number stays");
        l.now_ms += 59_000;
        let later = &usage_page(&l, &st)[0];
        if min < 15 {
            assert_eq!(later.updated, updated, "not before the minute is full");
        }
        l.now_ms -= 59_000;
    }
}

/// The reset line goes by the time left, whatever the window: under a day how long, else the day
/// and time. A share outside 0 to 1 stays on the bar.
#[test]
fn a_usage_rows_reset_line_goes_by_the_time_left() {
    let mut l = live(vec![]);
    let st = opened(Section::Usage);
    for (id, used, min, resets, percent) in [
        ("seven_day", 0.5, 5 * 60, "Resets in 5 h", 50),
        ("five_hour", 0.09, 4 * 60 + 5, "Resets in 4 h 05 min", 9),
        ("five_hour", 1.4, 45, "Resets in 45 min", 100),
        ("five_hour", -0.2, 2 * 60, "Resets in 2 h", 0),
        ("seven_day", 0.5, 24 * 60 - 1, "Resets in 23 h 59 min", 50),
        ("five_hour", 0.5, 24 * 60, "Resets Tue 16:00", 50),
        ("five_hour", 0.95, -1, "Reset, no report since", 0),
    ] {
        l.usage = vec![report(1, 0, vec![window(id, "Limit", used, min)])];
        assert_eq!(
            usage_page(&l, &st)[0].rows,
            [row("Limit", resets, percent)],
            "{id} {min}"
        );
    }
    // Its CLI does not say when.
    l.usage[0].windows[0].resets_at = None;
    assert_eq!(usage_page(&l, &st)[0].rows, [row("Limit", "", 95)]);
}

/// H7fix #3: advancing the fake clock past a Usage window's `resets_at` replaces its stale
/// percentage and old reset time with `0%` and `Reset, no report since` (including in the folded
/// summary), each window on its own.
#[test]
fn expired_usage_windows_show_zero_percent_and_stale_reset_line() {
    let mut l = live(vec![]);
    l.usage = vec![report(
        1,
        5,
        vec![
            window("five_hour", "Current session", 0.95, 10),
            window("seven_day", "This week", 0.62, 2 * 60),
        ],
    )];
    let mut st = opened(Section::Usage);
    st.sheet.usage_shut.insert(1);
    const GONE: &str = "Reset, no report since";
    for (min, session, week, summary) in [
        (
            0,
            ("Resets in 10 min", 95),
            ("Resets in 2 h", 62),
            "95% \u{00b7} 62%",
        ),
        // At the exact boundary the session has reset; the week goes on.
        (
            10,
            (GONE, 0),
            ("Resets in 1 h 50 min", 62),
            "0% \u{00b7} 62%",
        ),
        (3 * 60, (GONE, 0), (GONE, 0), "0% \u{00b7} 0%"),
    ] {
        l.now_ms = NOW + min * MIN;
        let page = usage_page(&l, &st);
        assert_eq!(
            page[0].rows,
            [
                row("Current session", session.0, session.1),
                row("This week", week.0, week.1),
            ]
        );
        assert_eq!(page[0].summary, summary);
    }
}

/// Two accounts, both with a report.
fn two_accounts() -> Live {
    let mut l = live(vec![]);
    l.accounts.push(crate::fixtures::account(2, "Work"));
    // The daemon's order is not the page's: that is the account list's.
    l.usage = vec![
        report(
            2,
            6,
            vec![window("five_hour", "Current session", 0.72, 140)],
        ),
        report(
            1,
            0,
            vec![
                window("five_hour", "Current session", 0.34, 180),
                window("seven_day", "This week", 0.21, 24 * 60),
            ],
        ),
    ];
    l
}

/// P10: a block per account in the account list's order, each with its own report, age and fold;
/// an account without a report has its header and the empty card.
#[test]
fn each_account_has_its_own_usage_block_and_fold() {
    let mut l = two_accounts();
    l.accounts.push(crate::fixtures::account(3, "Spare"));
    let mut st = opened(Section::Usage);
    click(&mut st, &l, Click::UsageFold(2));
    let page = usage_page(&l, &st);
    let of = |u: &Usage| (u.account, u.name.clone(), u.updated.clone(), u.shut);
    assert_eq!(
        page.iter().map(of).collect::<Vec<_>>(),
        [
            (1, "Claude Code".into(), "updated just now".into(), false),
            (2, "Work".into(), "updated 6 min ago".into(), true),
            (3, "Spare".into(), String::new(), false),
        ]
    );
    let summaries: Vec<&str> = page.iter().map(|u| u.summary.as_str()).collect();
    assert_eq!(summaries, ["", "72%", ""]);
    assert!(page[2].rows.is_empty());
    // A fold is the account's, not its row's.
    l.accounts.remove(0);
    let shut: Vec<bool> = usage_page(&l, &st).iter().map(|u| u.shut).collect();
    assert_eq!(shut, [true, false]);
}

/// H7c, P10 (menu.js `setKey` 1136-1144, `ufold` 984): entering Usage puts the focus on the first
/// account; j / k move and stop at the ends; Enter / Space toggle its fold, h folds, l opens; a
/// click folds the account it is on and puts the focus there.
#[test]
fn the_usage_headers_fold_by_keys_and_click() {
    let l = two_accounts();
    let mut st = opened(Section::Usage);
    assert_eq!(scene(&l, &st).cursors(), ["Usage"]);
    key(&mut st, &l, "l");
    assert_eq!(st.sheet.zone, SheetZone::Page);
    for (k, at) in [
        ("k", "Claude Code"),
        ("j", "Work"),
        ("down", AddAccount::LABEL),
        ("j", AddAccount::LABEL),
        ("up", "Work"),
        ("k", "Claude Code"),
        ("j", "Work"),
    ] {
        key(&mut st, &l, k);
        assert_eq!(scene(&l, &st).cursors(), [at], "{k}");
    }
    for (k, shut) in [
        ("enter", true),
        (" ", false),
        ("space", true),
        ("space", false),
        ("h", true),
        ("h", true),
        ("right", false),
        ("l", false),
    ] {
        key(&mut st, &l, k);
        let shuts: Vec<bool> = usage_page(&l, &st).iter().map(|u| u.shut).collect();
        assert_eq!(shuts, [false, shut], "{k}");
    }
    // Esc and ctrl-h leave the page.
    key(&mut st, &l, "escape");
    assert_eq!(st.sheet.zone, SheetZone::Nav);
    assert_eq!(scene(&l, &st).cursors(), ["Usage"]);
    click(&mut st, &l, Click::UsageFold(1));
    assert_eq!(scene(&l, &st).cursors(), ["Claude Code"]);
    let page = usage_page(&l, &st);
    assert_eq!((page[0].shut, page[1].shut), (true, false));
    assert_eq!(page[0].summary, "34% \u{00b7} 21%");
    key(&mut st, &l, "ctrl-h");
    assert_eq!(st.sheet.zone, SheetZone::Nav);
    // An account this app does not have: nothing.
    click(&mut st, &l, Click::UsageFold(9));
    assert_eq!(st.sheet.zone, SheetZone::Nav);
}

/// D4: a double click on an account's name edits it in place; Enter and a press elsewhere send the
/// new name for that account, Esc and an empty or unchanged name send nothing.
#[test]
fn an_accounts_name_is_edited_in_its_header() {
    let l = two_accounts();
    let name = |id, name: &str| {
        Some(Action::Send(Call::AccountUpdate {
            account_id: id,
            name: Some(name.into()),
            bin: None,
            config_dir: None,
        }))
    };
    let renaming = |st: &MenuState| -> Vec<Option<String>> {
        usage_page(&l, st).into_iter().map(|u| u.renaming).collect()
    };
    let mut st = opened(Section::Usage);
    click(&mut st, &l, Click::AccountName(2));
    assert_eq!(renaming(&st), [None, Some("Work".into())]);
    assert_eq!(scene(&l, &st).cursors(), ["Work"]);
    // Letters that are keys of the page are text here.
    type_in(&mut st, &l, "jh");
    assert_eq!(key(&mut st, &l, "enter"), name(2, "Workjh"));
    assert_eq!(renaming(&st), [None, None]);

    click(&mut st, &l, Click::AccountName(1));
    type_in(&mut st, &l, "!");
    assert_eq!(
        click(&mut st, &l, Click::FieldAway),
        name(1, "Claude Code!")
    );

    for keys in [
        &["x", "escape"][..],
        &["enter"],
        &["x", "backspace", "enter"],
    ] {
        click(&mut st, &l, Click::AccountName(2));
        for k in keys {
            assert_eq!(key(&mut st, &l, k), None, "{keys:?}");
        }
        assert_eq!(st.editing, Editing::None);
    }
    click(&mut st, &l, Click::AccountName(2));
    st.text = "  ".into();
    assert_eq!(key(&mut st, &l, "enter"), None);
    // Leaving the page takes the field with it, and an account this app does not have has none.
    click(&mut st, &l, Click::AccountName(2));
    click(&mut st, &l, Click::Section(Section::Daemon));
    assert_eq!((st.editing, st.text.as_str()), (Editing::None, ""));
    let mut st = opened(Section::Usage);
    click(&mut st, &l, Click::AccountName(9));
    assert_eq!(st.editing, Editing::None);
}

/// D4: "Add a Claude account" opens a name and a folder; Enter goes on to the folder, then sends
/// both once. A refusal is shown and keeps the text; the form closes when the daemon took it, and
/// the account's block is not the form's to draw.
#[test]
fn an_account_is_added_with_a_name_and_a_folder_and_a_refusal_keeps_the_text() {
    let l = two_accounts();
    let mut st = opened(Section::Usage);
    click(&mut st, &l, Click::AddAccount);
    type_in(&mut st, &l, "Spare");
    assert_eq!(key(&mut st, &l, "enter"), None);
    type_in(&mut st, &l, "/home/me/.claude-3");
    let sent = Some(Action::Send(Call::AccountAdd {
        driver: Driver::Claude,
        name: "Spare".into(),
        bin: None,
        config_dir: Some("/home/me/.claude-3".into()),
    }));
    assert_eq!(key(&mut st, &l, "enter"), sent);
    assert_eq!(key(&mut st, &l, "enter"), None, "sent once");
    let Some(Action::Send(call)) = &sent else {
        unreachable!()
    };

    assert!(account_answered(&mut st, call, Some("already used".into())));
    let form = add_account_row(&l, &st).form.expect("open");
    let shown = AccountForm {
        name: "Spare".into(),
        folder: "/home/me/.claude-3".into(),
        on: Some(AccountField::Folder),
        refused: Some("Already used".into()),
        is_new: false,
    };
    assert_eq!(form, shown);
    // The next change takes the reason away; it can be sent again.
    key(&mut st, &l, "backspace");
    assert_eq!(add_account_row(&l, &st).form.expect("open").refused, None);
    type_in(&mut st, &l, "3");
    assert_eq!(key(&mut st, &l, "enter"), sent);
    assert!(account_answered(&mut st, call, None));
    assert_eq!(add_account_row(&l, &st).form, None);
    assert_eq!(st.editing, Editing::None);
    assert_eq!(usage_page(&l, &st).len(), 2);

    // By the keys: Enter on the row opens it, Esc closes it with its text, and an answer that
    // comes then has no form to be shown in.
    assert_eq!(scene(&l, &st).cursors(), [AddAccount::LABEL]);
    key(&mut st, &l, "enter");
    click(&mut st, &l, Click::AccountField(AccountField::Folder));
    type_in(&mut st, &l, "x");
    let Some(Action::Send(call)) = key(&mut st, &l, "enter") else {
        panic!("sent");
    };
    key(&mut st, &l, "escape");
    assert_eq!(add_account_row(&l, &st).form, None);
    assert!(!account_answered(&mut st, &call, Some("no".into())));
    // A click outside the sheet closes the open form first.
    click(&mut st, &l, Click::AddAccount);
    click(&mut st, &l, Click::Dismiss);
    assert_eq!(
        (st.layer, st.sheet.adding.is_none()),
        (Layer::Settings, true)
    );
}

fn cost_page(l: &Live, st: &MenuState) -> (String, Cost) {
    let sh = sheet(l, st);
    let Page::Cost(c) = sh.page else {
        panic!("expected Cost page");
    };
    (sh.subtitle, *c)
}

/// H7d: formatting helpers (`cents`, `money`, `ctok`) match `docs/artifact/menu.js` 585-587, with
/// sub-dollar headline precision so small real spend does not read `$0`.
#[test]
fn cost_formatting_matches_artifact_and_small_real_spend() {
    use crate::hub::live::settings::{format_cents, format_money, whole_tokens};
    assert_eq!(format_cents(0.0), "$0.00");
    assert_eq!(format_cents(14.824), "$14.82");
    assert_eq!(format_cents(1_234.56), "$1,234.56");
    assert_eq!(format_cents(1_234_567.89), "$1,234,567.89");
    assert_eq!(format_money(0.0), "$0");
    assert_eq!(format_money(0.42), "$0.42");
    assert_eq!(format_money(285.4), "$285");
    assert_eq!(format_money(1_240.0), "$1.2k");
    assert_eq!(whole_tokens(620), "620");
    assert_eq!(whole_tokens(5_200), "5k");
    assert_eq!(whole_tokens(190_000), "190k");
    assert_eq!(whole_tokens(14_300_000), "14.3M");
    assert_eq!(whole_tokens(2_400_000_000), "2.4B");
}

/// H7d: Cost empty state, populated state with tokens, missing-token `—` fallback, top 5 + Other
/// grouping, weekly axis ticks, average comparison deltas, `c` key and pill clicks.
#[test]
fn the_cost_page_renders_empty_populated_and_no_token_states_and_cycles_with_c() {
    use clerse_protocol::{CostCanvas, CostChat, CostDay, CostModel, CostReport, CostTokens};

    let mut l = live(vec![]);
    let mut st = opened(Section::Cost);
    // Read-only: l / ctrl-l / Enter stay in Nav.
    keys(&mut st, &l, &["l", "ctrl-l", "enter"]);
    assert_eq!(st.sheet.zone, SheetZone::Nav);
    assert_eq!(scene(&l, &st).cursors(), ["Cost"]);

    // Empty state before any report still shows a 30-day date range subtitle.
    let (sub, c) = cost_page(&l, &st);
    assert!(c.empty);
    assert!(sub.contains('\u{2013}') && sub.contains(','), "{sub}");

    // Populated report with 30 days, tokens, 7 canvases, 6 chats, 4 models.
    let start = "2026-11-09".parse::<jiff::civil::Date>().unwrap();
    let days: Vec<CostDay> = (0..30)
        .map(|i| {
            let dt = start.checked_add(jiff::Span::new().days(i)).unwrap();
            let usd = match i {
                0 => 0.0,
                14 => 10.0, // right on average of 10.0
                20 => 20.0, // 100% above average
                _ => 10.0,
            };
            CostDay {
                day: dt.to_string(),
                usd,
            }
        })
        .collect();
    let total_usd: f64 = days.iter().map(|d| d.usd).sum(); // 29*10 + 10 = 300.0 -> avg = 10.0
    assert!((total_usd - 300.0).abs() < 1e-9);
    let report = CostReport {
        turns_without_cost: 0,
        total_usd,
        days,
        tokens: Some(CostTokens {
            input_uncached: 1_500_000,
            input_cached: 48_500_000,
            output: 200_000,
            cache_saved_usd: Some(1_300.0),
        }),
        by_canvas: (1..=7)
            .map(|i| CostCanvas {
                project_id: i,
                name: format!("proj-{i}"),
                chats: if i == 1 { 1 } else { i as u32 },
                branches: if i == 1 {
                    0
                } else if i == 2 {
                    1
                } else {
                    3
                },
                usd: 100.0 - i as f64 * 10.0,
                tokens: if i == 7 {
                    None
                } else {
                    Some(i as u64 * 1_000_000)
                },
            })
            .collect(),
        by_chat: (1..=6)
            .map(|i| CostChat {
                root_node: i,
                name: format!("Chat {i}"),
                project_id: 1,
                project_name: "clerse".into(),
                branches: if i == 1 { 0 } else { 2 },
                usd: 60.0 - i as f64 * 5.0,
                tokens: Some(500_000),
            })
            .collect(),
        by_model: vec![
            CostModel {
                model: "claude-opus-5-5".into(),
                usd: 200.0,
                tokens: Some(30_000_000),
            },
            CostModel {
                model: "claude-sonnet-5-5".into(),
                usd: 100.0,
                tokens: None,
            },
        ],
    };
    l.cost_report = Some(report.clone());
    assert_eq!(scene(&l, &st).validate(), Ok(()));

    let (sub, c) = cost_page(&l, &st);
    assert!(!c.empty);
    assert_eq!(sub, "Nov 9 \u{2013} Dec 8, 2026");
    assert_eq!(c.total, "$300");
    assert_eq!(c.provider_sub, "100% \u{00b7} 50.2M tokens");
    assert_eq!(c.token_cells[0].value, "1.5M");
    assert_eq!(c.token_cells[0].sub, "3% of input");
    assert_eq!(c.token_cells[1].value, "48.5M");
    assert_eq!(c.token_cells[1].sub, "97% of input \u{00b7} saved $1.3k");
    assert_eq!(c.token_cells[2].value, "200k");
    assert_eq!(c.token_cells[2].sub, "");
    assert_eq!(c.y_max, "$20");
    assert_eq!(c.avg_cents, "$10.00");
    // Weekly axis labels every 7th day counting back from today (indices 1, 8, 15, 22, 29).
    let labeled: Vec<(usize, &str)> = c
        .days
        .iter()
        .enumerate()
        .filter(|(_, d)| !d.axis.is_empty())
        .map(|(i, d)| (i, d.axis.as_str()))
        .collect();
    assert_eq!(
        labeled,
        [
            (1, "Nov 10"),
            (8, "Nov 17"),
            (15, "Nov 24"),
            (22, "Dec 1"),
            (29, "Dec 8")
        ]
    );
    assert_eq!(c.days[0].vs_avg_pct, -100);
    assert_eq!(c.days[14].vs_avg_pct, 0);
    assert_eq!(c.days[20].vs_avg_pct, 100);
    assert_eq!(c.days[29].tip_date, "Tue, Dec 8");

    // Canvas view: top 5 + Other ("2 more canvases"), singular/plural details.
    assert_eq!(c.by, CostBy::Canvas);
    assert_eq!(c.rows.len(), 6);
    assert_eq!(c.rows[0].detail, "1 chat");
    assert_eq!(c.rows[1].detail, "2 chats \u{00b7} 1 branch");
    assert_eq!(c.rows[2].detail, "3 chats \u{00b7} 3 branches");
    assert_eq!(c.rows[5].name, "Other");
    assert_eq!(c.rows[5].detail, "2 more canvases");
    assert_eq!(c.rows[5].tokens, "6.0M");
    assert!(c.rows[5].other);

    // `c` cycles Canvas -> Section -> Model -> Canvas.
    key(&mut st, &l, "c");
    let (_, c) = cost_page(&l, &st);
    assert_eq!(c.by, CostBy::Section);
    assert_eq!(c.rows.len(), 6);
    assert_eq!(c.rows[0].detail, "clerse");
    assert_eq!(c.rows[1].detail, "clerse \u{00b7} 2 branches");
    assert_eq!(c.rows[5].detail, "1 more chat");

    key(&mut st, &l, "c");
    let (_, c) = cost_page(&l, &st);
    assert_eq!(c.by, CostBy::Model);
    assert_eq!(c.rows.len(), 2);
    assert!(c.rows[0].show_icon);
    assert_eq!(c.rows[0].detail, "Claude Code");
    assert_eq!(c.rows[1].tokens, "\u{2014}");

    key(&mut st, &l, "c");
    assert_eq!(st.sheet.cost_by, CostBy::Canvas);

    // Click pill selects directly.
    click(&mut st, &l, Click::CostBy(CostBy::Model));
    assert_eq!(st.sheet.cost_by, CostBy::Model);

    // No recorded tokens at all -> token card and Tokens column show `—`, provider tile shows `100%`.
    let mut no_tok = report;
    no_tok.tokens = None;
    for m in &mut no_tok.by_model {
        m.tokens = None;
    }
    l.cost_report = Some(no_tok);
    let (_, c) = cost_page(&l, &st);
    assert_eq!(c.provider_sub, "100%");
    assert!(
        c.token_cells
            .iter()
            .all(|cell| cell.value == "\u{2014}" && cell.sub.is_empty())
    );
    assert!(c.rows.iter().all(|r| r.tokens == "\u{2014}"));
}

/// Codex tells tokens and no price: the page shows them and makes no money up; beside Claude's
/// money it says how many replies that leaves out, and Claude's tile counts Claude's tokens.
#[test]
fn the_cost_page_shows_tokens_without_a_price() {
    use clerse_protocol::{CostCanvas, CostDay, CostModel, CostReport, CostTokens};
    let model = |model: &str, usd, tokens| CostModel {
        model: model.into(),
        usd,
        tokens: Some(tokens),
    };
    let mut l = live(vec![]);
    let mut st = opened(Section::Cost);
    l.cost_report = Some(CostReport {
        turns_without_cost: 2,
        days: vec![CostDay {
            day: "2026-12-08".into(),
            usd: 0.,
        }],
        tokens: Some(CostTokens {
            input_uncached: 1_000_000,
            input_cached: 3_000_000,
            output: 200_000,
            cache_saved_usd: None,
        }),
        by_canvas: vec![CostCanvas {
            project_id: 1,
            name: "logq".into(),
            chats: 1,
            branches: 0,
            usd: 0.,
            tokens: Some(4_200_000),
        }],
        by_model: vec![model("gpt-6.2", 0., 4_200_000)],
        ..Default::default()
    });
    assert_eq!(scene(&l, &st).validate(), Ok(()));
    let (_, c) = cost_page(&l, &st);
    assert_eq!((c.empty, c.priced), (false, false));
    assert_eq!(c.total, "4.2M tokens");
    assert_eq!(c.note.as_deref(), Some("no price reported"));
    let row = |c: &Cost, i: usize| {
        let r = &c.rows[i];
        [&r.name, &r.detail, &r.cost, &r.share, &r.tokens].map(String::clone)
    };
    let dash = "\u{2014}";
    assert_eq!(row(&c, 0), ["logq", "1 chat", dash, dash, "4.2M"]);

    let rep = l.cost_report.as_mut().unwrap();
    rep.total_usd = 5.;
    rep.days[0].usd = 5.;
    rep.by_model = vec![
        model("claude-opus-5-5", 5., 1_200_000),
        model("gpt-6.2", 0., 3_000_000),
    ];
    click(&mut st, &l, Click::CostBy(CostBy::Model));
    let (_, c) = cost_page(&l, &st);
    assert!(c.priced);
    assert_eq!(
        c.note.as_deref(),
        Some("without 2 replies, whose price is unknown")
    );
    assert_eq!(c.provider_sub, "100% \u{00b7} 1.2M tokens");
    assert_eq!(c.rows[0].share, "100.0%");
    let (name, says) = ("gpt-6.2", "No price reported");
    assert_eq!(row(&c, 1), [name, says, dash, dash, "3.0M"]);
    assert!(c.rows[0].show_icon && !c.rows[1].show_icon);
}

/// A row per folder the user was asked about; a click on its answer gives the other one.
#[test]
fn a_folders_answer_is_a_row_and_a_click_turns_it_round() {
    use clerse_protocol::{FolderAnswered, FolderChoice};
    let mut l = with_rules();
    let mut st = opened(Section::Permissions);
    assert!(perms(&l, &st).folders.is_empty());
    l.folders = vec![FolderAnswered {
        project_id: 2,
        driver: clerse_protocol::Driver::Claude,
        claude: FolderChoice::Yes,
    }];
    let start_anyway = FolderAnswered {
        project_id: 1,
        driver: clerse_protocol::Driver::Antigravity,
        claude: FolderChoice::Yes,
    };
    l.folders.insert(0, start_anyway);
    let rows = perms(&l, &st).folders;
    assert_eq!(rows.len(), 1, "there is no other answer about Antigravity");
    assert_eq!((rows[0].project.as_str(), rows[0].used), ("dotfiles", true));
    let turned = Action::Send(Call::FolderAnswer {
        project_id: 2,
        driver: clerse_protocol::Driver::Claude,
        claude: FolderChoice::No,
        seen: None,
    });
    assert_eq!(click(&mut st, &l, Click::Folder(2)), Some(turned));
    assert_eq!(click(&mut st, &l, Click::Folder(1)), None);
}

/// The first form is closed before its answer; the second one was sent and waits for its own, also
/// when something was typed in it since.
#[test]
fn the_answer_to_a_closed_form_does_not_count_for_the_next_one() {
    let l = two_accounts();
    let mut st = opened(Section::Usage);
    let send = |st: &mut MenuState, name: &str| -> Call {
        click(st, &l, Click::AddAccount);
        type_in(st, &l, name);
        key(st, &l, "enter");
        type_in(st, &l, &format!("/home/me/{name}"));
        match key(st, &l, "enter") {
            Some(Action::Send(call)) => call,
            other => panic!("{other:?}"),
        }
    };
    let first = send(&mut st, "First");
    key(&mut st, &l, "escape");
    let second = send(&mut st, "Second");
    assert!(!account_answered(&mut st, &first, None)); // the first was added
    let form = add_account_row(&l, &st).form.expect("still waits");
    assert_eq!(form.name, "Second");
    type_in(&mut st, &l, "x");
    assert!(account_answered(&mut st, &second, None));
    assert_eq!(add_account_row(&l, &st).form, None);
}

/// A folder that is not there is said, not refused. It is looked for once per change.
#[test]
fn the_form_says_when_its_folder_is_not_there() {
    let l = two_accounts();
    let mut st = opened(Section::Usage);
    click(&mut st, &l, Click::AccountField(AccountField::Folder));
    let looks = std::cell::Cell::new(0);
    let is_new = |st: &mut MenuState| {
        look_for_folder(st, |f| {
            looks.set(looks.get() + 1);
            f == Path::new("/home/me/a")
        });
        add_account_row(&l, st).form.expect("open").is_new
    };
    assert!(!is_new(&mut st), "nothing is typed");
    assert!(paste_text(&mut st, " /home/me/\n"));
    assert!(is_new(&mut st));
    type_in(&mut st, &l, "a");
    assert!(!is_new(&mut st));
    assert!(!is_new(&mut st));
    assert_eq!(looks.get(), 2);
    type_in(&mut st, &l, "b");
    assert!(is_new(&mut st));
    assert!(key(&mut st, &l, "enter").is_some(), "sent all the same");
}

/// The cursor stays on its rule when the list changes, and half a `d d` counts no more.
#[test]
fn d_d_removes_the_rule_that_was_looked_at() {
    let mut l = with_rules();
    let mut st = on_page();
    keys(&mut st, &l, &["j", "j", "j", "d"]);
    let old = l.allow_rules.clone();
    let new = AllowRule {
        id: 9,
        ..old[0].clone()
    };
    l.allow_rules.insert(0, new);
    rules_changed(&mut st, &old, &l.allow_rules);
    assert_eq!(key(&mut st, &l, "d"), None, "the first one again");
    let Some(Action::Do { redo, .. }) = key(&mut st, &l, "d") else {
        panic!("nothing is removed")
    };
    assert_eq!(redo, [Call::AllowRuleDelete { rule_id: 6 }]);
}
