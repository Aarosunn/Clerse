use std::cell::Cell;

thread_local! {
    static STEPS: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn add(steps: usize) {
    STEPS.with(|all| all.set(all.get() + steps));
}

fn of(work: impl FnOnce()) -> usize {
    let before = STEPS.with(Cell::get);
    work();
    STEPS.with(Cell::get) - before
}

fn grows_as_the_text(work: impl Fn(usize) -> usize) {
    let (once, twice) = (work(500), work(1000));
    assert!(once > 500 && twice <= 2 * once + 100, "{once} {twice}");
}

mod tests {
    use super::{grows_as_the_text, of};
    use crate::doc::Doc;
    use crate::edit::Editor;
    use crate::flow::{Look, Sizes, set};
    use crate::font::MathFont;
    use crate::latex::to_latex;
    use crate::math::Ruler;
    use crate::node::Node;
    use crate::typed::to_typed;

    struct Even;

    impl Ruler for Even {
        fn text(&self, text: &str) -> Vec<f32> {
            (0..=text.chars().count()).map(|n| n as f32 * 8.).collect()
        }
        fn breaks(&self, before: char, _: char) -> bool {
            before == ' '
        }
        fn code(&self, _: &str, size: f32) -> f32 {
            size
        }
        fn other(&self, _: char, size: f32) -> f32 {
            size
        }
    }

    #[test]
    fn a_long_text_with_much_code_is_read_in_one_pass() {
        for part in [
            "say `x` and \\(x\\) or \\(\\) ",
            "\\(a ",
            "` ",
            "a\n",
            "`a` ``b``` ",
        ] {
            grows_as_the_text(|n| {
                of(|| {
                    let mut editor = Editor::load(&part.repeat(n));
                    editor.type_char('a');
                })
            });
        }
    }

    #[test]
    fn a_long_formula_is_written_in_one_pass() {
        grows_as_the_text(|n| of(|| drop(to_latex(&vec![Node::Char('a'); n]))));
    }

    const NARROW: Look = Look {
        width: 100.,
        line: 22.,
        text_up: 14.,
        text_down: 4.,
        text_size: 15.,
        math_size: 16.,
        least_size: 9.,
    };

    #[test]
    fn a_formula_nested_twice_as_deep_is_typed_in_twice_the_steps() {
        let nested = |sign: fn(Vec<Node>) -> Node, depth: usize| {
            (0..depth).fold(vec![Node::Char('a')], |row, _| vec![sign(row)])
        };
        let signs: [fn(Vec<Node>) -> Node; 3] = [
            |row| Node::Script {
                sub: None,
                sup: Some(row),
            },
            |row| Node::Script {
                sub: Some(row),
                sup: None,
            },
            |row| Node::Frac(vec![Node::Char('b')], vec![Node::Root(row)]),
        ];
        for sign in signs {
            let work = |depth| of(|| drop(to_typed(&nested(sign, depth))));
            assert!(work(12) <= 2 * work(6), "{} {}", work(6), work(12));
        }
    }

    #[test]
    fn marking_a_word_looks_only_at_its_own_row() {
        let work = |n: usize| {
            let doc = Doc::load(&"one two three four\n".repeat(n));
            let font = MathFont::new().unwrap();
            let page = set(&doc, &font, &Even, &NARROW, &Sizes::default());
            of(|| assert_eq!(page.areas(&[], &(0..3)).len(), 1))
        };
        assert_eq!(work(10), work(200));
    }

    #[test]
    fn the_dots_of_a_long_log_look_only_at_their_own_rows() {
        let work = |rows: usize| {
            let place = format!("{}(12/25)", "PASS one test of many\n".repeat(rows));
            let editor = Editor::typed(&place.repeat(28));
            let font = MathFont::new().unwrap();
            let page = set(editor.doc(), &font, &Even, &NARROW, &Sizes::default());
            let places = editor.unsure();
            assert_eq!(places.len(), 28);
            of(|| places.iter().for_each(|place| drop(page.areas(&[], place))))
        };
        assert_eq!(work(2), work(32));
    }
}
