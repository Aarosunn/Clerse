use super::attempts::open_said;
use super::clear::{later, show_view};
use super::*;
use clerse_protocol::{EndReason, MAX_ATTACHMENTS, MAX_IMAGE_BYTES, MAX_TEXT_BYTES};
use clerse_theme::fonts::{MONO_FAMILY, UI_FAMILY};
use clerse_theme::tokens::{
    DANGER, SUGGEST_CLOSE_MS, TEXT, TEXT_SECONDARY, TYPE_LABEL, WEIGHT_BOLD, WEIGHT_MEDIUM,
    WEIGHT_REGULAR, WEIGHT_SEMIBOLD,
};
use gpui::{ExternalPaths, FileDropEvent};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const NO_FOLDERS: &str = "Folders can't be attached. Type @ to pick a file.";
const STAYS_MS: u64 = 6000;
const ARRIVES_MS: u64 = 1000;
const LINE: &str = "composer-status";

type App<'a> = (Entity<Workbench>, &'a mut VisualTestContext);

pub(super) fn one_chat(cx: &mut TestAppContext) -> App<'_> {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = open_said(cx);
    go_to(&wb, cx, 1);
    later(cx, ARRIVES_MS);
    (wb, cx)
}

fn two_chats(cx: &mut TestAppContext) -> App<'_> {
    let (wb, cx) = one_chat(cx);
    for n in [node(4, None, Role::User), node(5, Some(4), Role::Assistant)] {
        tell(&wb, cx, Event::NodeCreated { node: n });
    }
    go_to(&wb, cx, 1);
    (wb, cx)
}

fn new_chat(cx: &mut TestAppContext) -> App<'_> {
    super::zoom_places::with_fonts(cx);
    let (wb, cx) = super::sections::open_new_chat(cx);
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        l.ui.new_chat_size = None;
        l.dirty = true;
    });
    later(cx, ARRIVES_MS);
    (wb, cx)
}

fn tell(wb: &Entity<Workbench>, cx: &mut VisualTestContext, e: Event) {
    incoming(wb, cx, Incoming::msg(ServerMsg::event(e)));
    draw(cx);
}

fn turn_fails(wb: &Entity<Workbench>, cx: &mut VisualTestContext, node: NodeId) {
    let e = Event::Error {
        node_id: Some(node),
        message: "it broke".into(),
        reason: Some(EndReason::Crashed),
    };
    tell(wb, cx, e);
}

fn go_to(wb: &Entity<Workbench>, cx: &mut VisualTestContext, chat: WinId) {
    wb.update_in(cx, |t, w, cx| t.type_in(chat, w, cx));
    draw(cx);
}

fn status(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    wb.read_with(cx, |t, _| t.live_ref().unwrap().model.status.clone())
}

pub(super) fn inks(cx: &mut VisualTestContext, sel: &'static str) -> Vec<String> {
    let scale = cx.update(|w, _| w.scale_factor());
    let within = cx.debug_bounds(sel).unwrap_or_else(|| panic!("{sel}"));
    let within = within.map(|v| f32::from(v) * scale);
    let scene = cx.scene();
    let mut glyphs: Vec<_> = (scene.iter().filter_map(|line| drawn_at(line)))
        .filter(|([x, y, w, h], look)| {
            look.contains("sprite ") && within.contains(&point(x + w / 2., y + h / 2.))
        })
        .collect();
    glyphs.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let ink = |look: &str| look[look.find("Hsla").unwrap()..=look.find('}').unwrap()].to_string();
    glyphs.into_iter().map(|(_, look)| ink(look)).collect()
}

fn ink(token: u32) -> String {
    format!("{:?}", clerse_theme::tokens::color(token))
}

pub(super) fn letters(cx: &mut VisualTestContext, words: &str) -> usize {
    let style = gpui::TextStyle {
        font_family: clerse_theme::fonts::UI_FAMILY.into(),
        ..Default::default()
    };
    let runs = [style.to_run(words.len())];
    let system = cx.update(|w, _| w.text_system().clone());
    let line = system.shape_line(words.to_string().into(), px(TYPE_LABEL), &runs, None);
    (line.runs.iter().flat_map(|run| &run.glyphs))
        .filter(|g| !words[g.index..].starts_with(' '))
        .count()
}

