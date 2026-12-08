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

#[test]
fn settings_edit_the_timeout_and_the_model_only() {
    let mut l = live(vec![]);
    let mut st = MenuState {
        layer: Layer::Settings,
        ..MenuState::default()
    };
    let s = sheet(&l, &st);
    assert_eq!(
        (s.timeout.value, s.timeout.min, s.timeout.focused),
        (60, 1, true)
    );
    assert_eq!(s.model.as_ref().unwrap().value, "claude's default");
    assert!(!format!("{s:?}").contains("claude_bin"));
    // No invented data: misc-7's toggles, rules, per-tool timeouts and other pages are absent.
    assert!(s.toggles.is_empty() && s.always_allow.rows.is_empty());
    assert!(s.tool_timeouts.rows.is_empty() && s.when_passes.label.is_empty());
    assert_eq!(s.nav.len(), 1);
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
    assert_eq!(sheet(&l, &st).timeout.max, TIMEOUT_MAX as u32);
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
    let m = sheet(&l, &st).model.unwrap();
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
    // h / l on the model row change nothing; esc closes the sheet.
    assert_eq!(keys(&mut st, &l, &["h", "l", "escape"]), []);
    assert_eq!(st.layer, Layer::None);
}

#[test]
fn fixture_scenes_are_untouched() {
    // The live additions are None / empty in every fixture.
    for n in ["menu-1", "menu-4", "misc-6", "misc-7"] {
        let sc = menu_fixtures::load(n).unwrap();
        assert_eq!(sc.validate(), Ok(()), "{n}");
        assert_ne!(sc.backdrop, Backdrop::Live);
    }
    let Some(Overlay::Settings(s)) = menu_fixtures::load("misc-7").unwrap().overlay else {
        panic!()
    };
    assert!(s.model.is_none());
}

#[test]
fn the_bare_sheet_shows_the_two_live_rows() {
    // What the sheet falls back to if misc-7 does not load: valid, two rows, no sample data.
    let st = MenuState {
        layer: Layer::Settings,
        row: 1,
        ..MenuState::default()
    };
    let l = live(vec![]);
    let s = live_sheet(bare_settings(), &l, &st);
    // Over the live screen, as the Hub draws it.
    let sc = MenuScene {
        overlay: Some(Overlay::Settings(Box::new(s.clone()))),
        ..scene(&l, &st)
    };
    assert_eq!(sc.validate(), Ok(()));
    assert_eq!(sc.cursors(), ["Model"]);
    assert_eq!(s.timeout.value, 60);
    assert!(s.toggles.is_empty() && s.tool_timeouts.rows.is_empty());
    assert!(s.when_passes.label.is_empty());
}
