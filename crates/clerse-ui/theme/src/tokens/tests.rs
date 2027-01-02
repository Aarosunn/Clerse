use super::*;
use crate::components::AgentLook;

#[test]
fn colours_match_handoff_table() {
    let table: [(&str, u32, u32); 19] = [
        ("FRAME", FRAME, 0x2F221E),
        ("FRAME_A", FRAME_A, 0x2F221E80),
        ("CANVAS", CANVAS, 0x161211),
        ("CANVAS_DOT", CANVAS_DOT, 0x24201F),
        ("WINDOW", WINDOW, 0x221E1D),
        ("WINDOW_RAISED", WINDOW_RAISED, 0x2C2725),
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
        ("WINDOW_HAIRLINE", WINDOW_HAIRLINE, 0x3B3634),
    ];
    for (name, got, want) in table {
        assert_eq!(got, want, "{name}");
    }
}

fn over_canvas(clear: u32) -> u32 {
    let part = |c: u32, shift: u32| ((c >> shift) & 0xFF) as f32;
    let a = part(clear, 0) / 255.;
    let mixed = |shift: u32| part(clear >> 8, shift) * a + part(CANVAS, shift) * (1. - a);
    let channels = [16, 8, 0].map(|shift| (mixed(shift).round() as u32) << shift);
    channels.into_iter().sum()
}

#[test]
fn codex_and_antigravity_have_the_settled_colours() {
    let table = [
        (
            (CODEX_COLOURS, AgentLook::Codex),
            [0x5350B4, 0xF0F1FA],
            [0xF2F2F2, 0x161211, 0xFFFFFF],
            [0x181418, 0x2E2B52],
            [0x1F1F23, 0x36363B, 0x292A2E],
        ),
        (
            (ANTIGRAVITY_COLOURS, AgentLook::Antigravity),
            [0x3B78D8, 0xEDF2FA],
            [0x3B78D8, 0xEDF2FA, 0x4784E6],
            [0x171619, 0x253B61],
            [0x1E2023, 0x34373B, 0x282A2E],
        ),
    ];
    for ((own, agent), bar, send, area, greys) in table {
        assert_eq!([own.bar, own.title], bar, "{agent:?}: the bar");
        let button = [own.send, own.send_ink, own.send_hover];
        assert_eq!(button, send, "{agent:?}: the Send button");
        let section = [over_canvas(own.section_a), own.section_line];
        assert_eq!(section, area, "{agent:?}: the area");
        let window = [CHAT_WINDOW, BRANCH_WINDOW].map(|of| agent.grey(of));
        assert_eq!(window, [greys[0]; 2], "{agent:?}: the window");
        let line = [CHAT_LINE, CLAY_HAIRLINE].map(|of| agent.grey(of));
        assert_eq!(line, [greys[1]; 2], "{agent:?}: its line, picked or not");
        let card = agent.grey(PERM_CARD_LINE);
        assert_eq!(card, greys[1], "{agent:?}: the line of a card");
        let boxes = [CHAT_BOX, PILL_FOCUS, BUBBLE_FILL].map(|of| agent.grey(of));
        assert_eq!(boxes, [greys[2]; 3], "{agent:?}: the box and a message");
        assert_eq!([own.key, own.key_ink], bar, "{agent:?}: the key cap");
    }
}

