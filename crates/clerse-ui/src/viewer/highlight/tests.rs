use super::*;
use Tok::*;

fn rs(line: &str) -> Vec<(Tok, &str)> {
    highlight(line, CodeLang::Rust)
}

#[test]
fn rust_keywords_types_macros_numbers_strings_and_comments_get_their_own_colour() {
    assert_eq!(
        rs("pub fn run(n: u32) -> Result<()> { // go"),
        [
            (Keyword, "pub"),
            (Plain, " "),
            (Keyword, "fn"),
            (Plain, " run(n: u32) -> "),
            (Type, "Result"),
            (Plain, "<()> { "),
            (Comment, "// go"),
        ]
    );
    assert_eq!(
        rs(r#"println!("a \" b", 42);"#),
        [
            (Macro, "println!"),
            (Plain, "("),
            (Str, r#""a \" b""#),
            (Plain, ", "),
            (Number, "42"),
            (Plain, ");"),
        ]
    );
    assert_eq!(
        rs("#[derive(Debug)] struct A;"),
        [
            (Attr, "#[derive(Debug)]"),
            (Plain, " "),
            (Keyword, "struct"),
            (Plain, " "),
            (Type, "A"),
            (Plain, ";"),
        ]
    );
}

#[test]
fn a_run_is_never_cut_inside_a_word_and_an_open_string_stays_plain() {
    // `fn` inside an identifier is not a keyword; a number glued to letters is not a number.
    assert_eq!(rs("define 1abc"), [(Plain, "define 1abc")]);
    assert_eq!(
        rs(r#"let s = "open"#),
        [(Keyword, "let"), (Plain, r#" s = "open"#)]
    );
    // The runs always add up to the line, multi-byte text included.
    let line = "let é = \"ü\"; // ß";
    assert_eq!(rs(line).iter().map(|r| r.1).collect::<String>(), line);
}

#[test]
fn markdown_headings_are_one_run_and_code_spans_are_strings() {
    assert_eq!(
        highlight("## A title", CodeLang::Markdown),
        [(Heading, "## A title")]
    );
    assert_eq!(
        highlight("use `cargo test` now", CodeLang::Markdown),
        [(Plain, "use "), (Str, "`cargo test`"), (Plain, " now")]
    );
    assert_eq!(
        highlight("#nospace", CodeLang::Markdown),
        [(Plain, "#nospace")]
    );
    assert_eq!(
        highlight("####### seven", CodeLang::Markdown),
        [(Plain, "####### seven")]
    );
}

#[test]
fn other_files_are_one_plain_run() {
    assert_eq!(highlight("fn x", CodeLang::Plain), [(Plain, "fn x")]);
    assert_eq!(highlight("", CodeLang::Rust), []);
}

#[test]
fn output_marks_the_command_line_and_passing_results() {
    assert_eq!(output("$ cargo test"), [(Prompt, "$ cargo test")]);
    assert_eq!(
        output("test a::b ... ok"),
        [(Plain, "test a::b ... "), (Ok, "ok")]
    );
    assert_eq!(
        output("test result: ok. 3 passed"),
        [(Plain, "test result: "), (Ok, "ok."), (Plain, " 3 passed")]
    );
    assert_eq!(output("boom"), [(Plain, "boom")]);
    assert_eq!(output(""), [(Plain, "")]);
}

#[test]
fn output_marks_its_first_tick_and_its_first_error() {
    assert_eq!(
        shell_output(" \u{2713} a \u{2713}"),
        [
            (Tok::Plain, " "),
            (Tok::Ok, "\u{2713}"),
            (Tok::Plain, " a \u{2713}")
        ]
    );
    assert_eq!(
        shell_output("x error ~~~~ error"),
        [
            (Tok::Plain, "x "),
            (Tok::Bad, "error"),
            (Tok::Plain, " ~~~~ error")
        ]
    );
    assert_eq!(
        shell_output("  ~~~~"),
        [(Tok::Plain, "  "), (Tok::Bad, "~~~~")]
    );
    assert_eq!(shell_output(""), [(Tok::Plain, "")]);
}
