use super::*;
use proptest::prelude::*;

fn p(inl: Vec<Inline>) -> Block {
    Block::Paragraph(inl)
}
fn t(s: &str) -> Inline {
    Inline::plain(s)
}
fn text_of(bs: &[Block]) -> String {
    fn inl(v: &[Inline], out: &mut String) {
        for i in v {
            out.push_str(&i.text);
        }
    }
    fn go(bs: &[Block], out: &mut String) {
        for b in bs {
            match b {
                Block::Paragraph(v) | Block::Heading { inlines: v, .. } => inl(v, out),
                Block::List { items, .. } => items.iter().for_each(|i| go(&i.blocks, out)),
                Block::CodeBlock { text, .. } => out.push_str(text),
                Block::Quote(b) => go(b, out),
                Block::Rule => {}
                Block::Table { header, rows } => {
                    header.iter().for_each(|c| inl(c, out));
                    rows.iter().flatten().for_each(|c| inl(c, out));
                }
            }
        }
    }
    let mut s = String::new();
    go(bs, &mut s);
    s
}

#[test]
fn text_len_counts_visible_text() {
    assert_eq!(text_len(&parse("**ab** cd\n\n- e", false)), "ab cd e".len());
}

#[test]
fn codes_for_a_terminal_are_not_drawn() {
    let text = "It says \u{1b}[1mok\u{1b}[0m\n\n- \u{1b}[31mred\u{1b}[0m\n\n\
                | a |\n|---|\n| \u{7}b |\n\n```\n\u{1b}[32mline\u{1b}[0m 1\n\u{1b}]0;t\u{7}two\n```\n";
    let drawn = parse(text, false);
    assert_eq!(drawn[0], p(vec![t("It says ok")]));
    let Some(Block::CodeBlock { text: code, .. }) = drawn.last() else {
        panic!("{drawn:?}");
    };
    assert_eq!(code, "line 1\ntwo\n");
    for (at, _) in text.char_indices() {
        let drawn = format!("{:?}", parse(&text[..at], true));
        let part = ["\\u{", "[3", "[1m", "[0m", "]0;"]
            .iter()
            .find(|c| drawn.contains(**c));
        assert_eq!(part, None, "{drawn}");
    }
}

#[test]
fn a_line_break_is_drawn_in_text_items_and_quotes_but_not_in_a_heading() {
    for streaming in [false, true] {
        assert_eq!(
            parse("1\n2\n**3**", streaming),
            vec![p(vec![
                t("1\n2\n"),
                Inline {
                    bold: true,
                    ..t("3")
                }
            ])]
        );
        assert_eq!(
            parse("> a\n> b", streaming),
            vec![Block::Quote(vec![p(vec![t("a\nb")])])]
        );
        let list = parse("- a\n  b", streaming);
        let [Block::List { items, .. }] = &list[..] else {
            panic!("{list:?}")
        };
        assert_eq!(items[0].blocks, vec![p(vec![t("a\nb")])]);
        let inlines = vec![t("a b")];
        assert_eq!(
            parse("a\nb\n===\n", streaming),
            vec![Block::Heading { level: 1, inlines }]
        );
    }
}

#[test]
fn paragraph_and_breaks() {
    assert_eq!(
        parse(
            "one
two", false
        ),
        vec![p(vec![t("one\ntwo")])]
    );
    assert_eq!(
        parse(
            "one  
two",
            false
        ),
        vec![p(vec![t("one\ntwo")])]
    );
    assert_eq!(parse("a \nb", false), vec![p(vec![t("a\nb")])]);
    assert_eq!(parse("a\n\nb", false).len(), 2);
    assert!(parse("", false).is_empty());
}

#[test]
fn inline_styles() {
    assert_eq!(
        parse("a **b** *c* ~~d~~ `e`", false),
        vec![p(vec![
            t("a "),
            t("b").bold(),
            t(" "),
            t("c").italic(),
            t(" "),
            t("d").strike(),
            t(" "),
            t("e").code(),
        ])]
    );
}

#[test]
fn nested_emphasis() {
    assert_eq!(
        parse("**a *b* c**", false),
        vec![p(vec![
            t("a ").bold(),
            t("b").bold().italic(),
            t(" c").bold()
        ])]
    );
    assert_eq!(
        parse("***x***", false),
        vec![p(vec![t("x").bold().italic()])]
    );
}

