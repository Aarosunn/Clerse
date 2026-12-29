use super::*;
use crate::tokens::{BRICK, TEXT};

fn drawn(source: &str, color: u32, em: f32) -> RenderImage {
    let list = lay_out(source, color).unwrap_or_else(|why| panic!("not read: {source}: {why}"));
    picture(&list, em).unwrap_or_else(|| panic!("not drawn: {source}"))
}

fn colors(picture: &RenderImage) -> Vec<[u8; 3]> {
    let (pixels, _) = picture.as_bytes(0).unwrap().as_chunks::<4>();
    let full = pixels.iter().filter(|p| p[3] == 255);
    let mut colors: Vec<_> = full.map(|&[b, g, r, _]| [r, g, b]).collect();
    colors.sort_unstable();
    colors.dedup();
    colors
}

#[test]
fn what_models_write_is_read() {
    for source in [
        "$$E = mc^2$$",
        "\\[\n\\int_0^\\infty e^{-x^2}\\,dx = \\frac{\\sqrt{\\pi}}{2}\n\\]",
        "$$\\begin{aligned} a &= b \\\\[2pt] &= c \\end{aligned}$$",
        "$$\\begin{align*} a &= b \\\\ c &= d \\nonumber \\end{align*}$$",
        "$$\\begin{bmatrix} 1 & 0 \\\\ 0 & 1 \\end{bmatrix}$$",
        "$$f(x) = \\begin{cases} 1 & \\text{if } x > 0 \\\\ 0 & \\text{otherwise} \\end{cases}$$",
        "$$\\operatorname*{arg\\,max}_\\theta \\mathbb{E}\\left[\\log p\\right] \\tag{1}$$",
        "$$\\boxed{\\sum_{i=1}^{n} \\hat{y}_i \\cdot \\mathbf{w}^\\top} \\qquad \\alpha \\leq \\beta$$",
        "$$a\\ b % why\n\\text{größe} → ∞$$",
    ] {
        let picture = drawn(source, TEXT, 20.);
        assert!(!colors(&picture).is_empty(), "nothing in it: {source}");
    }
}

#[test]
fn what_cannot_be_read_or_has_no_letter_is_not_laid_out() {
    for source in [
        "$$\\frac{1$$",
        "$$\\unknown x$$",
        "$$\\begin{matrix} a$$",
        "$${}$$",
        "$$\\text{\u{4f60}\u{597d}}$$",
        "$$\\def\\a{\\a\\a}\\a$$",
    ] {
        assert!(lay_out(source, TEXT).is_err(), "{source}");
    }
    let nested = |n| format!("$${}x{}$$", "\\sqrt{".repeat(n), "}".repeat(n));
    assert!(lay_out(&nested(20), TEXT).is_ok());
    assert!(lay_out(&nested(500), TEXT).is_err());
    let long = |n| format!("$$x{}$$", " ".repeat(n - 5));
    assert!(lay_out(&long(LONGEST_SOURCE), TEXT).is_ok());
    assert!(lay_out(&long(LONGEST_SOURCE + 1), TEXT).is_err());
}

#[test]
fn what_cannot_be_drawn_says_why_in_one_line() {
    let why = |source: &str| read(source, TEXT).expect_err(source).to_string();
    let long = format!("$$x{}$$", " ".repeat(LONGEST_SOURCE));
    assert_eq!(why(&long), "it is too long: more than 4000 bytes");
    let wide = format!("$${}$$", "a+".repeat(400));
    assert_eq!(why(&wide), "it is too long: it takes too much room");
    let strange = "$$\\text{\u{4f60}\u{597d}}$$";
    assert_eq!(why(strange), "the fonts have no sign '\u{4f60}'");
    let unknown = why("$$\\unknown x$$");
    assert!(unknown.contains("\\unknown"), "{unknown}");
    let lines = why(&format!("$$\\begin{{a{}}} x$$", "\nb".repeat(300)));
    assert!(!lines.contains('\n'), "{lines}");
    assert!(lines.chars().count() <= LONGEST_REASON, "{lines}");
}

#[test]
fn only_a_formula_with_a_picture_counts_as_drawn() {
    assert!(formula_is_drawn("$$\\frac{a}{b}$$"));
    assert!(formula_is_drawn("\\[a\\]"));
    for source in ["$$\\frac{a$$", "$$ $$", "a", ""] {
        assert!(!formula_is_drawn(source), "{source}");
    }
}