pub(super) fn told(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Option<String> {
    draw(cx);
    let lines: Vec<_> = wb.read_with(cx, |t, cx| {
        (t.windows.values())
            .filter_map(|w| w.read(cx).status.clone())
            .map(|(words, _)| words)
            .collect()
    });
    assert!(lines.len() < 2, "{lines:?}");
    lines.into_iter().next()
}

fn calm(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
    let Some(words) = told(wb, cx) else {
        return "nothing".into();
    };
    let drawn = inks(cx, LINE).len();
    assert_eq!(
        drawn,
        letters(cx, &words),
        "these words, whole and alone: {words}"
    );
    words
}

fn drop_on_box(wb: &Entity<Workbench>, cx: &mut VisualTestContext, paths: &[PathBuf]) {
    let position = wb.update_in(cx, |t, w, cx| t.input.read(cx).on_screen(w).center());
    let paths = ExternalPaths(paths.to_vec().into());
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Submit { position });
}

fn unread(wb: &Entity<Workbench>, cx: &mut VisualTestContext, paths: &[PathBuf]) {
    wb.update_in(cx, |t, w, cx| t.attach_paths(paths, false, w, cx));
}

fn a_file(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn a_folder(dir: &TempDir) -> PathBuf {
    let path = dir.path().join("src");
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn list_opens(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
    let files = vec!["src/a.rs".to_string()];
    wb.update_in(cx, |t, w, cx| t.show_mention(files, w, cx));
    draw(cx);
    assert!(wb.read_with(cx, |t, _| t.slash.shows()));
}

#[gpui::test]
fn a_folder_dropped_with_a_file_is_one_calm_line_that_goes_by_itself(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    for empty in [false, true] {
        let (wb, cx) = match empty {
            true => new_chat(cx),
            false => one_chat(cx),
        };
        drop_on_box(&wb, cx, &[a_file(&dir, "a.txt", b"one")]);
        later(cx, ARRIVES_MS);
        assert_eq!(told(&wb, cx), None);
        let at = cx.debug_bounds("composer-box");
        drop_on_box(&wb, cx, &[a_folder(&dir), a_file(&dir, "b.txt", b"two")]);
        assert_eq!(calm(&wb, cx), NO_FOLDERS, "empty: {empty}");
        let chips = super::composer::chip_names(&wb, cx);
        assert_eq!(chips, ["a.txt", "b.txt"]);
        assert_eq!(status(&wb, cx), "");
        assert_eq!(cx.debug_bounds("composer-box"), at, "nothing moves");
        later(cx, STAYS_MS - 100);
        assert_eq!(calm(&wb, cx), NO_FOLDERS, "time to read it");
        later(cx, 200);
        assert_eq!(told(&wb, cx), None, "empty: {empty}");
        assert_eq!(cx.debug_bounds("composer-box"), at, "nothing moves");
    }
}

#[gpui::test]
fn a_folder_dropped_under_an_open_list_is_told_when_the_list_closes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    for closed_by in ["escape", "space"] {
        let (wb, cx) = two_chats(cx);
        list_opens(&wb, cx);
        drop_on_box(&wb, cx, &[a_folder(&dir)]);
        assert_eq!(told(&wb, cx), None, "the list is over it");
        later(cx, 2 * STAYS_MS);
        assert_eq!(told(&wb, cx), None);
        cx.simulate_keystrokes(closed_by);
        assert!(!wb.read_with(cx, |t, _| t.slash.shows()));
        later(cx, SUGGEST_CLOSE_MS);
        draw(cx);
        assert_eq!(calm(&wb, cx), NO_FOLDERS, "{closed_by} closed the list");
        later(cx, STAYS_MS - SUGGEST_CLOSE_MS - 100);
        assert_eq!(calm(&wb, cx), NO_FOLDERS, "{closed_by}: its full time");
        later(cx, 200);
        assert_eq!(told(&wb, cx), None);
    }
}

#[gpui::test]
fn a_list_that_opens_over_the_line_stops_its_time(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = two_chats(cx);
    list_opens(&wb, cx);
    cx.simulate_keystrokes("escape");
    drop_on_box(&wb, cx, &[a_folder(&dir)]);
    later(cx, STAYS_MS - 100);
    assert_eq!(calm(&wb, cx), NO_FOLDERS);
    wb.update_in(cx, |t, _, cx| {
        let files = vec!["src/a.rs".to_string()];
        t.slash.blur();
        t.slash.update("@", 1, &[], 1);
        let files = clerse_protocol::ProjectFiles {
            files,
            ..Default::default()
        };
        t.slash.offer_files("", files);
        t.sync(cx);
    });
    assert_eq!(told(&wb, cx), None, "the list is over it");
    later(cx, 2 * STAYS_MS);
    cx.simulate_keystrokes("escape");
    later(cx, SUGGEST_CLOSE_MS);
    assert_eq!(calm(&wb, cx), NO_FOLDERS, "it starts anew");
}

#[gpui::test]
fn a_folder_dropped_in_one_chat_is_told_in_that_chat_only(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = two_chats(cx);
    unread(&wb, cx, &[a_folder(&dir)]);
    wb.update_in(cx, |t, w, cx| t.type_in(4, w, cx));
    assert_eq!(told(&wb, cx), None, "chat 4 has no folder");
    cx.simulate_input("typed in chat 4");
    later(cx, 2 * STAYS_MS);
    assert_eq!(told(&wb, cx), None);
    go_to(&wb, cx, 1);
    assert_eq!(calm(&wb, cx), NO_FOLDERS, "chat 1 has");
    later(cx, STAYS_MS - 100);
    assert_eq!(calm(&wb, cx), NO_FOLDERS);
    go_to(&wb, cx, 4);
    assert_eq!(told(&wb, cx), None);
    go_to(&wb, cx, 1);
    later(cx, STAYS_MS - 100);
    assert_eq!(calm(&wb, cx), NO_FOLDERS, "its time starts anew");
    later(cx, 200);
    assert_eq!(told(&wb, cx), None);
}

#[gpui::test]
fn the_new_chat_of_another_workspace_does_not_tell_of_the_folder(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = new_chat(cx);
    drop_on_box(&wb, cx, &[a_folder(&dir)]);
    assert_eq!(calm(&wb, cx), NO_FOLDERS);
    open_workspace(&wb, cx, 2, &[]);
    assert_eq!(told(&wb, cx), None);
    open_workspace(&wb, cx, 1, &[]);
    later(cx, ARRIVES_MS);
    assert_eq!(calm(&wb, cx), NO_FOLDERS);
}

#[gpui::test]
fn the_line_follows_the_new_chat_that_becomes_a_chat(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = new_chat(cx);
    drop_on_box(&wb, cx, &[a_folder(&dir)]);
    let mut n = node(7, None, Role::User);
    n.content.text = "from another window".into();
    tell(&wb, cx, Event::NodeCreated { node: n });
    go_to(&wb, cx, 7);
    later(cx, ARRIVES_MS);
    assert_eq!(calm(&wb, cx), NO_FOLDERS);
}

#[gpui::test]
fn the_line_waits_while_its_box_is_not_on_the_screen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    for hides in ["the hub", "a fold"] {
        let (wb, cx) = two_chats(cx);
        drop_on_box(&wb, cx, &[a_folder(&dir)]);
        assert_eq!(calm(&wb, cx), NO_FOLDERS);
        match hides {
            "a fold" => click_on(cx, "win-min-frame-1"),
            _ => show_view(&wb, cx, View::Menu),
        }
        later(cx, 2 * STAYS_MS);
        match hides {
            "a fold" => click_on(cx, "win-min-frame-1"),
            _ => show_view(&wb, cx, View::Canvas),
        }
        later(cx, ARRIVES_MS);
        assert_eq!(calm(&wb, cx), NO_FOLDERS, "after {hides}");
        later(cx, STAYS_MS + 100);
        assert_eq!(told(&wb, cx), None, "after {hides}");
    }
}

