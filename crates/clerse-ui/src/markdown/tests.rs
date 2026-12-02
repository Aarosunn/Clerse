use super::*;

fn p(inl: Vec<Inline>) -> Block {
    Block::Paragraph(inl)
}
fn t(s: &str) -> Inline {
    Inline::plain(s)
}
/// All visible text of a block list, in order.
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
fn excerpt_is_inline_only_and_cut() {
    let e = excerpt(
        "# Title\n\nSome **bold** and `code`.\n\n- one\n- two\n\n```\nskip\n```",
        100,
    );
    let text: String = e.iter().map(|i| i.text.as_str()).collect();
    assert_eq!(text, "Title Some bold and code. one two");
    assert!(e.iter().any(|i| i.bold && i.text == "bold"));
    assert!(e.iter().any(|i| i.code && i.text == "code"));
    let cut = excerpt("a **very long bold run of words here**", 12);
    let text: String = cut.iter().map(|i| i.text.as_str()).collect();
    assert!(text.ends_with('…') && text.chars().count() <= 12, "{text}");
    assert!(excerpt("", 10).is_empty());
}

#[test]
fn estimate_lines_counts_structure() {
    let plain = parse(&"word ".repeat(30), false); // 149 chars at 70 per line
    assert_eq!(estimate_lines(&plain, 70), 3.);
    let rich = parse(
        "# Head\n\ntext\n\n- a\n- b\n- c\n\n```\n1\n2\n3\n```",
        false,
    );
    let one_line_each = 1. + 1. + 3. + 3.; // heading, paragraph, 3 items, 3 code lines
    assert!(
        estimate_lines(&rich, 70) > one_line_each,
        "blocks add gaps and padding"
    );
    // A long code line does not wrap; a long paragraph does.
    let code = parse(&format!("```\n{}\n```", "x".repeat(500)), false);
    assert!(estimate_lines(&code, 70) < 4.);
    assert_eq!(text_len(&parse("**ab** cd\n\n- e", false)), "ab cd e".len());
}

#[test]
fn paragraph_and_breaks() {
    assert_eq!(
        parse(
            "one
two", false
        ),
        vec![p(vec![t("one two")])]
    );
    assert_eq!(
        parse(
            "one  
two",
            false
        ),
        vec![p(vec![t("one\ntwo")])]
    );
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
    // Markers inside a fence stay literal.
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
    // Streaming cut right after a multi-byte char must not split it.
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
    // A code span hides markers inside it.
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
    // Markers after a closed fence still get their closers; inside a fence they do not.
    assert_eq!(
        close_open("```\n\n**a\n```\nb **c"),
        "```\n\n**a\n```\nb **c**"
    );
    assert_eq!(close_open("```\n**a"), "```\n**a\n```");
    // Only the last paragraph is touched.
    assert_eq!(close_open("**a\n\nb"), "**a\n\nb");
}

/// Deterministic pseudo-random generator, enough for a fuzz loop without a dependency.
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
            // Without a fence info string or setext/indent subtleties eating text, every
            // letter of the input is somewhere in the output, in order.
            if s.contains("```") || s.contains("~~~") {
                continue;
            }
            let want: String = s.chars().filter(|c| c.is_alphabetic()).collect();
            let got: String = text_of(&bs).chars().filter(|c| c.is_alphabetic()).collect();
            assert_eq!(got, want, "streaming={streaming} input={s:?}");
        }
    }
}
