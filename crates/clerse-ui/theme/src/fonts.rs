use gpui::App;
use std::borrow::Cow;

pub const UI_FAMILY: &str = "Geist";
pub const MONO_FAMILY: &str = "Geist Mono";

pub(crate) const FONT_FILES: [&[u8]; 6] = [
    include_bytes!("../assets/fonts/Geist-Regular.ttf"),
    include_bytes!("../assets/fonts/Geist-Medium.ttf"),
    include_bytes!("../assets/fonts/Geist-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Geist-Bold.ttf"),
    include_bytes!("../assets/fonts/GeistMono-Regular.ttf"),
    include_bytes!("../assets/fonts/GeistMono-Medium.ttf"),
];

pub fn register(cx: &mut App) {
    let fonts = FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("clerse-theme: could not register fonts: {e}");
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, font, px};
    use std::path::{Path, PathBuf};

    const READ_NOT_DRAWN: [(&str, &str); 1] =
        [("src/derive/tested.rs", "line.strip_prefix(\"\\u{2139} \")")];

    fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let is_ours = !["tests", "fixtures", "gallery"].contains(&name.as_str())
                && !name.ends_with("_tests");
            if path.is_dir() && is_ours {
                sources(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") && is_ours {
                found.push(path);
            }
        }
    }

    fn written(line: &str) -> Vec<char> {
        let mut plain = String::new();
        let mut rest = line;
        while let Some((before, escape)) = rest.split_once("\\u{") {
            let (hex, after) = escape.split_once('}').unwrap();
            plain.push_str(before);
            plain.extend(u32::from_str_radix(hex, 16).ok().and_then(char::from_u32));
            rest = after;
        }
        plain.push_str(rest);
        let all: Vec<char> = plain.chars().collect();
        let is_quote = |at: Option<usize>| at.and_then(|at| all.get(at)) == Some(&'\'');
        (all.iter().enumerate())
            .filter(|(at, c)| {
                !c.is_ascii() && !(is_quote(at.checked_sub(1)) && is_quote(Some(at + 1)))
            })
            .map(|(_, c)| *c)
            .collect()
    }

    #[test]
    fn the_characters_a_line_writes_are_found() {
        assert_eq!(
            written(r#"(Done, "\u{2713} ok\u{b7}"),"#),
            ['\u{2713}', '\u{b7}']
        );
        assert_eq!(written("child(\"\u{2717}\")"), ['\u{2717}']);
        assert!(written(r"matches!(c, '\u{ad}' | '\u{2000}'..='\u{200f}')").is_empty());
    }

    #[gpui::test]
    fn our_fonts_have_every_character_the_app_writes(cx: &mut TestAppContext) {
        cx.use_text_system(gpui_platform::headless().text_system());
        let theme = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = vec![];
        sources(&theme.join("src"), &mut files);
        for app in ["src", "model/src"] {
            sources(&theme.parent().unwrap().join(app), &mut files);
        }
        assert!(files.len() > 100, "only {} files", files.len());
        let lacking = cx.update(|cx| {
            super::register(cx);
            let system = cx.text_system();
            let ours =
                [super::UI_FAMILY, super::MONO_FAMILY].map(|f| system.resolve_font(&font(f)));
            let has = |c| (ours.iter()).all(|f| system.advance(*f, px(16.), c).is_ok());
            assert!(has('\u{2026}') && !has('\u{4e2d}'));
            let mut lacking = vec![];
            for path in &files {
                let text = std::fs::read_to_string(path).unwrap();
                let code = text.split("mod tests {").next().unwrap();
                for (i, line) in code.lines().enumerate() {
                    let is_read =
                        |(file, said): &(&str, &str)| path.ends_with(file) && line.contains(said);
                    if line.trim_start().starts_with("//") || READ_NOT_DRAWN.iter().any(is_read) {
                        continue;
                    }
                    for c in written(line).into_iter().filter(|c| !has(*c)) {
                        let file = path.strip_prefix(theme.parent().unwrap()).unwrap();
                        lacking.push(format!("{}:{}: {c:?}", file.display(), i + 1));
                    }
                }
            }
            lacking
        });
        assert!(
            lacking.is_empty(),
            "not in our fonts:\n{}",
            lacking.join("\n")
        );
    }

    #[test]
    fn font_bytes_are_truetype() {
        for (i, f) in super::FONT_FILES.iter().enumerate() {
            assert!(f.len() > 10_000, "font {i} too small");
            let magic = &f[..4];
            assert!(
                magic == [0, 1, 0, 0] || magic == b"OTTO" || magic == b"true",
                "font {i} bad magic {magic:?}"
            );
        }
    }
}