#[gpui::test]
fn an_error_takes_the_place_of_the_line_in_its_own_words(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = two_chats(cx);
    drop_on_box(&wb, cx, &[a_folder(&dir)]);
    turn_fails(&wb, cx, 5);
    assert_eq!(calm(&wb, cx), NO_FOLDERS, "chat 4 failed, not this one");
    turn_fails(&wb, cx, 2);
    assert_eq!(told(&wb, cx).as_deref(), Some("it broke"));
    assert_eq!(status(&wb, cx), "it broke");
    assert_eq!(inks(cx, LINE).len(), letters(cx, "error it broke"));
    later(cx, 2 * STAYS_MS);
    assert_eq!(told(&wb, cx).as_deref(), Some("it broke"));
}

#[gpui::test]
fn an_error_longer_than_the_box_is_wide_is_told_to_its_end(cx: &mut TestAppContext) {
    let gone = "The folder /home/anna/projects/website is not there: it was moved, renamed or \
                deleted. Put it back, then send again.";
    for empty in [false, true] {
        let (wb, cx) = match empty {
            true => new_chat(cx),
            false => one_chat(cx),
        };
        let mut fails = |why: &str| {
            wb.update(cx, |t, cx| {
                t.live_mut().unwrap().model.set_error(why.into());
                t.sync(cx);
            });
            assert_eq!(told(&wb, cx).as_deref(), Some(why));
            let [line, boxed] = [LINE, "composer-box"].map(|sel| cx.debug_bounds(sel).unwrap());
            let tab = cx.debug_bounds("composer-branch");
            let above_box = tab.map(|tab| boxed.top() - tab.bottom());
            let whole = letters(cx, &format!("error {why}"));
            (line, boxed, above_box, inks(cx, LINE).len(), whole)
        };
        let (short_line, short_box, short_tab, ..) = fails("it broke");
        let (line, boxed, tab, drawn, whole) = fails(gone);
        assert_eq!(drawn, whole, "empty: {empty}");
        assert!(line.size.height > short_line.size.height, "a second line");
        assert_eq!(
            (boxed, tab),
            (short_box, short_tab),
            "nothing below it moves"
        );
        assert!(!line.intersects(&boxed), "empty: {empty}");
        let (longest, boxed, _, drawn, whole) = fails(&"word ".repeat(400));
        assert!(drawn < whole);
        assert_eq!(boxed, short_box);
        let lines = longest.size.height / short_line.size.height;
        assert_eq!(lines.round(), 3.);
    }
}

