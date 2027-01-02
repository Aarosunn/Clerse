use super::super::{Align, Block, Cut, Inline, ListItem, Table, parse, parse_on};
use super::*;
use proptest::prelude::*;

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
fn a_closing_dollar_sign_opens_no_new_formula() {
    for text in [
        "$$\nx\n$$.\nmore words",
        "$$\nx\n$$.",
        "$$\n$$\nmore words",
        "$$\nx\n$$.\n*more* words",
        "$$\nx\n  $$.\nmore words",
        "> $$\n> x\n> $$.\n> more words",
        "$$\n\\[x\\]\n$$.\n| a |\n|---|",
    ] {
        assert_eq!(parse(text, true), parse(text, false), "{text}");
    }
    assert_eq!(
        parse("$$\nx\n$$.\nmore words", true),
        [words("$$\nx\n$$.\nmore words")]
    );
    assert_eq!(
        parse("$$\nx\n$$.\n*more* words", true),
        [Block::Paragraph(vec![
            Inline::plain("$$\nx\n$$.\n"),
            Inline::plain("more").italic(),
            Inline::plain(" words"),
        ])]
    );
    assert_eq!(
        parse("$$\nx\n$$.\ny\n$$ a\nb", true),
        [words("$$\nx\n$$.\ny"), words("$$ a\nb")]
    );
}

