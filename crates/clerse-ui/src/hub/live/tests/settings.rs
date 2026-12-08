use super::*;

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

#[test]
fn settings_edit_the_timeout_and_the_model_only() {
    let mut l = live(vec![]);
    let mut st = on_page();
    let p = perms(&l, &st);
    assert_eq!(
        (p.timeout.value, p.timeout.min, p.timeout.focused),
        (60, 1, true)
    );
    assert_eq!(p.model.as_ref().unwrap().value, "claude's default");
    assert!(!format!("{p:?}").contains("claude_bin"));
    // No invented data: misc-7's toggles, rules and per-tool timeouts are absent.
    assert!(p.toggles.is_empty() && p.always_allow.rows.is_empty());
    assert!(p.tool_timeouts.rows.is_empty() && p.when_passes.label.is_empty());
    assert_eq!(
        key(&mut st, &l, "l"),
        Some(set("permission_timeout_secs", json!(65)))
    );
    l.timeout_secs = Some(3);
    assert_eq!(
        key(&mut st, &l, "h"),
        Some(set("permission_timeout_secs", json!(1)))
    );
    l.timeout_secs = Some(TIMEOUT_MAX);
    assert_eq!(
        key(&mut st, &l, "l"),
        Some(set("permission_timeout_secs", json!(TIMEOUT_MAX)))
    );
    assert_eq!(perms(&l, &st).timeout.max, TIMEOUT_MAX as u32);
    // The model: j, Enter, edit, Enter.
    l.model = Some("opus".into());
    keys(
        &mut st,
        &l,
        &[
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
    keys(&mut st, &l, &["j", "enter", "x"]);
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
        (SheetZone::Page, 1, Some(0))
    );
    assert!(perms(&l, &st).model.unwrap().focused);
}

#[test]
fn the_keys_sheet_takes_the_keys_from_a_field_open_under_it() {
    let l = live(vec![]);
    let mut st = on_page();
    keys(&mut st, &l, &["j", "enter", "x"]);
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
    keys(&mut st, &l, &["j", "enter", "x"]);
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

#[test]
fn the_permissions_page_shows_the_two_live_rows() {
    // Over the live screen, as the Hub draws it: valid, two rows, no sample data.
    let l = live(vec![]);
    let mut st = on_page();
    st.row = 1;
    let sc = scene(&l, &st);
    assert_eq!(sc.validate(), Ok(()));
    assert_eq!(sc.cursors(), ["Model"]);
    let p = perms(&l, &st);
    assert_eq!(p.timeout.value, 60);
    assert!(p.toggles.is_empty() && p.tool_timeouts.rows.is_empty());
    assert!(p.when_passes.label.is_empty());
}