pub(super) fn read(cx: &mut VisualTestContext, sel: &'static str) -> Vec<String> {
    let scale = cx.update(|w, _| w.scale_factor());
    let within = cx.debug_bounds(sel).unwrap();
    let system = cx.update(|w, _| w.text_system().clone());
    let mut names = std::collections::HashMap::new();
    for (family, ligature) in [(UI_FAMILY, Some("tt")), (MONO_FAMILY, None)] {
        for font_weight in [WEIGHT_REGULAR, WEIGHT_MEDIUM, WEIGHT_SEMIBOLD, WEIGHT_BOLD] {
            let style = gpui::TextStyle {
                font_family: family.into(),
                font_weight,
                ..Default::default()
            };
            let letters = (' '..='~').chain(['\u{2026}', '\u{fc}', '\u{b7}']);
            for c in letters.map(String::from).chain(ligature.map(String::from)) {
                let run = [style.to_run(c.len())];
                let line = system.shape_line(c.clone().into(), px(TYPE_LABEL), &run, None);
                let run = &line.runs[0];
                names.insert((run.font_id, run.glyphs[0].id), c);
            }
        }
    }
    let mut rows: std::collections::BTreeMap<i32, Vec<(f32, &str)>> = Default::default();
    for g in cx.glyphs() {
        if within.contains(&g.at.map(|v| px(v / scale))) {
            let row = rows.entry(g.at.y.round() as i32).or_default();
            row.push((g.at.x, &names[&g.glyph]));
        }
    }
    (rows.into_values())
        .map(|mut row| {
            row.sort_by(|a, b| a.0.total_cmp(&b.0));
            row.into_iter().map(|(_, c)| c).collect()
        })
        .collect()
}

