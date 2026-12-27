use super::super::{Align, Block, Cut, Inline, ListItem, Table, parse, parse_on};

fn words(text: &str) -> Block {
    Block::Paragraph(vec![Inline::plain(text)])
}

fn formula(source: &str) -> Block {
    Block::Formula(source.into())
}

fn heading(text: &str) -> Block {
    Block::Heading {
        level: 1,
        inlines: vec![Inline::plain(text)],
    }
}

fn list(blocks: Vec<Block>) -> Block {
    let item = ListItem { task: None, blocks };
    Block::List {
        ordered: false,
        start: 1,
        items: vec![item],
    }
}

fn code(text: &str) -> Block {
    Block::CodeBlock {
        lang: None,
        text: text.into(),
    }
}

fn tex(text: &str) -> Block {
    Block::CodeBlock {
        lang: Some("tex".into()),
        text: text.into(),
    }
}

fn table(head: &str, cell: &str) -> Block {
    let row = |text| vec![vec![Inline::plain(text)]];
    Block::Table(Box::new(Table {
        align: vec![Align::Left],
        header: row(head),
        rows: vec![row(cell)],
    }))
}

#[test]
fn a_formula_on_lines_of_its_own_is_one_block() {
    let long = "$$\n\\begin{aligned}\na_1 &= *b* \\\\[2pt]\n- c &> 0\n= d\n\\end{aligned}\n$$";
    for (text, blocks) in [
        ("$$x^2$$", vec![formula("$$x^2$$")]),
        ("\\[x_1 * y_1\\]", vec![formula("\\[x_1 * y_1\\]")]),
        (long, vec![formula(long)]),
        (
            "So\n$$a$$\nand\n\n\\[\nb\n\\]  \nend",
            vec![
                words("So"),
                formula("$$a$$"),
                words("and"),
                formula("\\[\nb\n\\]"),
                words("end"),
            ],
        ),
        (
            "- so\n  $$\n  a\n    b\n  $$\n\nend",
            vec![
                list(vec![words("so"), formula("$$\na\n  b\n$$")]),
                words("end"),
            ],
        ),
        ("- $$a$$", vec![list(vec![formula("$$a$$")])]),
        (
            "- # a\n  $$b$$",
            vec![list(vec![heading("a"), formula("$$b$$")])],
        ),
        (
            "> \\[\n> a\n>   > b\n> \\]",
            vec![Block::Quote(vec![formula("\\[\na\n  > b\n\\]")])],
        ),
        ("> $$\n> a$$", vec![Block::Quote(vec![formula("$$\na$$")])]),
        ("$$\na\\$$\n$$", vec![formula("$$\na\\$$\n$$")]),
        ("\\[a \\\\]\n\\]", vec![formula("\\[a \\\\]\n\\]")]),
    ] {
        assert_eq!(parse(text, false), blocks, "{text}");
        assert_eq!(parse(&format!("{text}\n"), true), blocks, "{text}");
    }
}

#[test]
fn what_is_no_formula_stays_as_it_was() {
    for (text, shown) in [
        ("echo $$ and kill $$", words("echo $$ and kill $$")),
        ("where $$x$$ is", words("where $$x$$ is")),
        ("$$x$$ is", words("$$x$$ is")),
        ("so $a_{ij}$ and $b$", words("so $a_{ij}$ and $b$")),
        ("so \\(a_1\\)", words("so (a_1)")),
        ("$$", words("$$")),
        ("$$ $$", words("$$ $$")),
        ("$$x", words("$$x")),
        ("\\\\[2pt]", words("\\[2pt]")),
        ("$$5 now, $$6 later", words("$$5 now, $$6 later")),
        ("PID=$$\nkill $$", words("PID=$$\nkill $$")),
        ("| $$x$$ |\n|---|\n| \\[y\\] |", table("$$x$$", "[y]")),
        ("```\n$$x$$\n```", code("$$x$$\n")),
        ("~~~tex\n\\[\nx\n\\]\n~~~", tex("\\[\nx\n\\]\n")),
        ("    $$x$$", code("$$x$$")),
        (
            "`a\n$$x$$\nb`",
            Block::Paragraph(vec![Inline::plain("a $$x$$ b").code()]),
        ),
        ("<div>\n$$x$$\n</div>", words("<div>\n$$x$$\n</div>")),
        ("\u{1}\n$$x$$", words("\n$$x$$")),
    ] {
        assert_eq!(parse(text, false), [shown], "{text}");
    }
    let deep = parse("[a]: b\n    $$x$$", false);
    assert_eq!(deep, [words("$$x$$")]);
    let apart = parse("$$\na\n\nb\n$$", false);
    assert_eq!(apart, [words("$$\na"), words("b\n$$")]);
}

#[test]
fn an_unfinished_formula_is_its_source_and_never_anything_between() {
    let source = "\\[\n\\frac{a_1}{b*} = *c_2\n\\]";
    let text = format!("So\n\n{source}\n\nend");
    let from = "So\n\n".len();
    for to in from + 2..=from + source.len() {
        let shown = text[from..to].trim_end();
        assert_eq!(parse(&text[..to], true), [words("So"), words(shown)]);
    }
    let whole = parse(&text[..=from + source.len()], true);
    assert_eq!(whole, [words("So"), formula(source)]);
}

#[test]
fn a_line_that_still_grows_is_no_formula_yet() {
    for source in ["$$x_1$$", "\\[x_1\\]", "$$\nx_1\n$$  "] {
        let shown = source.trim_end();
        assert_eq!(parse(source, true), [words(shown)], "{source}");
        assert_eq!(parse(source, false), [formula(shown)], "{source}");
        let whole = format!("{source}\n");
        assert_eq!(parse(&whole, true), [formula(shown)], "{source}");
    }
    assert_eq!(parse("$$x_1$$ is", true), [words("$$x_1$$ is")]);
}

#[test]
fn a_reply_that_grows_has_the_formulas_of_the_whole_one() {
    let text = "Take\n\n$$\na_1\n$$\n\n- so\n\n  \\[b\\]\n\n```\n$$c$$\n```\n\n$$d$$\nand `$$`\n\nend\n\n$$e";
    let mut known: Option<(super::super::Blocks, Cut)> = None;
    for to in 0..=text.len() {
        let next = parse_on(&text[..to], known.as_ref().map(|(b, cut)| (b, *cut)));
        assert_eq!(next.0, parse(&text[..to], true), "{to}");
        known = Some(next);
    }
    assert!(known.unwrap().1.at > text.find("end").unwrap() - 2);
}

#[test]
fn a_formula_below_the_deepest_level_has_the_marks_above_it() {
    let text = format!("{}$$a$$", "> ".repeat(11));
    let mut inner = parse(&text, false);
    for _ in 0..10 {
        let [Block::Quote(blocks)] = &inner[..] else {
            panic!("{inner:?}");
        };
        inner = blocks.clone();
    }
    assert_eq!(inner, [words("> "), formula("$$a$$")]);
}