#[test]
fn link_and_image() {
    assert_eq!(
        parse("see [the **docs**](http://x.y/z)", false),
        vec![p(vec![
            t("see "),
            t("the ").link("http://x.y/z"),
            t("docs").bold().link("http://x.y/z"),
        ])]
    );
    assert_eq!(text_of(&parse("![alt](u.png)", false)), "alt");
}

#[test]
fn headings() {
    assert_eq!(
        parse("# One\n### Three **b**", false),
        vec![
            Block::Heading {
                level: 1,
                inlines: vec![t("One")]
            },
            Block::Heading {
                level: 3,
                inlines: vec![t("Three "), t("b").bold()]
            },
        ]
    );
}

#[test]
fn lists_nested_ordered_and_tasks() {
    let bs = parse(
        "- a\n  - b\n- c\n\n3. x\n4. y\n\n- [x] done\n- [ ] todo",
        false,
    );
    let Block::List { ordered, items, .. } = &bs[0] else {
        panic!("{bs:?}")
    };
    assert!(!ordered);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].blocks[0], p(vec![t("a")]));
    assert!(matches!(&items[0].blocks[1], Block::List { items, .. } if items.len() == 1));
    let Block::List {
        ordered,
        start,
        items,
    } = &bs[1]
    else {
        panic!("{bs:?}")
    };
    assert!(*ordered && *start == 3 && items.len() == 2);
    let Block::List { items, .. } = &bs[2] else {
        panic!("{bs:?}")
    };
    assert_eq!(items[0].task, Some(true));
    assert_eq!(items[1].task, Some(false));
    assert_eq!(items[0].blocks, vec![p(vec![t("done")])]);
}

#[test]
fn loose_list_items_keep_their_paragraphs() {
    let bs = parse("- a\n\n  more\n- b", false);
    let Block::List { items, .. } = &bs[0] else {
        panic!("{bs:?}")
    };
    assert_eq!(items[0].blocks.len(), 2);
}

#[test]
fn code_blocks() {
    assert_eq!(
        parse("```rust\nfn a() {}\n\nfn b() {}\n```", false),
        vec![Block::CodeBlock {
            lang: Some("rust".into()),
            text: "fn a() {}\n\nfn b() {}\n".into()
        }]
    );
    assert_eq!(
        parse("    indented", false),
        vec![Block::CodeBlock {
            lang: None,
            text: "indented".into()
        }]
    );
    assert_eq!(text_of(&parse("```\n**x** # y\n```", false)), "**x** # y\n");
}

#[test]
fn quote_with_list_inside() {
    let bs = parse("> note\n>\n> - one\n> - two", false);
    let Block::Quote(inner) = &bs[0] else {
        panic!("{bs:?}")
    };
    assert_eq!(inner[0], p(vec![t("note")]));
    assert!(matches!(&inner[1], Block::List { items, .. } if items.len() == 2));
}

#[test]
fn rule() {
    assert_eq!(
        parse("a\n\n---\n\nb", false),
        vec![p(vec![t("a")]), Block::Rule, p(vec![t("b")])]
    );
}

#[test]
fn table() {
    let bs = parse("| a | b |\n|---|---|\n| **x** | y |\n| z | w |", false);
    let Block::Table { header, rows } = &bs[0] else {
        panic!("{bs:?}")
    };
    assert_eq!(header, &vec![vec![t("a")], vec![t("b")]]);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][0], vec![t("x").bold()]);
    assert_eq!(rows[1][1], vec![t("w")]);
}

#[test]
fn html_is_plain_text() {
    let bs = parse("a <b>x</b> c\n\n<div>hi</div>", false);
    assert_eq!(
        text_of(&bs),
        "a <b>x</b> chi</div>".replace("chi", "c<div>hi")
    );
    assert!(bs.iter().all(|b| matches!(b, Block::Paragraph(_))));
}

#[test]
fn unicode_survives() {
    assert_eq!(
        parse("**héllo** 世界 🦀 `ß`", false),
        vec![p(vec![t("héllo").bold(), t(" 世界 🦀 "), t("ß").code()])]
    );
    assert_eq!(parse("**世", true), vec![p(vec![t("世").bold()])]);
}

#[test]
fn long_line() {
    let long = "word ".repeat(2_000);
    assert_eq!(text_of(&parse(&long, false)).len(), long.trim_end().len());
    let one = "x".repeat(10_000);
    assert_eq!(text_of(&parse(&one, true)), one);
    assert_eq!(text_of(&parse(&format!("**{one}"), true)), one);
}