pub(super) fn no_spaces(words: &str) -> String {
    words.replace(' ', "")
}

pub(super) fn narrowest(wb: &Entity<Workbench>, cx: &mut VisualTestContext, branch: &str) {
    let width = crate::canvas::layout::CHAT_MIN_W;
    wb.update(cx, |t, _| {
        let l = t.live_mut().unwrap();
        let home = crate::canvas::section::Home::new((width, 300.), false);
        l.model.layout = Some(clerse_protocol::CanvasLayout {
            sections: vec![home.layout(1, (0., 0.))],
            ..Default::default()
        });
        l.model.nodes[0].content.title = Some(branch.into());
        l.model.nodes[0].content.tab_named = true;
        l.dirty = true;
    });
    later(cx, ARRIVES_MS);
    assert_eq!(wb.read_with(cx, |t, _| t.scene.windows[0].rect.w), width);
}

fn fails(wb: &Entity<Workbench>, cx: &mut VisualTestContext, why: &str) -> Vec<String> {
    wb.update(cx, |t, cx| {
        t.live_mut().unwrap().model.set_error(why.into());
        t.sync(cx);
    });
    assert_eq!(told(wb, cx).as_deref(), Some(why));
    read(cx, LINE)
}

#[gpui::test]
fn a_long_folder_gives_way_to_the_reason_and_the_advice(cx: &mut TestAppContext) {
    const AFTER: &str = " is not there: it was moved, renamed or deleted. Put it back, then send \
                         again.";
    let deep = "/tmp/x/Documents/university/semester-5/software-engineering-project/recipe-planner";
    let spaced = "/home/anna/Clerse/B\u{fc}cher and all my notes for the course on software \
                  engineering in the fifth semester at the university";
    let whose = ["the project's", "Clerse's own", "a repo of the chat"];
    for (whose, folder) in whose.iter().flat_map(|w| [(w, deep), (w, spaced)]) {
        for branch in ["main", "a branch with a name longer than its tab"] {
            let (wb, cx) = one_chat(cx);
            wb.update(cx, |t, _| {
                let m = &mut t.live_mut().unwrap().model;
                match *whose {
                    "the project's" => m.projects[0].path = folder.into(),
                    "Clerse's own" => m.projects[0].home = Some(folder.into()),
                    _ => {
                        let list = json!([{
                            "chat_id": 1,
                            "repos": [{"path": folder, "there": false}],
                        }]);
                        m.on_response(&Call::RepoList { project_id: 1 }, Ok(list));
                    }
                }
            });
            narrowest(&wb, cx, branch);
            let rows = fails(&wb, cx, &format!("The folder {folder}{AFTER}"));
            let shown = rows.concat();
            let at = format!("{whose}, {branch}: {rows:#?}");
            let path = shown.strip_prefix("errorThefolder").expect(&at);
            let path = path.strip_suffix(&no_spaces(AFTER)).expect(&at);
            let (from, to) = path.split_once('\u{2026}').expect(&at);
            let folder = no_spaces(folder);
            assert!(from.len() > 2 && folder.starts_with(from), "{at}");
            assert!(to.len() > 5 && folder.ends_with(to), "{at}");
            assert!(rows.len() <= 3, "{at}");
        }
    }
}

#[gpui::test]
fn an_error_that_is_cut_off_ends_in_dots(cx: &mut TestAppContext) {
    let (wb, cx) = one_chat(cx);
    narrowest(&wb, cx, "main");
    for why in ["a-word-with-hyphens-", "one/two-three/", "word "].map(|w| w.repeat(40)) {
        let rows = fails(&wb, cx, &why);
        let shown = rows.concat();
        let whole = format!("error{}", no_spaces(&why));
        let begins = shown.strip_suffix('\u{2026}').expect(&shown);
        assert!(whole.starts_with(begins), "{rows:#?}");
        assert_eq!(rows.len(), 3, "{rows:#?}");
    }
}

