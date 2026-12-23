//! canvas-1 with another card where its changes window is, or its chat elsewhere.

use super::*;

/// Dev fixture: the Changes window of canvas-1 as one edit's unified diff.
pub(super) fn canvas_diff(banner: Option<&str>) -> Scene {
    let mut scene = canvas_1();
    for w in scene.windows.iter_mut().filter(|w| w.kind == WinKind::Diff) {
        w.body = Body::Unified {
            path: "crates/clerse-daemon/src/settings.rs".into(),
            rows: crate::derive::unified(
                "pub struct PermissionSettings {\n    pub enabled: bool,\n}",
                "pub struct PermissionSettings {\n    pub enabled: bool,\n    /// Seconds before denying.\n    pub timeout: u64,\n}",
            )
            .into(),
            banner: banner.map(|text| DiffBanner {
                text: text.into(),
                failed: true,
            }),
            new_file: false,
            hunks: 1,
        };
    }
    scene
}

/// Dev fixture: an image View (a PNG from `docs/artifact/`) where the changes window is.
pub(super) fn canvas_image() -> Scene {
    let mut scene = canvas_1();
    for w in scene.windows.iter_mut().filter(|w| w.kind == WinKind::Diff) {
        w.title = "View".into();
        w.meta = Some("1".into());
        w.kind = WinKind::File;
        w.status = TabStatus::None;
        w.rect.h = 300.;
        w.body = Body::Image {
            name: "ref-t3code.png".into(),
            media_type: "image/png".into(),
            bytes: include_bytes!("../../../../docs/artifact/preview/ref-t3code.png")
                .as_slice()
                .into(),
        };
    }
    scene
}

/// Dev fixture: `canvas-1`'s changes window as a new file's diff, with a Rust file card and an empty
/// image card beside it (every card 480 px wide, the narrowest that is still side by side).
pub(super) fn canvas_cards() -> Scene {
    let mut scene = canvas_diff(None);
    let Some(first) = scene.windows.iter().position(|w| w.kind == WinKind::Diff) else {
        return scene;
    };
    let diff = scene.windows[first].clone();
    let next = scene.windows.iter().map(|w| w.id).max().unwrap_or(0) + 1;
    let rust = "//! Deadlines per tool.\n\nuse std::time::Duration;\n\n#[derive(Debug, Clone)]\npub struct PermissionSettings {\n    pub enabled: bool,\n    /// Seconds before denying.\n    pub timeout: u64,\n}\n\nimpl PermissionSettings {\n    pub fn deadline(&self, tool: &str) -> Duration {\n        let secs = if tool == \"Bash\" { 120 } else { self.timeout };\n        Duration::from_secs(secs.clamp(10, 120))\n    }\n}\n";
    let mut file = Win {
        id: next,
        title: "settings.rs".into(),
        kind: WinKind::File,
        picked: false,
        body: Body::Code {
            lines: rust.lines().map(Into::into).collect(),
            lang: crate::canvas::scene::CodeLang::Rust,
            first: 1,
            footer: None,
        },
        ..diff.clone()
    };
    let mut empty = Win {
        id: next + 1,
        title: "image".into(),
        kind: WinKind::File,
        picked: false,
        body: Body::Blank {
            want: crate::canvas::scene::Want::Image,
        },
        ..diff.clone()
    };
    if let Body::Unified {
        new_file, hunks, ..
    } = &mut scene.windows[first].body
    {
        (*new_file, *hunks) = (true, 2);
    }
    // Only the cards, loose and side by side (480 px wide: the narrowest a diff is still side by side).
    let mut diff = scene.windows.swap_remove(first);
    scene.windows.clear();
    scene.links.clear();
    for (i, w) in [&mut diff, &mut file, &mut empty].into_iter().enumerate() {
        w.section = None;
        w.meta = None;
        w.rect.w = 480.;
        w.rect.h = 380.;
        w.rect.x = 100. + i as f32 * 500.;
        w.rect.y = 120.;
    }
    scene.selected = Some(diff.id);
    scene.windows.extend([diff, file, empty]);
    scene
}

/// Dev fixture: a note View (text, the caret in it: main.rs focuses it) where the changes window is.
pub(super) fn canvas_note() -> Scene {
    let mut scene = canvas_1();
    for w in scene.windows.iter_mut().filter(|w| w.kind == WinKind::Diff) {
        w.section = None;
        w.title = "Retry idea".into();
        w.meta = None;
        w.kind = WinKind::Note;
        w.body = Body::Note {
            text: "Retry idea\nBack off 200 ms, then double it up to 5 s.\nCheck the permission bridge first. Then wrap a long line to see it wrap".into(),
        };
    }
    scene
}

/// Dev fixture: the changes window folded to its tab.
pub(super) fn canvas_viewer_min() -> Scene {
    let mut scene = canvas_diff(None);
    for w in scene.windows.iter_mut().filter(|w| w.kind == WinKind::Diff) {
        w.folded = true;
        w.body = Body::Empty;
        (w.rect.w, w.rect.h) = (
            clerse_theme::tokens::MIN_VIEW_W,
            clerse_theme::tokens::FOLD_TAB,
        );
    }
    scene
}

/// C6: `canvas-1` with its chat 100 px narrower and 150 px shorter, the size a corner drag of
/// (-100, -150) canvas px saves (`canvas::resize`); the scene draws a stored w / h as its rect.
pub(super) fn canvas_resized() -> Scene {
    let mut scene = canvas_1();
    let w = main_chat(&mut scene);
    w.rect.w -= 100.;
    w.rect.h -= 150.;
    scene
}

/// C8: `canvas-1` with its chat 100 px right and 80 px down, the spot a head drag of
/// (+100, +80) canvas px saves (`canvas::drag`); the scene draws a stored x / y as its rect.
/// Only the chat moves (C9 carries its section); its branch lines follow it.
pub(super) fn canvas_moved() -> Scene {
    let mut scene = canvas_1();
    let w = main_chat(&mut scene);
    w.rect.x += 100.;
    w.rect.y += 80.;
    scene
}
