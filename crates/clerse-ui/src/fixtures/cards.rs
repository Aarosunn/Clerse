use super::*;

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

pub(super) fn canvas_resized() -> Scene {
    let mut scene = canvas_1();
    let w = main_chat(&mut scene);
    w.rect.w -= 100.;
    w.rect.h -= 150.;
    scene
}

pub(super) fn canvas_moved() -> Scene {
    let mut scene = canvas_1();
    let w = main_chat(&mut scene);
    w.rect.x += 100.;
    w.rect.y += 80.;
    scene
}