#[gpui::test]
fn a_notice_is_told_again_when_the_line_is_gone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = two_chats(cx);
    drop_on_box(&wb, cx, &[a_folder(&dir)]);
    wb.update(cx, |t, cx| {
        t.live_mut().unwrap().model.status = "message copied".into();
        t.sync(cx);
    });
    assert_eq!(calm(&wb, cx), NO_FOLDERS);
    later(cx, STAYS_MS + 100);
    assert_eq!(calm(&wb, cx), "message copied");
}

#[gpui::test]
fn a_folder_dropped_beside_every_box_is_told_in_the_first_that_comes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = two_chats(cx);
    wb.update(cx, |t, cx| {
        let l = t.live_mut().unwrap();
        l.model.selected = None;
        l.dirty = true;
        cx.notify();
    });
    draw(cx);
    assert_eq!(wb.read_with(cx, |t, _| t.composer_win), None);
    unread(&wb, cx, &[a_folder(&dir)]);
    assert_eq!(told(&wb, cx), None);
    go_to(&wb, cx, 4);
    later(cx, ARRIVES_MS);
    assert_eq!(calm(&wb, cx), NO_FOLDERS);
    go_to(&wb, cx, 1);
    assert_eq!(told(&wb, cx), None);
}

#[gpui::test]
fn a_folder_dropped_with_a_missing_file_is_only_counted(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let both = [a_folder(&dir), dir.path().join("gone.txt")];
    let mut turned = both.clone();
    turned.reverse();
    let failure = "gone.txt: file not found (and 1 more not attached)";
    for paths in [both, turned] {
        let (wb, cx) = two_chats(cx);
        drop_on_box(&wb, cx, &paths);
        assert_eq!(told(&wb, cx).as_deref(), Some(failure));
        assert_eq!(status(&wb, cx), failure);
        wb.update(cx, |t, _| t.live_mut().unwrap().model.status.clear());
        wb.update(cx, Workbench::sync);
        assert_eq!(told(&wb, cx), None, "there is no calm line behind it");
    }
}

#[gpui::test]
fn every_refused_drop_is_one_calm_line(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let too_long = vec![b'x'; MAX_TEXT_BYTES as usize + 1];
    let too_big = vec![0; MAX_IMAGE_BYTES as usize + 1];
    let folder = a_folder(&dir);
    let big = a_file(&dir, "big@2x.log", &too_long);
    let bin = a_file(&dir, "b.bin", &[0xff, 0xfe, 0x00]);
    let picture = a_file(&dir, "p.png", &too_big);
    let many: Vec<_> = (0..=MAX_ATTACHMENTS)
        .map(|i| a_file(&dir, &format!("{i}.txt"), b"one"))
        .collect();
    let (wb, cx) = two_chats(cx);
    let mut says = |paths: &[&Path], words: &str| {
        let paths: Vec<_> = paths.iter().map(|p| p.to_path_buf()).collect();
        drop_on_box(&wb, cx, &paths);
        assert_eq!(calm(&wb, cx), words);
        assert_eq!(status(&wb, cx), "");
        let lit = inks(cx, LINE).iter().filter(|i| **i == ink(TEXT)).count();
        let hints = usize::from(words.contains("Type @"));
        assert_eq!(lit, hints, "only the @ to type is lighter: {words}");
    };
    says(&[&folder, &folder], NO_FOLDERS);
    says(&[&big], "big@2x.log is over 256 KB");
    says(&[&picture], "p.png is over 5 MB");
    says(&[&bin], "b.bin is not text or a known image");
    let first = "b.bin is not text or a known image (and 1 more not attached)";
    says(&[&bin, &big], first);
    let one = "Folders and 1 file can't be attached. Type @ to pick a file.";
    says(&[&big, &folder], one);
    let two = "Folders and 2 files can't be attached. Type @ to pick a file.";
    says(&[&folder, &big, &bin, &folder], two);
    let many: Vec<&Path> = many.iter().map(PathBuf::as_path).collect();
    says(&many, "A message takes at most 20 attachments");
}

