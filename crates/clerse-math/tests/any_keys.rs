mod common;

use clerse_math::cursor::{Cursor, places};
use clerse_math::doc::Doc;
use clerse_math::edit::{Editor, Go, may_start};
use clerse_math::latex::to_latex;
use clerse_math::node::{Node, Slot};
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
const PROSE: [&str; 20] = [
    "x",
    " ",
    "(2024)",
    "(m/s)",
    "(a)",
    "x^2",
    "x_1",
    "row_count",
    "1/2",
    ", ",
    ".",
    " and ",
    "sqrt(2)",
    "(y^2)",
    " / ",
    "5/(",
    " + ",
    "=",
    "pi",
    "|",
];
fn built(doc: &Doc) -> Vec<String> {
    let mut left = doc.nodes(0..doc.cells.len());
    let mut out = vec![];
    while let Some(node) = left.pop() {
        left.extend(
            node.slots()
                .iter()
                .filter_map(|&s| node.slot(s))
                .flatten()
                .cloned(),
        );
        if node.is_structure() && !matches!(node, Node::Fence(_)) {
            out.push(to_latex(&[node]).replace(['(', ')'], ""));
        }
    }
    out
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

    fn pressed(&self) -> Vec<Piece> {
        match self {
            Piece::Marked(text) => text.chars().map(Piece::Key).collect(),
            _ => vec![*self],
        }
    }

    fn text(&self) -> String {
        match self {
            Piece::Key(c) => c.to_string(),
            Piece::Marked(text) | Piece::Paste(text) => text.to_string(),
        }
    }
}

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
    fn words_in_a_bracket_make_it_the_text_it_would_be_alone(
        parts in prop::collection::vec(prop::sample::select(PROSE.to_vec()), 0..8),
    ) {
        let inner = format!("({} words ", parts.join(" "));
        let text = |keys: &str| {
            let mut editor = Editor::typed("");
            editor.type_text(keys);
            editor.text()
        };
        prop_assert_eq!(text(&format!("x^2 - {inner}")), format!("\\(x^2\\) - {}", text(&inner)));
    }

    #[test]
    fn a_word_in_a_bracket_changes_no_formula_before_it(
        parts in prop::collection::vec(prop::sample::select(LEFT.to_vec()), 1..6),
    ) {
        let left = |start: &str| {
            let mut editor = Editor::typed("");
            editor.type_text(start);
            for part in &parts {
                match *part {
                    "" => editor.go(Go::Right, false),
                    part => editor.type_text(part),
                }
            }
            editor.type_text(" ");
            editor
        };
        let (mut editor, mut alone) = (left("x^2 - (c"), left("(c"));
        let is_above_a_line = editor.cursor().path.iter().any(|step| step.slot == Slot::Num);
        let mut before = built(editor.doc());
        let path = editor.cursor().path.clone();
        for level in 1..path.len() {
            let mut doc = editor.doc().clone();
            let row = doc.row_mut(&path[..level]).unwrap();
            let open = row.split_off(path[level].node);
            if let Some(Node::Frac(num, _)) = open.into_iter().next() {
                row.extend(num);
            }
            before.extend(built(&doc));
        }
        let formula = editor.text();
        editor.type_text("words ");
        alone.type_text("words ");
        let as_alone = format!("\\(x^2\\) - {}", alone.text());
        if !parts.contains(&"") {
            prop_assert_eq!(editor.text(), as_alone);
            return Ok(());
        }
        let stays = editor.text().replacen("words ", "", 1) == formula;
        if stays || editor.text() == as_alone {
            return Ok(());
        }
        prop_assume!(!is_above_a_line);
        for node in built(editor.doc()) {
            prop_assert!(before.contains(&node), "{node} came of {before:?}");
        }
    }

    #[test]
    fn a_bracket_that_ends_as_text_is_what_was_typed(
        pieces in prop::collection::vec(prop_oneof![
            8 => prop::sample::select(SIGNS.chars().collect::<Vec<_>>()).prop_map(Piece::Key),
            1 => prop::sample::select(MARKED.to_vec()).prop_map(Piece::Marked),
            1 => prop::sample::select(MARKED.to_vec()).prop_map(Piece::Paste),
        ], 0..12),
        below in prop::sample::select(BELOW.to_vec()),
    ) {
        let (mut depth, mut held) = (0, 0);
        let pieces: Vec<_> = pieces.into_iter().filter(|piece| {
            if matches!(piece, Piece::Key('~')) {
                let is_held = held > 0;
                held -= i32::from(is_held);
                return is_held;
            }
            held += piece.pressed().len() as i32;
            let Piece::Key(c) = piece else { return true };
            depth += i32::from("([".contains(*c)) - i32::from(")]".contains(*c));
            let is_open = depth >= 0;
            depth = depth.max(0);
            is_open
        }).collect();
        let keys = std::iter::once(Piece::Key('(')).chain(pieces.iter().flat_map(Piece::pressed));
        let keys: Vec<_> = keys.chain(" some words ".chars().map(Piece::Key)).collect();
        let mut editor = Editor::load(below);
        editor.place(Cursor::top(0), false);
        editor.type_text("x^2 - ");
        keys.iter().for_each(|key| key.press(&mut editor));
        let drawn = |keys: &[Piece]| {
            let mut editor = Editor::typed("");
            editor.type_text("x^2 - ");
            keys.iter().for_each(|key| key.press(&mut editor));
            editor.state().clone()
        };
        let alone = |ends: usize| {
            let mut typed = vec![];
            for (at, key) in keys[..ends].iter().enumerate() {
                if !matches!(key, Piece::Key('~')) {
                    typed.push(*key);
                    continue;
                }
                let stands = drawn(&keys[..=at]);
                match (0..=typed.len()).rev().find(|&left| drawn(&typed[..left]) == stands) {
                    Some(left) => typed.truncate(left),
                    None => typed.push(*key),
                }
            }
            let straight = |keys: &[Piece]| {
                let mut alone = Editor::typed("");
                keys.iter().for_each(|key| key.press(&mut alone));
                alone
            };
            let signs = |editor: &Editor| {
                let doc = editor.doc();
                to_typed(&doc.nodes(0..doc.cells.len())).replace(' ', "")
            };
            let mut left: Vec<Piece> = vec![];
            for key in typed {
                left.push(key);
                let is_back = matches!(key, Piece::Key('~'));
                if is_back && signs(&straight(&left)) != signs(&straight(&left[..left.len() - 1])) {
                    left.pop();
                }
            }
            left.extend(&keys[ends..]);
            straight(&left)
        };
        let (text, typed) = (editor.text(), keys.iter().map(Piece::text).collect::<String>());
        let text = text.strip_suffix(below).unwrap();
        let is_undone = typed.contains('~');
        let may_stay = is_undone || ["^{", "_{"].iter().any(|sign| typed.contains(sign));
        if !may_stay || text.starts_with("\\(x^2\\) - (") {
            let ends = if is_undone { 0..=keys.len() } else { 0..=0 };
            let saved = ends.map(|ends| format!("\\(x^2\\) - {}", alone(ends).text()));
            let saved: Vec<_> = saved.collect();
            prop_assert!(saved.contains(&text.into()), "{text} is none of {saved:?}: {pieces:?}");
        }
        let alone = alone(0);
        let has_paste = pieces.iter().any(|piece| matches!(piece, Piece::Paste(_)));
        if !is_undone && !has_paste && !alone.doc().has_math() {
            prop_assert_eq!(alone.text(), typed);
        }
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
            editor.mark("ni");
            editor.mark("nih");
            editor.unmark();
            prop_assert_eq!(editor.state(), &before);
            editor.mark("x");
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