#[test]
fn a_claude_chat_keeps_its_colours() {
    let own = CLAUDE_COLOURS;
    let bar_and_button = [own.bar, own.title, own.send, own.send_ink, own.send_hover];
    assert_eq!(bar_and_button, [BRICK, CREAM, BRICK, CREAM, SEND_HOVER]);
    assert_eq!([own.key, own.key_ink], [ACCENT, MODE_INSERT_TEXT]);
    let section = [own.section_a, own.section_line];
    assert_eq!(section, [SECTION_BOX_A, SECTION_LINE]);
    let greys = [
        (CHAT_WINDOW, 0x221E1D),
        (BRANCH_WINDOW, 0x221D1C),
        (CHAT_LINE, 0x3B3634),
        (CLAY_HAIRLINE, 0x2F2824),
        (CHAT_BOX, 0x2D2826),
        (PILL_FOCUS, 0x302B29),
        (BUBBLE_FILL, 0x2E2927),
        (CHAT_PILL_HOVER, MODE_PILL_HOVER),
        (RAISED_CARD, 0x2A2523),
        (RAISED_CARD_OPEN, 0x2C2725),
        (MENU_LINE, 0x35302E),
        (CTX_PANEL_BG, 0x272221),
        (CTX_PANEL_BORDER, 0x35302E),
        (CTX_TRACK, 0x221E1D),
        (CTX_HATCH, 0x4A4542),
        (CTX_SWATCH_BORDER, 0x45423F),
        (CHAT_RULE, 0x24201F),
        (TOOL_SPIN_TRACK, 0x4C4643),
        (PLAN_RING_TRACK, 0x403A38),
        (FIGURE_PANEL, 0x1D1918),
        (FIGURE_CELL_LINE, 0x514B48),
        (FIGURE_MARKED, 0x453833),
        (FIGURE_LINE_HOVER, 0x5C5652),
        (LEFT_POPUP_LINE, 0x3B3634),
        (LEFT_POPUP_LINE_FOCUS, 0x5C5652),
        (LEFT_POPUP_X_HOVER, 0x2E2927),
        (VIEWS_DOT_IDLE, 0x5A5450),
        (TOOLS_ROW_HOVER, 0x292423),
        (TOOLS_ROW_PICKED, 0x2E2927),
        (SIDE_ROW_HOVER, 0x2B2A29),
        (SIDE_ROW_ON, 0x1C1A19),
        (BTW_INPUT, 0x2C2725),
        (BTW_INPUT_FOCUS, 0x302B29),
        (HISTORY_ROW_HOVER, 0x2E2927),
        (HISTORY_ROW_OPEN, 0x1D1918),
        (HISTORY_ACTION_HOVER, 0x373230),
        (RADIAL_BADGE, 0x3A3533),
        (FAN_BUTTON_FILL, 0x2C2725),
        (FAN_BUTTON_LINE, 0x3B3634),
        (FAN_BUTTON_HOVER, 0x373230),
        (FAN_BUTTON_ON, 0x3C3735),
        (FAN_BUTTON_ON_LINE, 0x5C5652),
        (PERM_CARD_BG, 0x272221),
        (PERM_CARD_LINE, 0x5A3A32),
        (PERM_CARET, 0xE0A08C),
        (PERM_LAST_SECONDS, 0xE07A5F),
        (WAIT_KBD, 0x45403D),
        (PERM_DIFF_BG, 0x1C1817),
        (PERM_DIFF_GAP, 0x201C1B),
        (CHECKBOX_BORDER, 0x4D4744),
        (FORMULA_UNREAD, 0x393532),
        (QUOTE_LINE, 0x5A5450),
        (CHAT_RAISED, 0x2C2725),
        (CHAT_CONTROL, 0x35302E),
        (STACK_TAB_FILL, 0x262422),
        (STACK_TAB_HOVER_FILL, 0x2F2C2A),
        (STACK_X_HOVER_BG, 0x45403D),
        (SHELL_SURFACE, 0x121110),
    ];
    for (grey, was) in greys {
        assert_eq!(AgentLook::Claude.grey(grey), was);
        assert_eq!(AgentLook::Other.grey(grey), was);
    }
}

#[test]
fn window_metrics_match_the_artifact() {
    assert_eq!(TAB_SELECTED, 50.);
    assert_eq!(WINDOW_RADIUS, 12.);
    assert_eq!(WINDOW_BORDER, 2.);
}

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

#[test]
fn no_colour_literals_outside_tokens() {
    const NO_COLOURS: [(&str, &str); 2] = [
        ("src/chat/stream.rs", ".wrapping_mul(0x"),
        (
            "src/chat/window/tests.rs",
            "CodeRun::new(text.clone(), 0xffffff)",
        ),
    ];
    let theme = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let app = ["src", "model/src"].map(|dir| theme.parent().unwrap().join(dir));
    let tokens = ["src/tokens.rs", "src/tokens/tests.rs"].map(|f| theme.join(f));
    let mut dirs = vec![theme.join("src")];
    dirs.extend(app.clone());
    let mut bad = vec![];
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") && !tokens.contains(&path) {
                let text = std::fs::read_to_string(&path).unwrap();
                let in_app = app.iter().any(|dir| path.starts_with(dir));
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

#[test]
fn a_terminal_has_the_colours_of_the_drawing_and_takes_the_others_as_asked() {
    let css = include_str!("../../../../../docs/artifact/versions/v3/term.css");
    let drawn = [
        (TERMINAL_BG, "background: #"),
        (
            TERMINAL_TEXT,
            "overflow: hidden; pointer-events: auto; background: #121110; color: #",
        ),
        (TERMINAL_COLOURS[1], ".t-r { color: #"),
        (TERMINAL_COLOURS[2], ".t-g { color: #"),
        (TERMINAL_COLOURS[3], ".t-y { color: #"),
        (TERMINAL_COLOURS[4], ".t-b { color: #"),
        (TERMINAL_COLOURS[5], ".t-m { color: #"),
        (TERMINAL_COLOURS[8], ".t-d { color: #"),
        (TERMINAL_COLOURS[15], ".t-w { color: #"),
        (TERMINAL_DIM, "border: 1px solid #"),
    ];
    for (colour, before) in drawn {
        assert!(css.contains(&format!("{before}{colour:06X}")), "{before}");
    }
    let asked = [
        (3, TERMINAL_COLOURS[3]),
        (16, 0x000000),
        (21, 0x0000FF),
        (67, 0x5F87AF),
        (196, 0xFF0000),
        (231, 0xFFFFFF),
        (232, 0x080808),
        (255, 0xEEEEEE),
    ];
    for (n, colour) in asked {
        assert_eq!(terminal_colour(n), colour, "colour {n}");
    }
}