#[gpui::test]
fn a_key_ends_the_line_only_when_it_is_drawn(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = two_chats(cx);
    drop_on_box(&wb, cx, &[a_folder(&dir)]);
    assert_eq!(calm(&wb, cx), NO_FOLDERS);
    cx.simulate_input("x");
    assert_eq!(told(&wb, cx), None);
    list_opens(&wb, cx);
    drop_on_box(&wb, cx, &[a_folder(&dir)]);
    cx.simulate_input(" ");
    later(cx, SUGGEST_CLOSE_MS);
    assert_eq!(calm(&wb, cx), NO_FOLDERS, "this key closed the list");
    cx.simulate_input("y");
    assert_eq!(told(&wb, cx), None);
}

#[gpui::test]
fn a_new_drop_or_a_sent_message_ends_the_line(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    for ends in [
        "a drop",
        "a drop before it is read",
        "a drop elsewhere",
        "a message",
    ] {
        let (wb, cx) = two_chats(cx);
        let (folder, file) = ([a_folder(&dir)], [a_file(&dir, "a.txt", b"one")]);
        unread(&wb, cx, &folder);
        if ends != "a drop before it is read" {
            assert_eq!(calm(&wb, cx), NO_FOLDERS);
        }
        match ends {
            "a drop elsewhere" => {
                go_to(&wb, cx, 4);
                drop_on_box(&wb, cx, &file);
            }
            "a message" => {
                go_to(&wb, cx, 4);
                cx.simulate_input("hi");
                cx.simulate_keystrokes("enter");
            }
            _ => unread(&wb, cx, &file),
        }
        assert_eq!(told(&wb, cx), None, "{ends}");
        go_to(&wb, cx, 1);
        assert_eq!(told(&wb, cx), None, "{ends}");
    }
}

#[gpui::test]
fn the_line_is_set_like_the_name_of_the_model(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (wb, cx) = one_chat(cx);
    let type_of = |cx: &mut VisualTestContext, sel: &'static str| {
        let scale = cx.update(|w, _| w.scale_factor());
        let within = cx.debug_bounds(sel).unwrap();
        let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
        let glyphs = cx.glyphs().into_iter();
        let mut types: Vec<_> = glyphs
            .filter(|g| within.contains(&g.at.map(|v| px(v / scale))))
            .map(|g| (g.glyph.0, (g.size / scale / zoom * 10.).round() / 10.))
            .collect();
        types.dedup();
        types
    };
    let kinds = |cx: &mut VisualTestContext| {
        let mut inks = inks(cx, LINE);
        inks.dedup();
        inks
    };
    drop_on_box(&wb, cx, &[a_folder(&dir)]);
    assert_eq!(calm(&wb, cx), NO_FOLDERS);
    let name = type_of(cx, "composer-model-name");
    assert_eq!(name.iter().map(|t| t.1).collect::<Vec<_>>(), [TYPE_LABEL]);
    assert_eq!(type_of(cx, LINE), name);
    let [grey, lighter] = [TEXT_SECONDARY, TEXT].map(ink);
    assert_eq!(kinds(cx), [grey.clone(), lighter, grey.clone()]);
    turn_fails(&wb, cx, 2);
    assert_eq!(type_of(cx, LINE), name, "an error");
    assert_eq!(kinds(cx), [ink(DANGER), grey.clone()]);
    wb.update(cx, |t, cx| {
        t.live_mut().unwrap().model.status = "message copied".into();
        t.sync(cx);
    });
    later(cx, STAYS_MS + 100);
    assert_eq!(told(&wb, cx).as_deref(), Some("message copied"));
    assert_eq!(type_of(cx, LINE), name, "a notice");
    assert_eq!(kinds(cx), [grey]);
}

#[gpui::test]
fn a_pasted_picture_that_is_too_big_is_told_like_a_dropped_one(cx: &mut TestAppContext) {
    let (wb, cx) = two_chats(cx);
    wb.update_in(cx, |t, w, cx| t.attach_note("an old error".into(), w, cx));
    let bytes = vec![0; MAX_IMAGE_BYTES as usize + 1];
    let picture = gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes);
    cx.write_to_clipboard(gpui::ClipboardEntry::Image(picture).into());
    wb.update_in(cx, Workbench::paste_attach);
    assert_eq!(calm(&wb, cx), "pasted.png is over 5 MB");
    assert_eq!(status(&wb, cx), "", "it stands in place of the old error");
}