#[test]
fn streaming_closes_emphasis_and_code() {
    assert_eq!(parse("**bol", true), vec![p(vec![t("bol").bold()])]);
    assert_eq!(
        parse("a *it", true),
        vec![p(vec![t("a "), t("it").italic()])]
    );
    assert_eq!(
        parse("a _it", true),
        vec![p(vec![t("a "), t("it").italic()])]
    );
    assert_eq!(parse("~~gone", true), vec![p(vec![t("gone").strike()])]);
    assert_eq!(
        parse("use `fn", true),
        vec![p(vec![t("use "), t("fn").code()])]
    );
    assert_eq!(
        parse("**a *b", true),
        vec![p(vec![t("a ").bold(), t("b").bold().italic()])]
    );
    assert_eq!(parse("`a * b", true), vec![p(vec![t("a * b").code()])]);
}

#[test]
fn streaming_drops_markers_with_nothing_after() {
    assert_eq!(parse("text **", true), vec![p(vec![t("text")])]);
    assert_eq!(parse("text `", true), vec![p(vec![t("text")])]);
    assert_eq!(parse("**bold*", true), vec![p(vec![t("bold").bold()])]);
    assert_eq!(parse("**bold**", true), vec![p(vec![t("bold").bold()])]);
}

#[test]
fn streaming_leaves_plain_text_alone() {
    assert_eq!(parse("a * b", true), vec![p(vec![t("a * b")])]);
    assert_eq!(
        parse("snake_case_name", true),
        vec![p(vec![t("snake_case_name")])]
    );
    assert_eq!(parse("2 * 3 * 4", true), parse("2 * 3 * 4", false));
    assert_eq!(
        parse("- item\n* item2", true),
        parse("- item\n* item2", false)
    );
}

#[test]
fn streaming_closes_fences() {
    assert_eq!(
        parse("```rust\nfn", true),
        vec![Block::CodeBlock {
            lang: Some("rust".into()),
            text: "fn\n".into()
        }]
    );
    assert_eq!(close_open("```rust\nfn\n``"), "```rust\nfn\n```");
    assert_eq!(close_open("~~~\nx\n"), "~~~\nx\n~~~");
    assert_eq!(
        close_open("```\n\n**a\n```\nb **c"),
        "```\n\n**a\n```\nb **c**"
    );
    assert_eq!(close_open("```\n**a"), "```\n**a\n```");
    assert_eq!(close_open("**a\n\nb"), "**a\n\nb");
}

#[test]
fn a_link_on_its_way_that_begins_a_line_is_text_and_no_list_or_code() {
    for (before, link) in [
        ("", "1. Intro"),
        ("", "- a dash"),
        ("", "# a mark"),
        ("", "> said"),
        ("- word\n\n", "    word"),
    ] {
        let known = parse_on(&format!("{before}["), None);
        let text = format!("{before}[{link}](http");
        let whole = parse(&text, true);
        assert_eq!(parse_on(&text, Some((&known.0, known.1))).0, whole);
        let Some(Block::Paragraph(runs)) = whole.last() else {
            panic!("{text:?}: {whole:?}")
        };
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text.trim_start(), link.trim_start());
        assert_eq!(runs[0].link, None, "no address yet");
    }
}