#[test]
fn a_formula_too_large_to_be_drawn_sharply_is_not_laid_out() {
    let wide = |n| format!("$${}$$", "a+".repeat(n));
    let tall = |n| format!("$$\\begin{{matrix}}{}\\end{{matrix}}$$", "a\\\\".repeat(n));
    assert!(lay_out(&wide(250), TEXT).is_ok() && lay_out(&tall(300), TEXT).is_ok());
    assert!(lay_out(&wide(400), TEXT).is_err());
    assert!(lay_out(&tall(600), TEXT).is_err());
    for source in ["$$\\rule{99999999em}{1em}$$", "$$\\rule{1em}{99999999em}$$"] {
        assert!(lay_out(source, TEXT).is_err(), "{source}");
    }
}

#[test]
fn a_graphics_card_takes_the_picture_of_any_formula() {
    for source in [
        format!("$${}$$", "a+".repeat(250)),
        format!(
            "$$\\begin{{matrix}}{}\\end{{matrix}}$$",
            "a\\\\".repeat(300)
        ),
        "$$\\rule{70em}{70em}$$".to_owned(),
    ] {
        let list = lay_out(&source, TEXT).expect("it fits");
        let em = largest_em(&list);
        assert!(em >= SMALLEST_READABLE_EM, "{em}");
        let sides = picture(&list, em).unwrap().size(0);
        let (width, height) = (i32::from(sides.width), i32::from(sides.height));
        assert!(
            width.max(height) <= LONGEST_TEXTURE_SIDE as i32,
            "{sides:?}"
        );
        let bytes = (width * height * 4) as f32;
        assert!(bytes <= LARGEST_PICTURE * 1.01, "{sides:?}");
    }
}

#[test]
fn a_picture_is_as_large_as_its_place() {
    for em in [7.3, 20., 61.7] {
        let sides = drawn("$$\\rule{3em}{2em}$$", TEXT, em).size(0);
        let sides = (i32::from(sides.width), i32::from(sides.height));
        assert_eq!(
            sides,
            ((3.4 * em).round() as i32, (2.4 * em).round() as i32)
        );
    }
}

#[test]
fn a_formula_has_the_color_of_the_text_and_the_ones_it_names() {
    let red = [255, 0, 0];
    let parts = |color: u32| [16, 8, 0].map(|shift| (color >> shift) as u8);
    assert_eq!(
        colors(&drawn("$$\\rule{1em}{1em}$$", TEXT, 20.)),
        [parts(TEXT)]
    );
    let two = drawn(
        "$$\\rule{1em}{1em}\\textcolor{red}{\\rule{1em}{1em}}$$",
        BRICK,
        20.,
    );
    assert_eq!(colors(&two), [parts(BRICK), red]);
}

#[test]
fn a_panic_of_the_library_is_no_formula() {
    assert_eq!(caught(|| Some(1)), Some(1));
    assert_eq!(caught(|| None::<i32>), None);
    assert_eq!(caught(|| -> Option<i32> { panic!("in the library") }), None);
}

#[test]
fn old_pictures_that_are_on_no_screen_make_room() {
    let picture = || {
        let pixels = RgbaImage::new(1024, 2048);
        Arc::new(RenderImage::new(vec![Frame::new(pixels)]))
    };
    let look = |n: u32| Look {
        source: "$$x$$".into(),
        color: n,
        em: 20.,
    };
    let mut pictures = Pictures::default();
    let on_screen = picture();
    assert!(
        pictures
            .put_and_take_old_ones(look(0), on_screen.clone())
            .is_empty()
    );
    assert!(
        pictures
            .put_and_take_old_ones(look(1), picture())
            .is_empty()
    );
    assert!(
        pictures
            .put_and_take_old_ones(look(2), picture())
            .is_empty()
    );
    assert!(pictures.get(&look(1)).is_some());
    let gone = pictures.put_and_take_old_ones(look(3), picture());
    assert_eq!(gone.len(), 1);
    let kept: Vec<_> = pictures.kept.iter().map(|(look, _)| look.color).collect();
    assert_eq!(kept, [0, 1, 3]);
    assert_eq!(Arc::strong_count(&on_screen), 2);
}