#[test]
fn a_closing_dollar_sign_can_still_begin_a_whole_formula() {
    for streaming in [false, true] {
        assert_eq!(
            parse("$$5 is the price\n$$x^2$$\nmore", streaming),
            [words("$$5 is the price"), formula("$$x^2$$"), words("more")]
        );
        assert_eq!(
            parse("$$\nx\n$$y$$\n", streaming),
            [words("$$\nx"), formula("$$y$$")]
        );
        assert_eq!(
            parse("$$\nx\n$$.\n$$\ny", streaming),
            [words("$$\nx"), formula("$$.\n$$"), words("y")]
        );
        let items = [words("$$ is the PID"), formula("$$x$$")];
        let items = items.map(|block| ListItem {
            task: None,
            blocks: vec![block],
        });
        let list = Block::List {
            ordered: false,
            start: 1,
            items: items.into(),
        };
        assert_eq!(parse("- $$ is the PID\n- $$x$$\n", streaming), [list]);
    }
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

#[test]
fn a_piece_in_a_stream_is_read_as_in_the_whole() {
    use clerse_theme::sprig::{self, Piece, tiny::TINY};
    sprig::start(&[TINY], &[]);
    let piece = |source: &str| {
        Block::Sprig(Piece {
            sprig: "tiny",
            source: source.into(),
        })
    };
    let text = "Take\n\n{{\na_1\n}}\n\n- so\n\n  {{b}}\n\n> {{\n> c\n> }}\n\n```\n{{c}}\n```\n\n\
        {{d}}\n%%%é%%%\n@f@\n$$g$$\nand {{h}}\n@@\n\nend\n";
    let whole = [
        words("Take"),
        piece("{{\na_1\n}}"),
        list(vec![words("so"), piece("{{b}}")]),
        Block::Quote(vec![piece("{{\nc\n}}")]),
        code("{{c}}\n"),
        piece("{{d}}"),
        piece("%%%é%%%"),
        piece("@f@"),
        formula("$$g$$"),
        words("and {{h}}\n@@"),
        words("end"),
    ];
    assert_eq!(parse(text, false), whole);
    let mut known: Option<(super::super::Blocks, Cut)> = None;
    for (to, _) in text.char_indices().chain([(text.len(), ' ')]) {
        let next = parse_on(&text[..to], known.as_ref().map(|(b, cut)| (b, *cut)));
        assert_eq!(next.0, parse(&text[..to], true), "{to}");
        known = Some(next);
    }
    assert_eq!(known.unwrap().0, whole.to_vec());
    assert_eq!(
        parse("{{a}}", true),
        [words("{{a}}")],
        "its line still grows"
    );
    for text in ["$$\n@ a @ b\n$$.\nmore words", "@\nx\n@.\nmore"] {
        assert_eq!(parse(text, true), parse(text, false), "{text}");
    }
}

fn parsed_bytes(text: &str) -> usize {
    let mut reader = Reader::new(text, false);
    let mut parsed = 0;
    while reader.done < text.len() {
        let from = reader.outermost_block;
        reader.read_on();
        parsed += reader.done - from + LEAST_READ;
    }
    parsed
}

#[test]
fn the_work_grows_with_the_text_and_not_with_its_square() {
    for piece in [
        "Some words about it.\n\n$$\na = b\n$$\n\nMore of it.\n\n",
        "Some words about it.\n$$\na < b\n$$\nwhere $|a|$ is\n\n",
        "- Some words about it.\n\n  $$\n  a = b\n  $$\n\n",
        "- Some words about it:\n  \\[\n  a = b\n  \\]\n  and so on\n",
        "> $$a$$\n>\n",
        "$$a$$\n",
        "- $$a$$\n",
        "$$ a\n",
        "- \\[ a\n",
    ] {
        let work = parsed_bytes(&piece.repeat(2_000)) / 2_000;
        assert!(work <= 4 * piece.len() + LEAST_READ, "{piece}: {work}");
    }
}

#[test]
fn a_sign_that_nothing_closes_is_looked_for_once() {
    let text = "\\[ a\n".repeat(40);
    let (mut unclosed, mut closing) = (Unclosed::new(), Closing::new());
    assert!(read(&text, 0, 0, false, &mut unclosed, &mut closing).is_none());
    assert_eq!(unclosed["\\]"].to, text.len());
    let closed = format!("{text}\n\\[b\\]");
    let from = text.len() + 1;
    assert!(read(&closed, from, 0, false, &mut unclosed, &mut closing).is_some());
}

#[test]
fn a_search_that_ended_in_a_quote_says_nothing_about_the_text_around_it() {
    let text = "> \\[ a\n- \\[ b\n>\n\\]";
    let mut reader = Reader::new(text, false);
    while reader.done < text.len() {
        reader.read_on();
    }
    let source = "\\[ b\n>\n\\]".to_owned();
    assert_eq!(reader.found, [Found::Formula(source)]);
}

fn read_again_for_each(text: &str, streaming: bool) -> (String, Vec<Found>) {
    let mut masked = text.to_owned();
    let mut found = vec![];
    let mut done = 0;
    let mut closing = Closing::new();
    while let Some(next) = first_from(text, &masked, done, streaming, &mut closing) {
        let marks = (next.to - next.from).saturating_sub(2).max(1);
        let mask = format!("# {}", MASK.to_string().repeat(marks));
        let mut with = masked.clone();
        with.replace_range(next.from..next.to, &mask);
        if ends_in_heading(&with[..next.from + mask.len()]) {
            masked = with;
            found.push(next.formula);
        }
        done = next.to;
    }
    (masked, found)
}

fn first_from(
    text: &str,
    masked: &str,
    done: usize,
    streaming: bool,
    closing: &mut Closing,
) -> Option<Next> {
    let (mut quotes, mut starts_line) = (0, false);
    for (ev, range) in Parser::new_ext(masked, options()).into_offset_iter() {
        let from = range.start - usize::from(masked[..range.start].ends_with('\\'));
        if starts_line && from >= done && matches!(ev, Event::Text(_)) {
            let next = read(text, from, quotes, streaming, &mut Unclosed::new(), closing);
            if next.is_some() {
                return next;
            }
        }
        starts_line = starts_line_behind(&ev, &masked[range.start..]);
        match ev {
            Event::Start(Tag::BlockQuote(_)) => quotes += 1,
            Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
            _ => {}
        }
    }
    None
}

const PIECES: &[&str] = &[
    "\n",
    "\n",
    "\n",
    "\n\n",
    "\n\n",
    "  ",
    "    ",
    " ",
    "$$",
    "$$",
    "$$x$$",
    "$$x$$\n",
    "$$\na\n$$",
    "\\[",
    "\\]",
    "\\[a\\]\n",
    "\n  $$b$$\n",
    "$$`$$\n",
    "$$a<b$$\n",
    "`",
    "```",
    "\n```\n",
    "> ",
    "> ",
    "- ",
    "- ",
    "1. ",
    "2. ",
    "- [ ] ",
    "# ",
    "---\n",
    "===\n",
    "|",
    "|a|b|\n|---|---|\n",
    "<div>\n",
    "<a ",
    "<!--",
    "-->",
    "[a]: b\n",
    "[",
    "](u)",
    "*",
    "**",
    "\\",
    "word",
    "wo rd\n",
    "\t",
    "\r\n",
    "é",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    #[test]
    fn formulas_read_in_parts_are_the_ones_read_one_by_one(
        pieces in prop::collection::vec(prop::sample::select(PIECES), 1..50),
        streaming: bool,
        least_read in 0usize..40,
    ) {
        let text = pieces.concat();
        let mut reader = Reader::new(&text, streaming);
        reader.least_read = least_read;
        while reader.done < text.len() {
            reader.read_on();
        }
        let (masked, found) = read_again_for_each(&text, streaming);
        prop_assert_eq!(&reader.masked, &masked, "{:?}", text);
        prop_assert_eq!(Vec::from(reader.found), found, "{:?}", text);
    }
}