#[test]
fn a_link_on_its_way_shows_its_text_and_not_its_address() {
    for link in [
        "[the **docs**](http://x.y/a_(b)_c \"a *title\")",
        "[the **docs**](<http://x.y/a b> 'it')",
        "![the **docs**](pic\\).png)",
    ] {
        let whole = format!("see {link} and");
        let from = whole.find("](").unwrap() + 2;
        let to = 4 + link.len();
        for at in from..to {
            let got = parse(&whole[..at], true);
            assert_eq!(got, parse("see the **docs**", false), "{}", &whole[..at]);
        }
        assert_eq!(parse(&whole[..to], true), parse(&whole[..to], false));
    }
    assert_eq!(parse("**[a](x", true), parse("**a**", false));
    assert_eq!(parse("**[é](/_é) b", true), parse("**[é](/_é) b**", false));
    for no_link in ["f[0](a b", "f[0](\"a\" b", "`f[0](a", "\\[a](b", "a](b"] {
        let shown = text_of(&parse(no_link, true));
        assert!(shown.contains("]("), "{no_link}: {shown}");
    }
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

#[test]
fn fuzz_never_panics_and_keeps_letters() {
    const BITS: [&str; 22] = [
        "a", "b", "c", "x", "é", "世", " ", " ", "\n", "\n\n", "**", "*", "_", "~~", "`", "``",
        "# ", "> ", "- ", "1. ", "    ", "---\n",
    ];
    let mut rng = Lcg(7);
    for _ in 0..600 {
        let s: String = (0..rng.next(40) + 1)
            .map(|_| BITS[rng.next(BITS.len())])
            .collect();
        for streaming in [false, true] {
            let bs = parse(&s, streaming);
            if s.contains("```") || s.contains("~~~") {
                continue;
            }
            let want: String = s.chars().filter(|c| c.is_alphabetic()).collect();
            let got: String = text_of(&bs).chars().filter(|c| c.is_alphabetic()).collect();
            assert_eq!(got, want, "streaming={streaming} input={s:?}");
        }
    }
}

const PIECES: &[&str] = &[
    "\n",
    "\n",
    "\n\n",
    "\n\n",
    " ",
    "    ",
    "  ",
    "\t",
    "\r\n",
    "word",
    "two words",
    "a *b",
    "**",
    "*",
    "_",
    "~~",
    "`",
    "``",
    "b* c",
    "caf\u{e9} \u{1f980}\u{200d}\u{1f525}",
    "# Head",
    "#",
    "---",
    "--",
    "===",
    "=",
    "***",
    "- ",
    "- item",
    "* other",
    "+ ",
    "1. ",
    "2. two",
    "10) ten",
    "- [ ] ",
    "- [x] done",
    "  more of it",
    "    deeper",
    "> ",
    "> quote",
    ">",
    "```",
    "```rust\n",
    "~~~",
    "`````",
    "    ```",
    "- ```\n",
    "| a | b |",
    "|---|---|",
    "| 1 | 2 |",
    "a | b\n",
    "--- | ---\n",
    "<div>",
    "</div>",
    "<!-- ",
    "-->",
    "<pre>",
    "</pre>",
    "<b>",
    "<?",
    "?>",
    "[a]",
    "[a]: /url",
    "[a]:",
    " /url 'title",
    "'",
    "[a][b]",
    "[b]: <x>",
    "](",
    "[c](d)",
    "[",
    "]",
    ":",
    "> [a]: /in",
    "- [b]: /in",
    "\\",
    "&amp;",
    "&",
    "http://x.y",
];

proptest! {
    #![proptest_config(ProptestConfig { cases: 3000, failure_persistence: None, ..Default::default() })]

    #[test]
    fn a_text_read_on_is_the_text_read_whole(
        pieces in prop::collection::vec(prop::sample::select(PIECES), 1..60),
        steps in prop::collection::vec(1usize..12, 1..40),
    ) {
        let whole = pieces.concat();
        let mut ends = whole.char_indices().map(|(i, _)| i).skip(1).chain([whole.len()]);
        let mut known: Option<(Blocks, Cut)> = None;
        for step in steps.iter().cycle() {
            let Some(end) = ends.nth(step - 1).or(known.is_none().then_some(whole.len())) else {
                break;
            };
            let text = &whole[..end];
            let next = parse_on(text, known.as_ref().map(|(b, c)| (b, *c)));
            prop_assert_eq!(&next.0, &parse(text, true), "{:?} on from {:?}", text, known);
            known = Some(next);
        }
    }
}

#[test]
fn a_cut_leaves_open_what_may_still_change() {
    let cut = |t: &str| parse_on(t, None).1;
    let at = |at, blocks| Cut { at, blocks };
    assert_eq!(cut("one\n\ntwo"), at(0, 0), "a line that is not whole");
    assert_eq!(cut("one\n\ntwo\n"), at(5, 1));
    assert_eq!(cut("- a\n\n- b\n"), at(0, 0), "one list");
    assert_eq!(cut("```\na\n\nb\n"), at(0, 0), "an open fence");
    assert_eq!(cut("<!-- a\n\nb\n"), at(0, 0), "an open comment");
    assert_eq!(
        cut("[a]\n\n[a]: /url\n\nb\n"),
        at(0, 0),
        "a definition holds for all"
    );
}

#[test]
fn a_message_of_yours_stands_as_written() {
    let text = "Fix **this**:\n- a\n    b\n\n# log\n`x` <br>";
    assert_eq!(written(text), vec![p(vec![t(text)])]);
    let ends = "\r\n  a\r\n\tb\n\n";
    assert_eq!(written(ends), vec![p(vec![t("  a\n    b")])]);
    assert_eq!(written(" \n"), vec![]);
}
