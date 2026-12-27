mod common;

use clerse_math::cursor::{Cursor, places};
use clerse_math::doc::Doc;
use clerse_math::edit::{Editor, Go, may_start};
use clerse_math::typed::to_typed;
use common::{Key, TEXTS, keys, press};
use proptest::prelude::*;

fn walk(editor: &mut Editor, go: Go) -> Vec<Cursor> {
    let mut seen = vec![editor.cursor().clone()];
    loop {
        editor.go(go, false);
        if editor.cursor() == seen.last().unwrap() {
            return seen;
        }
        seen.push(editor.cursor().clone());
    }
}

const CODE: [&str; 20] = [
    "x",
    "2",
    "x^2",
    "e^{x+1}",
    "y_1",
    "a_{ij}",
    "{a}",
    "(x)",
    "[0]",
    "+",
    "/",
    " ",
    "|",
    "(1/2)",
    "\\frac{x^2}{3}",
    "\\sqrt{y}",
    "\\pi ",
    "\\left(2\\right)",
    "x_1^{2}",
    "sqrt(4)",
];
fn spelled(doc: &Doc) -> String {
    let shown = doc.cells.iter().map(|cell| match cell.text_char() {
        Some(c) => c.into(),
        None => to_typed(std::slice::from_ref(&cell.node)),
    });
    shown.collect()
}

const SIGNS: &str = "aabn122  ^__//()[]{}'`\".,*+-=!%≤\u{3000}~~~";
const MARKED: [&str; 4] = ["\\(y^2\\)", "\\(x\\)", "\\(\\frac{1}{2}\\)", "\\(a + b\\)"];
const BELOW: [&str; 4] = [
    "",
    "\nf \\(g(x)\\)",
    "\nso \\(\\frac{1}{2}\\) and \\(\\sqrt{2}(a)\\)",
    "\n\\(x^2 + (y)\\)",
];

