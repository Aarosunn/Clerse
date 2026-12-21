//! Bundled Geist and Geist Mono (SIL OFL 1.1, see `assets/fonts/`).

use gpui::App;
use std::borrow::Cow;

/// Family name for interface text.
pub const UI_FAMILY: &str = "Geist";
/// Family name for paths, times, commands and code.
pub const MONO_FAMILY: &str = "Geist Mono";

pub(crate) const FONT_FILES: [&[u8]; 6] = [
    include_bytes!("../assets/fonts/Geist-Regular.ttf"),
    include_bytes!("../assets/fonts/Geist-Medium.ttf"),
    include_bytes!("../assets/fonts/Geist-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Geist-Bold.ttf"),
    include_bytes!("../assets/fonts/GeistMono-Regular.ttf"),
    include_bytes!("../assets/fonts/GeistMono-Medium.ttf"),
];

/// Hand the font bytes to gpui's text system. Failure is not fatal: text falls back to a system font.
pub fn register(cx: &mut App) {
    let fonts = FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("clerse-theme: could not register fonts: {e}");
    }
}

#[cfg(test)]
mod tests {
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
