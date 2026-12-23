use super::*;

#[test]
fn colours_match_handoff_table() {
    let table: [(&str, u32, u32); 20] = [
        ("FRAME", FRAME, 0x2F221E),
        // rgba(47, 34, 30, .5): alpha .5 * 255 = 127.5 -> 0x80
        ("FRAME_A", FRAME_A, 0x2F221E80),
        ("CANVAS", CANVAS, 0x161211),
        ("CANVAS_DOT", CANVAS_DOT, 0x24201F),
        ("WINDOW", WINDOW, 0x221E1D),
        ("WINDOW_RAISED", WINDOW_RAISED, 0x2C2725),
        // alpha .042 * 255 = 10.7 -> 0x0B
        ("SECTION_FILL_A", SECTION_FILL_A, 0xA880740B),
        ("MENU_APP", MENU_APP, 0x151110),
        ("MENU_CARD", MENU_CARD, 0x1D1918),
        ("TEXT", TEXT, 0xF0EAE1),
        ("TEXT_SECONDARY", TEXT_SECONDARY, 0xACA69F),
        ("TEXT_HINT", TEXT_HINT, 0x7B7570),
        ("TEXT_FAINT", TEXT_FAINT, 0x5A5450),
        ("ACCENT", ACCENT, 0x8A4A3B),
        ("ACCENT_OUTLINE", ACCENT_OUTLINE, 0xB0614C),
        ("ACCENT_TEXT", ACCENT_TEXT, 0xE0A08C),
        ("SUCCESS", SUCCESS, 0x8DB592),
        ("DANGER", DANGER, 0xDA8A7E),
        ("LINE_BRANCH", LINE_BRANCH, 0x8C4A3E),
        ("WINDOW_HAIRLINE", WINDOW_HAIRLINE, 0x3B3634),
    ];
    for (name, got, want) in table {
        assert_eq!(got, want, "{name}");
    }
}

/// Window geometry as the artifact draws it (`.ctab` 50 px, `.cwin-body` radius 12 and a
/// 2 px border, world px; measured in Chromium 2026-12-11).
#[test]
fn window_metrics_match_the_artifact() {
    assert_eq!(TAB_SELECTED, 50.);
    assert_eq!(WINDOW_RADIUS, 12.);
    assert_eq!(WINDOW_BORDER, 2.);
}

/// The see-through frame over the canvas lands on the artifact's measured pixel #231A17
/// (probe 2026-12-11, `P1/shots/artifact-http-canvas.png`), within 1 per channel.
#[test]
fn frame_over_canvas_matches_artifact_pixel() {
    let a = (FRAME_A & 0xFF) as f32 / 255.;
    let ch = |c: u32, sh: u32| ((c >> sh) & 0xFF) as f32;
    let over = |sh: u32| ch(FRAME_A >> 8, sh) * a + ch(CANVAS, sh) * (1. - a);
    for (sh, want) in [(16, 0x23), (8, 0x1A), (0, 0x17)] {
        let got = over(sh);
        assert!(
            (got - want as f32).abs() <= 1.,
            "channel {sh}: {got} vs {want}"
        );
    }
}

/// `line` without a trailing `//` comment (one inside a string literal is kept).
fn code_of(line: &str) -> &str {
    let b = line.as_bytes();
    let (mut in_str, mut i) = (false, 0);
    while i < b.len() {
        match b[i] {
            b'\\' if in_str => i += 1,
            b'"' => in_str = !in_str,
            b'/' if !in_str && b.get(i + 1) == Some(&b'/') => return &line[..i],
            _ => {}
        }
        i += 1;
    }
    line
}

/// A colour written out in `line`'s code (a trailing `//` comment is skipped): a `0x` / `0X`
/// run of 6 or 8 hex digits (`_` separators allowed), a `"#RRGGBB"` or `"#RGB"` string, an
/// `rgb(` / `rgba(` / `hsla(` call on literal numbers, or gpui's `white()` / `black()`.
fn colour_literal(line: &str) -> bool {
    let line = code_of(line);
    let b = line.as_bytes();
    let word_start = |i: usize| i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
    let hex = (0..b.len().saturating_sub(1)).any(|i| {
        let digits = (b[i + 2..].iter())
            .take_while(|c| c.is_ascii_hexdigit() || **c == b'_')
            .filter(|c| c.is_ascii_hexdigit())
            .count();
        b[i] == b'0' && matches!(b[i + 1], b'x' | b'X') && word_start(i) && matches!(digits, 6 | 8)
    });
    let hash = (0..b.len()).any(|i| {
        let six = b.len() >= i + 7 && b[i + 1..i + 7].iter().all(u8::is_ascii_hexdigit);
        let three = i > 0
            && b[i - 1] == b'"'
            && b.get(i + 4) == Some(&b'"')
            && b[i + 1..i + 4].iter().all(u8::is_ascii_hexdigit);
        b[i] == b'#' && (six || three)
    });
    let named = ["white()", "black()"]
        .iter()
        .any(|f| line.match_indices(f).any(|(i, _)| word_start(i)));
    let call = ["rgb(", "rgba(", "hsla("].iter().any(|f| {
        line.match_indices(f).any(|(i, _)| {
            word_start(i)
                && line[i + f.len()..]
                    .trim_start()
                    .starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == '-')
        })
    });
    hex || hash || call || named
}

