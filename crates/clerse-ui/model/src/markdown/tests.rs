use super::*;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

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
                Block::FileHead(v) | Block::Paragraph(v) | Block::Heading { inlines: v, .. } => {
                    inl(v, out);
                }
                Block::List { items, .. } => items.iter().for_each(|i| go(&i.blocks, out)),
                Block::CodeBlock { text, .. }
                | Block::Formula(text)
                | Block::Sprig(Piece { source: text, .. }) => out.push_str(text),
                Block::Quote(b) => go(b, out),
                Block::Rule => {}
                Block::Table(t) => {
                    t.header.iter().for_each(|c| inl(c, out));
                    t.rows.iter().flatten().for_each(|c| inl(c, out));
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
    let Block::Table(table) = &bs[0] else {
        panic!("{bs:?}")
    };
    let (header, rows) = (&table.header, &table.rows);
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

fn links_of(blocks: &[Block]) -> Vec<(String, String)> {
    fn of_runs(runs: &[Inline], out: &mut Vec<(String, String)>) {
        let linked = runs
            .iter()
            .filter_map(|r| Some((r.text.clone(), r.link.clone()?)));
        out.extend(linked);
    }
    let mut out = vec![];
    for b in blocks {
        match b {
            Block::FileHead(v) | Block::Paragraph(v) | Block::Heading { inlines: v, .. } => {
                of_runs(v, &mut out);
            }
            Block::List { items, .. } => {
                items.iter().for_each(|i| out.extend(links_of(&i.blocks)));
            }
            Block::Quote(inner) => out.extend(links_of(inner)),
            Block::Table(t) => {
                let cells = t.header.iter().chain(t.rows.iter().flatten());
                cells.for_each(|c| of_runs(c, &mut out));
            }
            Block::CodeBlock { .. } | Block::Rule | Block::Formula(_) | Block::Sprig(_) => {}
        }
    }
    out
}

#[test]
fn a_plain_https_address_is_a_link_to_itself() {
    let table: &[(&str, &[&str])] = &[
        ("https://a.b", &["https://a.b"]),
        (
            "see https://a.b/x?y=1&z=%20#c now",
            &["https://a.b/x?y=1&z=%20#c"],
        ),
        (
            "https://a.b/x\nhttps://c.d/",
            &["https://a.b/x", "https://c.d/"],
        ),
        ("Read https://a.b/x.", &["https://a.b/x"]),
        ("https://a.b/x.html, then", &["https://a.b/x.html"]),
        ("Is it https://a.b/x?!", &["https://a.b/x"]),
        ("(https://a.b/x)", &["https://a.b/x"]),
        ("(see https://a.b/x).", &["https://a.b/x"]),
        ("[https://a.b/x]", &["https://a.b/x"]),
        ("(https://a.b/x_(y))", &["https://a.b/x_(y)"]),
        (
            "\"https://a.b/x\", '\u{201c}https://c.d\u{201d}'",
            &["https://a.b/x", "https://c.d"],
        ),
        (
            "**https://a.b/x**: *https://c.d*.",
            &["https://a.b/x", "https://c.d"],
        ),
        ("https://a.b/__init__.py", &["https://a.b/__init__.py"]),
        (
            "https://a.b/_x_/*y*/~~z~~/",
            &["https://a.b/_x_/*y*/~~z~~/"],
        ),
        ("https://a.b/***x***/", &["https://a.b/***x***/"]),
        ("**https://a.b/_x_**", &["https://a.b/_x_"]),
        ("https://a.b/x\\_y", &["https://a.b/x_y"]),
        ("# https://a.b/x", &["https://a.b/x"]),
        (
            "- https://a.b/x\n  > https://c.d",
            &["https://a.b/x", "https://c.d"],
        ),
        (
            "|https://a.b|c|\n|-|-|\n|d|https://c.d/_x_|",
            &["https://a.b", "https://c.d/_x_"],
        ),
        ("<p>https://a.b</p>", &["https://a.b"]),
        (
            "> > > > > > > > > > > - https://a.b/__init__.py.",
            &["https://a.b/__init__.py"],
        ),
        ("https://a.b/https://c.d", &["https://a.b/https://c.d"]),
        ("\u{8bf7}\u{770b}https://a.b/x", &["https://a.b/x"]),
        (
            "caf\u{e9} https://\u{e9}.b/\u{e9}.",
            &["https://\u{e9}.b/\u{e9}"],
        ),
    ];
    for streaming in [false, true] {
        for (text, addresses) in table {
            let want: Vec<_> = addresses
                .iter()
                .map(|a| (a.to_string(), a.to_string()))
                .collect();
            assert_eq!(
                links_of(&parse(text, streaming)),
                want,
                "{text:?}, {streaming}"
            );
        }
    }
}

#[test]
fn bold_text_beside_an_address_stays_bold() {
    let link = |address: &str| t(address).link(address);
    let x = || link("https://a.b/x");
    let table = [
        (
            "**https://a.b/x**\u{2014}**the docs**",
            vec![x().bold(), t("\u{2014}"), t("the docs").bold()],
        ),
        (
            "**https://a.b/x**/**https://c.d**",
            vec![x().bold(), t("/"), link("https://c.d").bold()],
        ),
        (
            "**https://a.b/x**(*beta*)",
            vec![x().bold(), t("("), t("beta").italic(), t(")")],
        ),
        (
            "https://a.b/x.**Note** it",
            vec![x(), t("."), t("Note").bold(), t(" it")],
        ),
        (
            "https://a.b/x**Note**, ~~old~~",
            vec![x(), t("Note").bold(), t(", "), t("old").strike()],
        ),
        (
            "https://a.b/x\u{2014}**not** it",
            vec![x(), t("\u{2014}"), t("not").bold(), t(" it")],
        ),
        (
            "https://a.b/x\u{3002}**\u{6ce8}\u{610f}**\u{ff1a}",
            vec![
                x(),
                t("\u{3002}"),
                t("\u{6ce8}\u{610f}").bold(),
                t("\u{ff1a}"),
            ],
        ),
        (
            "**https://a.b/x**: https://a.b/x#y.__init__",
            vec![x().bold(), t(": "), link("https://a.b/x#y.__init__")],
        ),
    ];
    for streaming in [false, true] {
        for (text, want) in &table {
            assert_eq!(
                parse(text, streaming),
                vec![p(want.clone())],
                "{text:?}, {streaming}"
            );
        }
    }
    for on_its_way in ["**https://a.b/x**\u{2014}**the do", "https://a.b/x.**No"] {
        let closed = format!("{on_its_way}**");
        assert_eq!(parse(on_its_way, true), parse(&closed, false));
    }
}

#[test]
fn an_address_ends_at_punctuation_of_any_script_but_not_at_its_letters() {
    let table = [
        ("https://a.b/x\u{2014}see the rest", "https://a.b/x"),
        ("https://a.b\u{2014}not c.d", "https://a.b"),
        ("https://a.b/x\u{2026}and", "https://a.b/x"),
        ("\u{201c}https://a.b/x\u{201d}and", "https://a.b/x"),
        ("https://a.b\u{2019}s docs", "https://a.b"),
        (
            "\u{ff08}\u{89c1}https://a.b/x\u{ff09}\u{7136}",
            "https://a.b/x",
        ),
        ("https://a.b/x\u{3002}\u{7136}", "https://a.b/x"),
        ("https://a.b/x\u{ff0c}\u{7136}", "https://a.b/x"),
        ("\u{300c}https://a.b/x\u{300d}\u{7136}", "https://a.b/x"),
        (
            "https://a.b/\u{4e2d}\u{6587}/\u{fc}.",
            "https://a.b/\u{4e2d}\u{6587}/\u{fc}",
        ),
        (
            "https://a.b/\u{30b8}\u{30fb}\u{30ec} x",
            "https://a.b/\u{30b8}\u{30fb}\u{30ec}",
        ),
        ("https://a.b/\u{928}\u{94d} x", "https://a.b/\u{928}\u{94d}"),
    ];
    for streaming in [false, true] {
        for (text, address) in table {
            let want = vec![(address.to_string(), address.to_string())];
            assert_eq!(
                links_of(&parse(text, streaming)),
                want,
                "{text:?}, {streaming}"
            );
        }
    }
}

#[test]
fn code_and_what_is_no_whole_address_get_no_link() {
    for text in [
        "`https://a.b`",
        "`` git clone https://a.b/x ``",
        "```\nhttps://a.b\n```",
        "    https://a.b",
        "https://",
        "https://...",
        "https://<host>/x",
        "git+https://a.b",
        "xhttps://a.b",
        "[https://a.b]()",
    ] {
        for streaming in [false, true] {
            assert_eq!(
                links_of(&parse(text, streaming)),
                [],
                "{text:?}, {streaming}"
            );
        }
    }
    let to = |text: &str, address: &str| vec![(text.to_string(), address.to_string())];
    let written = parse("[https://a.b](https://c.d/x)", false);
    assert_eq!(links_of(&written), to("https://a.b", "https://c.d/x"));
}

#[test]
fn a_plain_address_on_its_way_is_never_more_than_what_was_written() {
    for (before, address, after) in [
        ("See ", "https://a.b/__init__.py", ". Then"),
        ("**See (", "https://a.b/_x/~~y~~/*z", ").** Then"),
        ("_See ", "https://a.b/_x/y", " now"),
        ("- one\n- *two* ", "https://a.b/x_(y)", ", three"),
    ] {
        let whole = format!("{before}{address}{after}");
        let first = before.len() + "https://".len() + 1;
        for at in first..=whole.len() {
            let drawn = parse(&whole[..at], true);
            let [(text, link)] = &links_of(&drawn)[..] else {
                panic!("{:?}: {drawn:?}", &whole[..at])
            };
            assert_eq!(text, link);
            assert!(
                address.starts_with(link.as_str()),
                "{link} in {:?}",
                &whole[..at]
            );
            if at >= before.len() + address.len() {
                assert_eq!(link, address, "{:?}", &whole[..at]);
            }
            assert_eq!(text_of(&drawn).matches("https://").count(), 1);
        }
    }
}

#[test]
fn italic_text_around_an_address_stays_italic_while_it_is_written() {
    for (written, shown) in [
        (
            "_Source: https://a.b/x/__init__.py_",
            "Source: https://a.b/x/__init__.py",
        ),
        ("_See https://a.b/_x_/y now_", "See https://a.b/_x_/y now"),
        ("_See **https://a.b/_x** now_", "See https://a.b/_x now"),
        (
            "*See https://a.b/*x*/y, _z_ now*",
            "See https://a.b/*x*/y, z now",
        ),
    ] {
        for at in 2..=written.len() {
            let drawn = parse(&written[..at], true);
            let [Block::Paragraph(runs)] = &drawn[..] else {
                panic!("{:?}: {drawn:?}", &written[..at])
            };
            assert!(
                runs.iter().all(|r| r.italic),
                "{:?}: {runs:?}",
                &written[..at]
            );
            let text = text_of(&drawn);
            assert!(shown.starts_with(&text), "{:?}: {text:?}", &written[..at]);
        }
    }
    let items = "- _one\n- https://a.b/_x/y";
    assert_eq!(text_of(&parse(items, true)), "_onehttps://a.b/_x/y");
}

#[test]
fn italic_text_ends_behind_an_address_and_not_inside_it() {
    let link = |address: &str| t(address).link(address);
    let table = [
        (
            "_Source: https://a.b/_next/data.js_",
            vec![
                t("Source: ").italic(),
                link("https://a.b/_next/data.js").italic(),
            ],
        ),
        (
            "_Source: https://a.b/_index.md_.",
            vec![
                t("Source: ").italic(),
                link("https://a.b/_index.md").italic(),
                t("."),
            ],
        ),
        (
            "_See https://a.b/_next/x for more_",
            vec![
                t("See ").italic(),
                link("https://a.b/_next/x").italic(),
                t(" for more").italic(),
            ],
        ),
        (
            "_Source: https://a.b/Rust_(language)_",
            vec![
                t("Source: ").italic(),
                link("https://a.b/Rust_(language)").italic(),
            ],
        ),
        (
            "_See https://a.b/_x_ now_",
            vec![
                t("See ").italic(),
                link("https://a.b/_x_").italic(),
                t(" now").italic(),
            ],
        ),
        (
            "_See https://a.b/__init___",
            vec![t("See ").italic(), link("https://a.b/__init__").italic()],
        ),
        (
            "*See https://a.b/*x*",
            vec![t("See ").italic(), link("https://a.b/*x").italic()],
        ),
        (
            "_https://a.b/_x_, _https://c.d/_y_",
            vec![
                link("https://a.b/_x").italic(),
                t(", "),
                link("https://c.d/_y").italic(),
            ],
        ),
        (
            "https://a.b/_x_ and _b_",
            vec![link("https://a.b/_x_"), t(" and "), t("b").italic()],
        ),
        (
            "[https://a.b/_x_](https://c.d/_y_)",
            vec![t("https://a.b/_x_").link("https://c.d/_y_")],
        ),
        ("<https://a.b/_x_>", vec![link("https://a.b/_x_")]),
        ("`https://a.b/_x_`", vec![t("https://a.b/_x_").code()]),
    ];
    for streaming in [false, true] {
        for (text, want) in &table {
            assert_eq!(
                parse(text, streaming),
                vec![p(want.clone())],
                "{text:?}, {streaming}"
            );
        }
    }
    assert_eq!(
        parse("`https://a.b/_x", true),
        parse("`https://a.b/_x`", false)
    );
}

fn assert_drawn_finished_and_on_its_way(table: &[(&str, Vec<Inline>)]) {
    for streaming in [false, true] {
        for (text, want) in table {
            assert_eq!(
                parse(text, streaming),
                vec![p(want.clone())],
                "{text:?}, {streaming}"
            );
        }
    }
}

#[test]
fn a_mark_around_an_address_with_shorter_marks_closes_behind_it() {
    let link = |address: &str| t(address).link(address);
    assert_drawn_finished_and_on_its_way(&[
        (
            "~~https://a.b/~user~~",
            vec![link("https://a.b/~user").strike()],
        ),
        (
            "**~~See https://a.b/~user/x~~**",
            vec![
                t("See ").bold().strike(),
                link("https://a.b/~user/x").bold().strike(),
            ],
        ),
        (
            "__Source: https://a.b/_next/data.js__",
            vec![
                t("Source: ").bold(),
                link("https://a.b/_next/data.js").bold(),
            ],
        ),
        (
            "__See https://a.b/_next/x__ y",
            vec![
                t("See ").bold(),
                link("https://a.b/_next/x").bold(),
                t(" y"),
            ],
        ),
        (
            "_See https://a.b/__init___",
            vec![t("See ").italic(), link("https://a.b/__init__").italic()],
        ),
        (
            "_Source: https://a.b/x/__init__.py_",
            vec![
                t("Source: ").italic(),
                link("https://a.b/x/__init__.py").italic(),
            ],
        ),
    ]);
    for streaming in [false, true] {
        let drawn = parse("- ~~Old page: https://a.b/~user/notes.html~~", streaming);
        let [Block::List { items, .. }] = &drawn[..] else {
            panic!("{drawn:?}")
        };
        let address = link("https://a.b/~user/notes.html");
        let want = p(vec![t("Old page: ").strike(), address.strike()]);
        assert_eq!(items[0].blocks, [want], "{streaming}");
    }
}

#[test]
fn a_star_behind_a_slash_or_an_equals_sign_is_in_the_address_when_more_of_it_follows() {
    let link = |address: &str| t(address).link(address);
    assert_drawn_finished_and_on_its_way(&[
        (
            "See https://a.b/*.rs and https://a.b/*.md",
            vec![
                t("See "),
                link("https://a.b/*.rs"),
                t(" and "),
                link("https://a.b/*.md"),
            ],
        ),
        (
            "*See https://a.b/*.rs now*",
            vec![
                t("See ").italic(),
                link("https://a.b/*.rs").italic(),
                t(" now").italic(),
            ],
        ),
        (
            "**https://a.b/** now",
            vec![link("https://a.b/").bold(), t(" now")],
        ),
        (
            "https://a.b/s?q=*.rs and https://a.b/s?q=*.md",
            vec![
                link("https://a.b/s?q=*.rs"),
                t(" and "),
                link("https://a.b/s?q=*.md"),
            ],
        ),
        (
            "See https://a.b/s?q=*.rs now",
            vec![t("See "), link("https://a.b/s?q=*.rs"), t(" now")],
        ),
        (
            "*See https://a.b/s?q=*.rs now*",
            vec![
                t("See ").italic(),
                link("https://a.b/s?q=*.rs").italic(),
                t(" now").italic(),
            ],
        ),
        (
            "**https://a.b/s?q=** now",
            vec![link("https://a.b/s?q=").bold(), t(" now")],
        ),
    ]);
}

#[test]
fn an_en_dash_is_in_an_address_but_not_at_its_end() {
    let link = |address: &str| t(address).link(address);
    let league = "https://en.wikipedia.org/wiki/2010\u{2013}11_Premier_League";
    let condensate = "https://en.wikipedia.org/wiki/Bose\u{2013}Einstein_condensate";
    let read = format!("Read {condensate}.");
    assert_drawn_finished_and_on_its_way(&[
        (league, vec![link(league)]),
        (&read, vec![t("Read "), link(condensate), t(".")]),
        (
            "https://a.b/x\u{2013} and",
            vec![link("https://a.b/x"), t("\u{2013} and")],
        ),
        (
            "_https://a.b/_x_\u{2013} and",
            vec![link("https://a.b/_x").italic(), t("\u{2013} and")],
        ),
        (
            "https://a.b/x\u{2014}and",
            vec![link("https://a.b/x"), t("\u{2014}and")],
        ),
    ]);
}

#[test]
fn a_lone_mark_inside_closed_text_stays_while_it_is_written() {
    assert_drawn_finished_and_on_its_way(&[
        ("*one _two*", vec![t("one _two").italic()]),
        ("**one _two**", vec![t("one _two").bold()]),
    ]);
}

#[test]
fn an_address_is_a_link_in_a_note_and_below_a_formula_too() {
    let address = "https://a.b/_x_/y";
    let link = || t(address).link(address);
    let note = format!("- [ ] {address} and _b_");
    let (drawn, bytes_of_checkboxes) = parse_with_checkboxes(&note);
    let runs = vec![link(), t(" and "), t("b").italic()];
    let items = vec![ListItem {
        task: Some(false),
        blocks: vec![p(runs)],
    }];
    let list = Block::List {
        ordered: false,
        start: 1,
        items,
    };
    assert_eq!((drawn, bytes_of_checkboxes), (vec![list], vec![3]));
    for streaming in [false, true] {
        let drawn = parse(&format!("$$x_1$$\n\n{address}"), streaming);
        let want = vec![Block::Formula("$$x_1$$".into()), p(vec![link()])];
        assert_eq!(drawn, want, "{streaming}");
    }
}

#[test]
fn a_mark_left_open_above_a_list_is_drawn_the_same_while_it_is_written() {
    for text in ["*first\n- second", "**first\n- second"] {
        assert_eq!(parse(text, true), parse(text, false), "{text:?}");
    }
}

#[test]
fn a_mark_closed_behind_an_address_is_not_open_for_the_next_one() {
    let text = "__https://a.b/_x___ _and https://a.b/__init__";
    for streaming in [false, true] {
        let links = links_of(&parse(text, streaming));
        assert_eq!(links[1].1, "https://a.b/__init__", "{streaming}");
    }
}

#[test]
fn a_star_of_an_address_in_code_closes_nothing_while_it_is_written() {
    let text = "Use the ` key:\n- *See `https://a.b/*.rs` now";
    assert_eq!(parse(text, true), parse(text, false));
}

#[test]
fn an_address_beside_a_lone_backtick_is_never_cut_short_while_it_is_written() {
    for (before, address, after) in [
        ("Type \\` or `", "https://a.b/_next/x", "`"),
        ("Use the ` key:\n- `", "https://a.b/*x*/y", "`"),
    ] {
        let whole = format!("{before}{address}{after}");
        for at in before.len()..=whole.len() {
            let on_its_way = &whole[before.len()..at.min(before.len() + address.len())];
            for (text, link) in links_of(&parse(&whole[..at], true)) {
                assert_eq!(text, link);
                assert!(address.starts_with(&link), "{link}");
                let ends = ['*', '_', '.'];
                assert_eq!(
                    link.trim_end_matches(ends),
                    on_its_way.trim_end_matches(ends),
                    "{:?}",
                    &whole[..at]
                );
            }
        }
    }
}

#[test]
fn stars_and_tildes_in_an_address_change_nothing_behind_it() {
    for address in [
        "https://a.b/*x*/y",
        "https://a.b/~~x~~/y",
        "https://a.b/_x_/y",
    ] {
        for behind in ["foo*", "a*b", "x~~gone", "x~~", "*b", "_b", "**b*", "b_"] {
            let rest = |address: &str| {
                let drawn = parse(&format!("See {address} and {behind}"), true);
                let [Block::Paragraph(runs)] = &drawn[..] else {
                    panic!("{drawn:?}")
                };
                assert_eq!(runs[1], t(address).link(address), "{behind:?}");
                runs[2..].to_vec()
            };
            assert_eq!(rest(address), rest("https://a.b/y"), "{address} {behind:?}");
        }
    }
}

const AROUND_AN_ADDRESS: &[&str] = &[
    " ", " ", "_", "*", "**", "__", "~~", "`", "a ", "_b_ ", "**b** ", " c_", " d*", "\n", "\n\n",
    "- ", "> ", "(", ")", ".", ", ", "\u{2014}", "\u{3002}", "|", "&amp;", "\\", "ADDRESS",
    "ADDRESS", "ADDRESS ",
];

proptest! {
    #![proptest_config(ProptestConfig { cases: 3000, rng_seed: RngSeed::Fixed(12), failure_persistence: None, ..Default::default() })]

    #[test]
    fn marks_in_an_address_change_nothing_around_it(
        pieces in prop::collection::vec(prop::sample::select(AROUND_AN_ADDRESS), 1..16),
        path in prop::sample::select(&["_x_/y", "__init__.py", "a_b/(c_d)/y", "*x*/y", "~~x~~/y", "***x***/y", "x_(y)/y"][..]),
    ) {
        let plain = "https://a.b/y/y";
        let marked = format!("https://a.b/{path}");
        let text = pieces.concat();
        for streaming in [false, true] {
            let drawn = |address: &str| {
                let blocks = parse(&text.replace("ADDRESS", address), streaming);
                format!("{blocks:?}").replace(address, plain)
            };
            prop_assert_eq!(drawn(&marked), drawn(plain), "{:?} with {}, {}", text, marked, streaming);
        }
    }
}

#[test]
fn more_addresses_cost_only_their_own_share_of_searching() {
    let searched = |text: &str, streaming| {
        let count = || crate::derive::WORK.get().searched_for_address;
        let before = count();
        assert!(!links_of(&parse(text, streaming)).is_empty());
        count() - before
    };
    for (address, streaming) in [
        ("- https://a.b/pkg/__init__.py\n", true),
        ("- https://a.b/_next/x\n", true),
        ("https://a.b/pkg/__init__.py ", true),
        ("https://a.b/pkg/__init__.py ", false),
    ] {
        let [few, many] = [10, 100].map(|n| searched(&address.repeat(n), streaming));
        assert!(
            0 < few && many <= 11 * few,
            "{address:?}: {few}, then {many}"
        );
    }
}

#[test]
fn the_text_of_a_link_on_its_way_is_not_taken_for_its_address() {
    let whole = "[https://good.example](https://evil.example/x) now";
    let from = whole.find("](").unwrap() + 2;
    let end = whole.find(" now").unwrap();
    for at in from..end {
        assert_eq!(links_of(&parse(&whole[..at], true)), [], "{}", &whole[..at]);
    }
    let links = links_of(&parse(&whole[..end], true));
    assert_eq!(links[0].1, "https://evil.example/x");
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

const FORMULAS: &[&str] = &[
    "$$",
    "$$",
    "\\[",
    "\\]",
    "$$x$$",
    "\\[a_1\\]",
    "\n$$\na\n$$\n",
    "\n\n\\[b\n",
    "\\",
];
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
        pieces in prop::collection::vec(prop::sample::select([PIECES, FORMULAS].concat()), 1..60),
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

#[test]
fn a_text_that_would_show_nothing_stands_as_written() {
    let shows_nothing = [
        "![](https://a.b/1.png)\n![](https://a.b/2.png)",
        "![](https://a.b/1.png) ![](https://a.b/2.png)",
        "#",
        "# ![](https://a.b/1.png)",
        "- ![](https://a.b/1.png)\n-",
        "> [a]: https://a.b",
        "&nbsp;",
    ];
    for source in shows_nothing {
        assert_eq!(parse(source, false), vec![p(vec![t(source)])]);
        let places = Places::read(source);
        for at in 0..source.len() {
            let place = Place { text: 0, at };
            assert_eq!(places.byte(place), at, "{source:?}");
            assert_eq!(places.place(at), Some(place), "{source:?}");
        }
    }
    for source in ["---", "```\n```", "- [ ] ![](a.png)", "|a|\n|-|", "- a\n-"] {
        assert_ne!(parse(source, false), vec![p(vec![t(source)])]);
    }
    assert_eq!(parse(" \n\u{a0}\n", false), vec![]);
}

fn shown_texts(source: &str) -> Vec<String> {
    let (blocks, _) = parse_with_checkboxes(source);
    texts(&blocks).iter().map(|runs| runs.concat()).collect()
}

#[test]
fn a_line_break_in_a_file_is_a_space_and_only_a_hard_one_breaks_the_line() {
    let source = "a\nb  \nc\n\n- d\n  e\n\n```\nf\ng\n```";
    let shown = |blocks: &[Block]| texts(blocks).iter().map(|r| r.concat()).collect::<Vec<_>>();
    assert_eq!(shown(&parse_file(source).0), ["a b\nc", "d e", "f\ng\n"]);
    assert_eq!(shown_texts(source), ["a\nb\nc", "d\ne", "f\ng\n"]);
}

fn shown_of_file(source: &str) -> Vec<String> {
    let (blocks, _) = parse_file(source);
    let is_plain = |b: &Block| !matches!(b, Block::Rule | Block::Heading { .. });
    assert!(blocks.iter().all(is_plain), "{source:?}: {blocks:?}");
    texts(&blocks).iter().map(|runs| runs.concat()).collect()
}

#[test]
fn the_head_of_a_file_is_its_lines_as_written() {
    let table = [
        (
            "---\nname: x\ndescription: y\n---\ntext\nmore",
            &["name: x\ndescription: y", "text more"][..],
        ),
        ("---\nname: x\n---\n\n\ntext", &["name: x", "text"]),
        ("---  \nname: ü\n---\t\ntext", &["name: ü", "text"]),
        ("---\nname: x\n---", &["name: x"]),
        ("---\nname: x\n---\n \n", &["name: x"]),
        ("---\r\na: 1\r\nb: 2\r\n---\r\nc", &["a: 1\nb: 2", "c"]),
        (
            "---\na: 1\n\n  - b  \n# c\n...\n---\nd",
            &["a: 1\n\n  - b  \n# c\n...", "d"],
        ),
        (
            "---\na: *b* **c** `d` &amp; <e> \\* [f](g)\n---\nh",
            &["a: *b* **c** `d` &amp; <e> \\* [f](g)", "h"],
        ),
        (
            "---\na: https://x.y/*b*_c, *d\n---\n*e*",
            &["a: https://x.y/*b*_c, *d", "e"],
        ),
        ("---\na: |\n  ```\n---\n*b*", &["a: |\n  ```", "b"]),
        ("---\na: <!--\n---\n*b*", &["a: <!--", "b"]),
    ];
    for (source, shown) in table {
        assert_eq!(shown_of_file(source), shown, "{source:?}");
    }
}

#[test]
fn an_address_in_the_head_of_a_file_is_a_link() {
    let (blocks, _) = parse_file("---\nhome: https://x.y/a*b, *c*\n---\nd");
    let runs = format!("{:?}", blocks[0]);
    assert_eq!(runs.matches("link: Some(").count(), 1, "{runs}");
    assert!(runs.contains("link: Some(\"https://x.y/a*b\")"), "{runs}");
}

#[test]
fn only_checkboxes_below_the_head_of_a_file_are_ticked() {
    let source = "---\nname: ü\n- [ ] no\n---\n- [x] yes\n\nwords\n\n- [ ] too";
    let (blocks, bytes) = parse_file(source);
    let mut drawn = vec![];
    boxes_drawn(&blocks, &mut drawn);
    assert_eq!(drawn, [true, false]);
    let found: Vec<_> = bytes.iter().map(|at| &source[*at..]).collect();
    assert_eq!(found, ["x] yes\n\nwords\n\n- [ ] too", " ] too"]);
}

#[test]
fn dashes_that_make_no_head_are_shown_as_in_a_note() {
    let table = [
        "text\n\n---\nname: x\n---\nmore",
        "\n---\nname: x\n---\nmore",
        " ---\nname: x\n---\nmore",
        "----\nname: x\n---\nmore",
        "--- a\nname: x\n---\nmore",
        "---\nname: x\n\nmore",
        "---\nname: x\n ---\nmore",
        "---\nname: x\n----\nmore",
        "---\nname: x\n\n...\n\nmore",
        "---\n---\nmore\n---",
        "---\n\nname: x\n---\nmore",
        "---\n",
        "---",
        "",
    ];
    for source in table {
        assert_eq!(
            parse_file(source),
            parse_with_checkboxes(source),
            "{source:?}"
        );
    }
    let (blocks, _) = parse_file("---\na: b\n---\nc\n\n---\nd: e\n---\nf");
    let is_rule = |b: &&Block| matches!(b, Block::Rule);
    assert_eq!(blocks.iter().filter(is_rule).count(), 1, "{blocks:?}");
}

#[test]
fn a_reply_and_a_note_have_no_head() {
    let source = "---\nname: x\n---\n";
    let as_heading = [
        Block::Rule,
        Block::Heading {
            level: 2,
            inlines: vec![t("name: x")],
        },
    ];
    assert_eq!(parse(source, false), as_heading);
    assert_eq!(parse(source, true), as_heading);
    assert_eq!(parse_with_checkboxes(source).0, as_heading);
}

fn levels(blocks: &[Block]) -> usize {
    let of = |b: &Block| match b {
        Block::Quote(inner) => 1 + levels(inner),
        Block::List { items, .. } => {
            1 + (items.iter().map(|i| levels(&i.blocks)).max()).unwrap_or(0)
        }
        _ => 0,
    };
    blocks.iter().map(of).max().unwrap_or(0)
}

#[test]
fn whatever_nests_goes_only_so_deep_and_the_rest_stands_as_written() {
    for mark in ["> ", "- ", "1. ", "> - "] {
        let marks = |levels: usize| mark.repeat(levels / mark.matches(' ').count());
        for streaming in [false, true] {
            let deep = parse(&(marks(200) + "word"), streaming);
            assert_eq!(levels(&deep), 10, "{mark:?}");
            assert_eq!(text_of(&deep), marks(190) + "word");
            let all = parse(&(marks(10) + "word"), streaming);
            assert_eq!((levels(&all), &text_of(&all)[..]), (10, "word"));
        }
    }
}

#[test]
fn a_list_below_the_last_level_keeps_its_numbers_boxes_and_order() {
    let outer = "> ".repeat(10);
    let lines = [
        "before",
        "",
        "3. three",
        "4. four",
        "   - [x] done",
        "",
        "     ```",
        "     code",
        "     ```",
        "   -",
        "5. five",
        "",
        "after",
    ];
    let source: String = lines.iter().map(|l| format!("{outer}{l}\n")).collect();
    let shown = shown_texts(&source);
    let want = [
        "before",
        "3. three",
        "4. four",
        "- [x] done",
        "code\n",
        "- ",
        "5. five",
        "after",
    ];
    assert_eq!(shown, want);
    let places = Places::read(&source);
    for (text, shown) in shown.iter().enumerate() {
        let word = shown.split_inclusive(' ').next_back().unwrap();
        let at = shown.len() - word.len();
        let byte = places.byte(Place { text, at });
        assert!(
            source[byte..].starts_with(word.trim_end()),
            "{shown:?} at {byte}"
        );
    }
}

#[test]
fn a_place_in_rendered_text_is_found_in_its_source() {
    let table = [
        ("# One\n\n## Zwei *ü* x", 0, "One", "One\n\n## Zwei *ü* x"),
        ("# One\n\n## Zwei *ü* x", 1, "ü", "ü* x"),
        ("# a `b`\t \n", 0, "b", "b`\t \n"),
        ("a\nb\n===", 0, " b", "\nb\n==="),
        (
            "see [the **docs**](http://x.y) ok",
            0,
            "docs",
            "docs**](http://x.y) ok",
        ),
        ("see [the **docs**](http://x.y) ok", 0, " ok", " ok"),
        ("one\r\ntwo", 0, "\n", "\r\ntwo"),
        ("one  \ntwo", 0, "\n", "\ntwo"),
        ("one\\\ntwo", 0, "\n", "\ntwo"),
        ("a \\* b", 0, "*", "* b"),
        ("a &amp; b", 0, "&", "&amp; b"),
        ("a &amp; b", 0, " b", " b"),
        ("grün 🦀 `ß` 🦀.", 0, "ß", "ß` 🦀."),
        ("grün 🦀 `ß` 🦀.", 0, " 🦀.", " 🦀."),
        ("x `` a`b `` y", 0, "`b", "`b `` y"),
        ("> x `a\n> b` y", 0, " b", "\n> b` y"),
        ("> x `a\n> b` y", 0, "b", "b` y"),
        ("> `a\n>     > c`", 0, "> c", "> c`"),
        ("> `a\n     > c`", 0, "> c", "> c`"),
        ("> `a\n    > `", 0, "> ", "> `"),
        ("> `a\n    >    >\n x`", 0, "x", "x`"),
        ("> `a\n    >    >\n   > b`", 0, ">    >", ">    >\n   > b`"),
        ("> `a\n    >    >\n   > b`", 0, "> b", ">\n   > b`"),
        ("- > `a\n    >     >\n  > b`", 0, "> b", ">\n  > b`"),
        (">\t12.\t> `a\n> \t\t >     >\n b`", 0, ">  b", ">\n b`"),
        (">\t12.\t`a\n>         b`", 0, "  b", "  b`"),
        ("-  \u{c}\n  `a\n  b`", 0, "a", "a\n  b`"),
        ("1.  \u{b}\n   `a\n   b\n   c`\n\nd", 1, "d", "d"),
        ("-  \u{c}\n\t<b\n   x>", 0, "x", "x>"),
        ("> > `a\n> b`", 0, "b", "b`"),
        ("- > `a\n  >   b` c", 0, "  b", "  b` c"),
        ("> <b\n> id=c> d", 0, "id", "id=c> d"),
        ("```rust\nfn a() {}\nlet b;\n```\n", 0, "b;", "b;\n```\n"),
        ("```\r\na\r\nb\r\n```", 0, "b", "b\r\n```"),
        ("a\n\n  <b>\n", 1, " <", " <b>\n"),
        ("    a\n    b", 0, "b", "b"),
        ("- a\n  - [ ] b\n    - [x] c d\n- e", 2, "d", "d\n- e"),
        ("- a\n  - [ ] b\n    - [x] c d\n- e", 3, "e", "e"),
        ("> one\n> two\n>\n> - three", 0, "two", "two\n>\n> - three"),
        ("> one\n> two\n>\n> - three", 1, "ree", "ree"),
        ("|a|b|\n|-|-|\n|`x\\|y`|ü z|", 2, "|y", "|y`|ü z|"),
        ("|a|b|\n|-|-|\n|`x\\|y`|ü z|", 3, "z", "z|"),
        ("a\u{1b}[31mm\u{1b}[0m b", 0, "m", "m\u{1b}[0m b"),
        ("a\u{1b}[31mm\u{1b}[0m b", 0, "b", "b"),
        ("abc\u{1b}[2Dx", 0, "x", "x"),
        ("abc\u{1b}[2Dx", 0, "c", "c\u{1b}[2Dx"),
    ];
    for (source, text, part, from) in table {
        let shown = &shown_texts(source)[text];
        let at = shown.rfind(part).unwrap_or_else(|| panic!("{shown:?}"));
        let place = Place { text, at };
        let places = Places::read(source);
        let byte = places.byte(place);
        assert_eq!(&source[byte..], from, "{part:?} in {source:?}");
        assert_eq!(places.place(byte), Some(place), "{part:?} in {source:?}");
    }
}

#[test]
fn a_place_in_and_below_the_head_of_a_file_is_found_in_its_source() {
    let head = "---\nname: ü *x*\n\n- [ ] https://x.y/a*b*\n--- \n";
    let source = format!("{head}\n# One\nÖ *two*\nmore\n- [ ] `a\n  b`\n\n#");
    let page = Parsed::of(source.clone(), parse_file);
    let places = page.places();
    let blocks = parse_file(&source).0;
    let shown: Vec<_> = texts(&blocks).iter().map(|runs| runs.concat()).collect();
    let lines = "name: ü *x*\n\n- [ ] https://x.y/a*b*";
    assert_eq!(shown, [lines, "One", "Ö two more", "a b", ""]);
    let mut last = None;
    for (text, shown) in shown.iter().enumerate() {
        for (at, c) in shown.char_indices() {
            let place = Place { text, at };
            let byte = places.byte(place);
            assert!(is_written_at(c, &source, byte), "{c:?} at {byte}");
            assert!(last < Some(byte), "{c:?} at {byte}");
            assert_eq!(places.place(byte), Some(place));
            last = Some(byte);
        }
    }
    let table = [
        (0, "ü", "ü *x*"),
        (0, "x.y", "x.y/a*b*\n--- "),
        (1, "One", "One\nÖ"),
        (2, "two", "two*\nmore"),
        (3, "b", "b`\n\n#"),
    ];
    for (text, part, from) in table {
        let at = shown[text].find(part).unwrap();
        let byte = places.byte(Place { text, at });
        assert!(source[byte..].starts_with(from), "{part}: {byte}");
    }
    let end_of_head = places.byte(Place { text: 0, at: 99 });
    assert_eq!(&source[end_of_head..head.len()], "\n--- \n");
    let empty = places.byte(Place { text: 4, at: 0 });
    assert_eq!(empty, source.len());
    assert_eq!(places.place(0), Some(Place { text: 0, at: 0 }));
}

#[test]
fn a_place_beside_the_text_is_the_end_of_the_nearest_piece() {
    let table = [
        ("# One **two** \n\nx", 0, 99, "** \n\nx"),
        ("# One\n\nx y\n", 7, 0, "\n"),
        ("|a||\n|-|-|\n||b|", 1, 0, "|\n|-|-|\n||b|"),
        ("|a||\n|-|-|\n||b|", 2, 5, "|b|"),
        ("a\n\n```rust\n```", 1, 0, "\n```"),
        ("a\n\n#\n\nb", 1, 0, "\n\nb"),
        ("- a\n  #\n\n#\n", 1, 0, "\n"),
        ("|a|b|\n|-|-|\n|1|\n|2|3|", 3, 0, "\n|2|3|"),
        ("> a|b\n> -|-\n> 1\r\n> 2|3", 3, 0, "\r\n> 2|3"),
        ("# a &amp;\t \n", 0, 3, "\t \n"),
        ("*a\\\n\u{b}\n", 0, 3, "\n\u{b}\n"),
        ("---", 0, 0, "---"),
        ("", 3, 3, ""),
    ];
    for (source, text, at, from) in table {
        let byte = Places::read(source).byte(Place { text, at });
        assert_eq!(&source[byte..], from, "{text}, {at} in {source:?}");
    }
}

#[test]
fn a_byte_beside_the_text_is_the_nearest_place_and_its_own_line_is_nearer() {
    let source = "one\n\n## **Two**\n- [ ] é\n\n***\n";
    let table = [
        ("\n\n##", 0, 3),
        ("## ", 1, 0),
        ("**Two", 1, 0),
        ("**\n-", 1, 3),
        ("- [", 2, 0),
        ("] é", 2, 0),
        ("***", 2, 2),
    ];
    let places = Places::read(source);
    for (from, text, at) in table {
        let byte = source.find(from).unwrap();
        assert_eq!(places.place(byte), Some(Place { text, at }), "{from:?}");
    }
    assert_eq!(places.place(999), Some(Place { text: 2, at: 2 }));
    let second_byte_of_e = source.find('é').unwrap() + 1;
    let e = Place { text: 2, at: 0 };
    assert_eq!(places.place(second_byte_of_e), Some(e));
    assert_eq!(Places::read("---").place(1), None);
}

#[test]
fn each_checkbox_is_found_in_its_source() {
    let source = "- [ ] a [ ]\n  1. [x] ü\n\n     [x] no\n> * [X]   b\n> * c\n\n-   [ ] d";
    let (_, bytes) = parse_with_checkboxes(source);
    let found = bytes.iter().map(|at| &source[at - 1..]);
    let boxes = ["[ ] a", "[x] ü", "[X]   b", "[ ] d"];
    assert_eq!(found.clone().count(), boxes.len());
    for (from, written) in found.zip(boxes) {
        assert!(from.starts_with(written), "{from:?} for {written:?}");
    }
}

fn boxes_drawn(blocks: &[Block], out: &mut Vec<bool>) {
    for b in blocks {
        match b {
            Block::List { items, .. } => {
                for i in items {
                    out.extend(i.task);
                    boxes_drawn(&i.blocks, out);
                }
            }
            Block::Quote(inner) => boxes_drawn(inner, out),
            _ => {}
        }
    }
}

const ENTITIES: [(&str, &str); 4] = [
    ("&amp;", "&"),
    ("&uuml;", "ü"),
    ("&#x1F980;", "🦀"),
    ("&nvlt;", "<\u{20d2}"),
];

fn is_written_at(c: char, source: &str, byte: usize) -> bool {
    let here = source[byte..].chars().next();
    here == Some(c)
        || matches!(
            (c, here),
            ('\n' | ' ', Some('\n' | '\r')) | (' ', Some('\t'))
        )
        || ENTITIES.iter().any(|(written, shown)| {
            let mut found = source.match_indices(written);
            shown.contains(c) && found.any(|(at, _)| (at..at + written.len()).contains(&byte))
        })
}

fn written_pieces(more: &[&'static str]) -> impl Strategy<Value = String> + use<> {
    let entities = ENTITIES.map(|(written, _)| written);
    let new = [
        "\\*",
        "\\|",
        "\\\n",
        "  \n",
        "|",
        "ü",
        "    >",
        ">\t",
        "-\t",
        "12.  ",
        "\u{b}",
        "\u{c}",
        "https://x.y/",
    ];
    let all = [PIECES, &entities, &new, more].concat();
    prop::collection::vec(prop::sample::select(all), 1..40).prop_map(|p| p.concat())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, failure_persistence: None, ..Default::default() })]

    #[test]
    fn each_rendered_character_is_found_in_its_source_and_back(source in written_pieces(&[])) {
        let places = Places::read(&source);
        let mut last = None;
        for (text, shown) in shown_texts(&source).iter().enumerate() {
            for (at, c) in shown.char_indices() {
                let place = Place { text, at };
                let byte = places.byte(place);
                prop_assert!(is_written_at(c, &source, byte), "{:?} at {} in {:?}", c, byte, source);
                let of_a_tab = c == ' ' && source[byte..].starts_with('\t');
                prop_assert!(last < Some(byte) || of_a_tab, "{:?} in {:?}", place, source);
                last = Some(byte);
                if !of_a_tab {
                    prop_assert_eq!(places.place(byte), Some(place), "{:?}", source);
                }
            }
        }
    }

    #[test]
    fn each_drawn_checkbox_has_its_character_in_the_source(
        source in written_pieces(&["- [ ] ", "1. [x] ", "\n  - [X] ", "\n> * [ ] ", "[\t] "]),
    ) {
        let mut drawn = vec![];
        let (blocks, bytes) = parse_with_checkboxes(&source);
        boxes_drawn(&blocks, &mut drawn);
        let written = bytes.iter().map(|at| &source[*at..*at + 1]);
        let written: Vec<_> = written.map(|mark| mark.eq_ignore_ascii_case("x")).collect();
        prop_assert_eq!(drawn, written, "{:?}", source);
        let reply = parse(&source, false);
        if !format!("{reply:?}").contains("Formula(") {
            prop_assert_eq!(blocks, reply);
        }
    }

    #[test]
    fn any_place_and_any_byte_have_an_answer(
        source in written_pieces(&["\r", "\u{1b}[31m", "\u{1b}[2D", "\u{1b}[9C", "\u{1b}[1K", "\u{8}", "\u{1b}]0;", "\u{7}"]),
    ) {
        let places = Places::read(&source);
        let shown = shown_texts(&source);
        for text in 0..shown.len() + 2 {
            for at in 0..shown.get(text).map_or(0, String::len) + 2 {
                let byte = places.byte(Place { text, at });
                prop_assert!(source.is_char_boundary(byte), "{} of {:?}", byte, source);
            }
        }
        for byte in 0..source.len() + 2 {
            let place = places.place(byte);
            prop_assert_eq!(place.is_none(), shown.is_empty());
            if let Some(Place { text, at }) = place {
                prop_assert!(shown[text].is_char_boundary(at), "{} in {:?}", byte, source);
            }
        }
    }
}