#[derive(Clone, Copy, Debug)]
enum Piece {
    Key(char),
    Marked(&'static str),
    Paste(&'static str),
}

impl Piece {
    fn press(&self, editor: &mut Editor) {
        match self {
            Piece::Key('~') => editor.backspace(),
            Piece::Key(c) => editor.type_char(*c),
            Piece::Marked(text) => editor.type_text(text),
            Piece::Paste(text) => editor.paste(text),
        }
    }

    fn text(&self) -> String {
        match self {
            Piece::Key(c) => c.to_string(),
            Piece::Marked(text) | Piece::Paste(text) => text.to_string(),
        }
    }
}

const OPENED: [&str; 9] = [
    "x^2 = (",
    "x^2 - (y^2 + ",
    "x^2 = 5/(",
    "x^2 = [",
    "x^2 = (a + (",
    "y = x^2 + sqrt(",
    "e^(",
    "x^2 = y_(",
    "x_1(",
];
const WORDS: [&str; 20] = [
    "number",
    "of",
    "items",
    "the area",
    "in",
    "is",
    "point",
    "costs",
    "into",
    "maximum",
    ", ",
    ". ",
    "?",
    ": ",
    "2024",
    "x",
    " ",
    " ",
    " (or not) ",
    "and",
];
const AFTER: [&str; 5] = [
    " is the area",
    " and more, x too",
    ", see below",
    " costs $5 (or 6)",
    " with `code` in it",
];

const STARTS: [&str; 7] = [
    "x^2 = (",
    "x^2 = (a + ",
    "x^2 = (y^2 + ",
    "x^2 = 5/",
    "x^2 - (1/2 + ",
    "y = x^2 + sqrt(",
    "x_1 = (lo",
];
const WRONG: [&str; 12] = [
    "cos", "log", "pi", "int", "1/2", "x_1", "y^2", "ab", "r", " ", "sin", "!=",
];
const RESTS: [&str; 6] = [
    "cost of items)",
    "load of items)",
    "point of it)",
    "number of items",
    "g is it) ",
    " and more",
];

const LEFT: [&str; 17] = [
    "", "", "", "y^2", "x_1", "/3", "(a)", "^{2}", "_{1}", "^(n+1)", " + ", "1/2", "sqrt(2) ", "b",
    "{", "}", "(y",
];

proptest! {
    #![proptest_config(ProptestConfig { cases: 1500, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn the_cursor_is_always_at_a_place(text in prop::sample::select(TEXTS.to_vec()), keys in keys()) {
        let mut editor = Editor::load(text);
        for key in &keys {
            press(&mut editor, key);
            let is_there = places(editor.doc()).iter().any(|p| p.cursor == *editor.cursor());
            let runs = editor.doc().runs().into_iter();
            let mut ids: Vec<_> = runs.map(|run| editor.doc().cells[run.start].math).collect();
            let all = ids.len();
            ids.sort_unstable();
            ids.dedup();
            prop_assert_eq!(ids.len(), all, "two formulas with one id");
            prop_assert!(is_there, "{key:?} left {:?} in {:?}", editor.cursor(), editor.doc());
            editor.unsure();
        }
    }

    #[test]
    fn arrows_pass_every_place_and_leave(text in prop::sample::select(TEXTS.to_vec()), keys in keys()) {
        let mut editor = Editor::load(text);
        keys.iter().for_each(|key| press(&mut editor, key));
        editor.place(editor.cursor().clone(), false);
        walk(&mut editor, Go::Right);
        prop_assert_eq!(editor.cursor(), &Cursor::top(editor.doc().cells.len()));
        let mut back = walk(&mut editor, Go::Left);
        prop_assert_eq!(editor.cursor(), &Cursor::top(0));
        let forth = walk(&mut editor, Go::Right);
        back.reverse();
        prop_assert_eq!(&back, &forth);
        prop_assert_eq!(forth, editor.stops());
    }

    #[test]
    fn what_is_typed_between_marks_is_what_would_be_pasted(
        parts in prop::collection::vec(prop::sample::select(CODE.to_vec()), 1..12),
    ) {
        let code = parts.concat();
        let text = format!("so \\({code}\\)");
        let loaded = Doc::load(&text);
        prop_assume!(loaded.runs().len() == 1 && loaded.runs()[0].end == loaded.cells.len());
        let mut editor = Editor::typed("");
        editor.type_text(&text);
        prop_assert_eq!(editor.text(), text);
        let nodes = |doc: &Doc| doc.nodes(3..doc.cells.len());
        prop_assert_eq!(nodes(editor.doc()), nodes(&loaded));
    }

    #[test]
    fn a_word_in_a_bracket_changes_no_formula_before_it(
        parts in prop::collection::vec(prop::sample::select(LEFT.to_vec()), 1..6),
    ) {
        let mut editor = Editor::typed("");
        editor.type_text("x^2 - (c");
        for part in &parts {
            match *part {
                "" => editor.go(Go::Right, false),
                part => editor.type_text(part),
            }
        }
        editor.type_text(" ");
        if editor.cursor().path.is_empty() {
            return Ok(());
        }
        let formula = editor.text();
        editor.type_text("words ");
        prop_assert_eq!(editor.text().replacen("words ", "", 1), formula);
    }

    #[test]
    fn what_is_typed_in_an_open_bracket_is_all_there(
        start in prop::sample::select(OPENED.to_vec()),
        pieces in prop::collection::vec(prop_oneof![
            8 => prop::sample::select(SIGNS.chars().collect::<Vec<_>>()).prop_map(Piece::Key),
            1 => prop::sample::select(MARKED.to_vec()).prop_map(Piece::Marked),
            1 => prop::sample::select(MARKED.to_vec()).prop_map(Piece::Paste),
            3 => prop::sample::select(WORDS.to_vec()).prop_map(Piece::Marked),
        ], 0..12),
        below in prop::sample::select(BELOW.to_vec()),
    ) {
        let mut editor = Editor::load(below);
        editor.place(Cursor::top(0), false);
        editor.type_text(start);
        pieces.iter().for_each(|piece| piece.press(&mut editor));
        let saved = editor.text();
        prop_assert!(saved.ends_with(below), "{saved} has lost {below}");
        prop_assert_eq!(&Editor::load(&saved).text(), &saved);
        if pieces.iter().any(|piece| matches!(piece, Piece::Key('~'))) {
            return Ok(());
        }
        let signs = |text: &str| -> Vec<char> {
            let text = text.replace('`', "'").replace("frac{1}{2}", "1/2");
            let is_sign = |c: &char| !c.is_whitespace() && !"\\()[]{}".contains(*c);
            let mut signs: Vec<char> = text.chars().filter(is_sign).collect();
            signs.sort_unstable();
            signs
        };
        let typed: String = pieces.iter().map(Piece::text).collect();
        let shown = spelled(editor.doc());
        let shown = shown.strip_suffix(&spelled(&Doc::load(below))).unwrap();
        prop_assert_eq!(signs(shown), signs(&format!("{start}{typed}")));
    }

    #[test]
    fn the_switch_gives_words_in_a_bracket_back_as_they_were_typed(
        start in prop::sample::select(OPENED.to_vec()),
        words in prop::collection::vec(prop::sample::select(WORDS.to_vec()), 0..8),
        is_closed in any::<bool>(),
    ) {
        let is_root = start.ends_with("sqrt(");
        let end = if start.contains('[') { "]" } else { ")" };
        let end = if is_closed || is_root { end } else { "" };
        let keys = format!("{start}not one{}{end}", words.concat());
        let mut editor = Editor::typed("");
        editor.type_text(&keys);
        editor.toggle();
        prop_assert_eq!(editor.text(), keys);
    }

    #[test]
    fn behind_a_closed_bracket_with_words_the_text_goes_on(
        words in prop::collection::vec(prop::sample::select(WORDS.to_vec()), 1..8),
        after in prop::sample::select(AFTER.to_vec()),
    ) {
        let mut editor = Editor::typed("");
        editor.type_text(&format!("x^2 = (a {})", words.concat()));
        let formula = editor.text();
        prop_assert!(formula.starts_with("\\(") && formula.ends_with("\\)"));
        editor.type_text(after);
        prop_assert_eq!(editor.text(), format!("{formula}{after}"));
    }

    #[test]
    fn a_wrong_part_taken_away_again_leaves_no_trace(
        start in prop::sample::select(STARTS.to_vec()),
        wrong in prop::collection::vec(prop::sample::select(WRONG.to_vec()), 1..3),
        rest in prop::sample::select(RESTS.to_vec()),
    ) {
        let typed = |text: &str| {
            let mut editor = Editor::typed("");
            editor.type_text(text);
            editor
        };
        let stands = |editor: &Editor| {
            let doc = editor.doc();
            (doc.nodes(0..doc.cells.len()), editor.cursor().clone())
        };
        let start_stands = stands(&typed(start));
        let mut editor = typed(start);
        editor.type_text(&wrong.concat());
        if editor.cursor().path.first() != start_stands.1.path.first() {
            return Ok(());
        }
        let mut backs = 0;
        while stands(&editor) != start_stands {
            editor.backspace();
            backs += 1;
            prop_assert!(backs < 60, "{start}{wrong:?} is never taken back");
        }
        editor.type_text(rest);
        prop_assert_eq!(editor.text(), typed(&format!("{start}{rest}")).text(), "{}{:?}", start, wrong);
    }

    #[test]
    fn undo_gives_back_what_was_there(text in prop::sample::select(TEXTS.to_vec()), keys in keys()) {
        let mut editor = Editor::load(text);
        let first = editor.doc().clone();
        let mut steps = vec![];
        for key in keys.iter().filter(|k| !matches!(k, Key::Undo | Key::Redo)) {
            let before = editor.doc().clone();
            press(&mut editor, key);
            if *editor.doc() != before {
                steps.push(before);
            }
        }
        let last = editor.doc().clone();
        let mut undone = 0;
        while editor.undo() {
            undone += 1;
        }
        prop_assert_eq!(editor.doc(), &first);
        prop_assert!(steps.is_empty() || undone > 0);
        while editor.redo() {}
        prop_assert_eq!(editor.doc(), &last);
    }

    #[test]
    fn saved_text_loads_to_the_same_text(text in prop::sample::select(TEXTS.to_vec()), keys in keys()) {
        let mut editor = Editor::load(text);
        for key in &keys {
            press(&mut editor, key);
            let saved = editor.text();
            let loaded = Doc::load(&saved);
            prop_assert_eq!(loaded.text(), saved);
        }
    }

    #[test]
    fn any_text_survives_loading(text in "[a-c1-3 $`(){}\\[\\]^_\\\\\n+/]{0,30}") {
        let once = Doc::load(&text).text();
        prop_assert_eq!(&Doc::load(&once).text(), &once);
        if !text.contains("\\(") {
            prop_assert_eq!(once, text);
        }
    }

    #[test]
    fn any_formula_survives_loading(code in "(x|2| |\\+|\\^|_|\\{|\\}|\\(|\\)|\\\\pi|\\\\frac|\\\\sqrt|\\\\left\\(|\\\\right\\)|\\\\foo|\\\\,|\\\\|\\$){1,14}") {
        let text = format!("a \\({code}\\) b");
        let once = Doc::load(&text).text();
        prop_assert_eq!(&Doc::load(&once).text(), &once);
    }

    #[test]
    fn only_the_named_keys_start_a_formula(text in "[ab1 (_/\\\\é\n]{0,8}", keys in keys(), at in 0..9_usize) {
        let mut editor = Editor::typed(&text);
        editor.place(Cursor::top(at.min(editor.doc().cells.len())), false);
        for key in keys {
            let Key::Char(c) = key else { continue };
            let (before, at) = (editor.text(), editor.doc().byte_at(editor.cursor().at));
            editor.type_char(c);
            if !may_start(&before, at, c) {
                prop_assert_eq!(editor.text(), format!("{}{c}{}", &before[..at], &before[at..]));
            }
            if editor.doc().has_math() {
                break;
            }
        }
    }

    #[test]
    fn a_byte_of_the_text_and_a_place_are_the_same_spot(text in prop::sample::select(TEXTS.to_vec()), keys in keys()) {
        let mut editor = Editor::load(text);
        keys.iter().for_each(|key| press(&mut editor, key));
        let (doc, text) = (editor.doc(), editor.text());
        for at in 0..=doc.cells.len() {
            let is_edge = at == 0 || at == doc.cells.len() || doc.cells[at - 1].math != doc.cells[at].math || doc.cells[at].math.is_none();
            if is_edge {
                prop_assert_eq!(doc.place_at(doc.byte_at(at)), at);
            }
        }
        prop_assert_eq!(doc.place_at(text.len()), doc.cells.len());
    }

    #[test]
    fn unfinished_input_leaves_no_trace(text in prop::sample::select(TEXTS.to_vec()), keys in keys()) {
        let mut editor = Editor::load(text);
        for key in &keys {
            editor.unmark();
            let before = editor.state().clone();
            editor.mark("ni", None);
            editor.mark("nih", None);
            editor.unmark();
            prop_assert_eq!(editor.state(), &before);
            editor.mark("x", None);
            press(&mut editor, key);
            let does_nothing = matches!(key, Key::CopyPaste | Key::Delete | Key::Toggle);
            prop_assert!(does_nothing || editor.marked().is_none(), "{key:?}");
        }
    }

    #[test]
    fn code_that_is_begun_and_given_up_leaves_no_trace(
        text in prop::sample::select(TEXTS.to_vec()),
        ticks in 1..4_usize,
        at in 0..60_usize,
    ) {
        let mut editor = Editor::load(text);
        let doc = editor.doc();
        let at = at.min(doc.cells.len());
        let is_inside = at > 0 && at < doc.cells.len()
            && doc.cells[at].math.is_some() && doc.cells[at - 1].math == doc.cells[at].math;
        let is_beside = |i: usize| doc.cells.get(i).is_some_and(|c| c.math.is_some());
        if is_inside || is_beside(at) || (at > 0 && is_beside(at - 1)) {
            return Ok(());
        }
        editor.place(Cursor::top(at), false);
        (0..ticks).for_each(|_| editor.type_char('`'));
        (0..ticks).for_each(|_| editor.backspace());
        prop_assert_eq!(editor.text(), text);
    }

    #[test]
    fn delete_leaves_what_is_before_the_cursor(text in prop::sample::select(TEXTS.to_vec()), keys in keys()) {
        let mut editor = Editor::load(text);
        keys.iter().for_each(|key| press(&mut editor, key));
        editor.place(editor.cursor().clone(), false);
        let before = |e: &Editor| {
            let cursor = e.cursor();
            let row = e.doc().row(&cursor.path).cloned();
            row.map(|row| row[..cursor.at].to_vec())
        };
        let (was, path) = (before(&editor), editor.cursor().path.clone());
        editor.delete();
        if let (true, Some(was), Some(now)) = (editor.cursor().path == path, was, before(&editor)) {
            prop_assert!(now.starts_with(&was), "{was:?} {now:?}");
        }
    }

    #[test]
    fn typing_is_seen_in_the_text(keys in "[a-z0-9 ,.]{0,30}") {
        let mut editor = Editor::default();
        editor.type_text(&keys);
        prop_assert_eq!(editor.text(), keys);
    }
}