#[test]
fn the_colour_scanner_catches_each_pattern() {
    for bad in [
        "let c = rgb(0xAABBCC);",
        "let c = 0XAABBCC;",
        "let c = color_a(0xFFFF_FFC0);",
        "let c = rgba(0xAABBCC11);",
        "let c = hsla(0., 0., 0., 1.);",
        "let c = rgb(16777215);",
        r##"let c = "#8A4A3B";"##,
        r##"let c = "#fff";"##,
        "let c = gpui::white();",
        "let c = black();",
        "let c = rgb(0xAABBCC); // a note",
    ] {
        assert!(colour_literal(bad), "{bad}");
    }
    for fine in [
        "let n = 0x1F;",
        "let c = rgb(tokens::APP);",
        "let c = hsla(h, s, l, a);",
        "#[derive(Debug)]",
        "let id = word0x123456;",
        "let c = rgb(tokens::APP); // was 0xAABBCC",
        "let c = tokens::INK; // #8A4A3B, black()",
        r##"let url = "http://x"; // "#fff""##,
        "let off = off_white();",
        "let n = 3; // #123 is fine",
    ] {
        assert!(!colour_literal(fine), "{fine}");
    }
}

/// Every colour is a token: no colour literal ([`colour_literal`]) in any other file of this
/// crate or of the app (`clerse-ui/src`, where `hsla(` is refused on variables too).
#[test]
fn no_colour_literals_outside_tokens() {
    // What only reads like a colour: the end of its file's path, and the code.
    const NO_COLOURS: [(&str, &str); 2] = [
        ("src/chat/stream.rs", ".wrapping_mul(0x"), // a hash's multipliers
        (
            "src/chat/window/tests.rs",
            "CodeRun::new(text.clone(), 0xffffff)",
        ),
    ];
    let theme = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let app = theme.parent().unwrap().join("src");
    // The table and this file, which checks it.
    let tokens = ["src/tokens.rs", "src/tokens/tests.rs"].map(|f| theme.join(f));
    let mut dirs = vec![theme.join("src"), app.clone()];
    let mut bad = vec![];
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") && !tokens.contains(&path) {
                let text = std::fs::read_to_string(&path).unwrap();
                let in_app = path.starts_with(&app);
                let known = |line: &str| {
                    (NO_COLOURS.iter()).any(|(f, code)| path.ends_with(f) && line.contains(code))
                };
                for (i, line) in text.lines().enumerate() {
                    if !line.trim_start().starts_with("//")
                        && !known(line)
                        && (colour_literal(line) || in_app && line.contains("hsla("))
                    {
                        bad.push(format!("{}:{}: {}", path.display(), i + 1, line.trim()));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "colour literals:\n{}", bad.join("\n"));
}

/// The window mode pill's looks (artifact `.mode-pill`; pinned here so the pill's own tests
/// can name tokens instead of colour literals).
#[test]
fn mode_pill_colours_match_the_artifact() {
    let table = [
        ("MODE_PILL_BG", MODE_PILL_BG, 0x292423),
        ("MODE_PILL_TEXT", MODE_PILL_TEXT, 0xACA69F),
        ("MODE_PILL_HOVER", MODE_PILL_HOVER, 0x322D2B),
        ("BRICK", BRICK, 0xB4473A),
        ("CREAM", CREAM, 0xF1E3C8),
        ("MODE_PILL_OFF_HOVER", MODE_PILL_OFF_HOVER, 0xC6523F),
    ];
    for (name, got, want) in table {
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn u_is_rems_of_16() {
    assert_eq!(u(16.0), rems(1.0));
    assert_eq!(u(8.0), rems(0.5));
}
