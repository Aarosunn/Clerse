use std::rc::Rc;
use std::time::Instant;

use clerse_math::edit::Editor;
use clerse_math::flow::{Look, Sizes, set};
use clerse_math::font::MathFont;
use clerse_math::math::Ruler;

struct Even;

impl Ruler for Even {
    fn text(&self, text: &str) -> Vec<f32> {
        (0..=text.chars().count()).map(|n| n as f32 * 8.).collect()
    }
    fn breaks(&self, before: char, _: char) -> bool {
        before == ' '
    }
    fn code(&self, text: &str, size: f32) -> f32 {
        text.chars().count() as f32 * size * 0.6
    }
    fn other(&self, _: char, size: f32) -> f32 {
        size
    }
}

const LOOK: Look = Look {
    width: 700.,
    line: 22.,
    text_up: 14.,
    text_down: 4.,
    text_size: 15.,
    math_size: 16.,
    least_size: 9.,
};

fn long_message() -> Editor {
    let line = "The area y = 2x^2 + 1/2 pi of the shape is known, and so is sum_(i=1)^n i^2 for \
                every n we can think of, which is a rather long sentence about it. ";
    let mut editor = Editor::default();
    for _ in 0..10 {
        editor.type_text(line);
    }
    assert_eq!(editor.doc().runs().len(), 20);
    editor
}

fn main() {
    let font: Rc<MathFont> = MathFont::new().unwrap();
    set(long_message().doc(), &font, &Even, &LOOK, &Sizes::default());
    let (mut keys, mut layouts, mut both) = (vec![], vec![], vec![]);
    for _ in 0..20 {
        let mut editor = long_message();
        for key in "so z = 3x^2 + 1/2 is it".chars() {
            let start = Instant::now();
            editor.type_char(key);
            std::hint::black_box(editor.text());
            let typed = start.elapsed();
            std::hint::black_box(set(editor.doc(), &font, &Even, &LOOK, &Sizes::default()));
            let all = start.elapsed();
            keys.push(typed);
            layouts.push(all - typed);
            both.push(all);
        }
    }
    for (name, mut times) in [("key", keys), ("layout", layouts), ("both", both)] {
        times.sort();
        let at = |q: f32| times[((times.len() - 1) as f32 * q) as usize].as_secs_f32() * 1000.;
        println!(
            "{name}: median {:.3} ms, 95% {:.3} ms, worst {:.3} ms",
            at(0.5),
            at(0.95),
            at(1.)
        );
    }
}
