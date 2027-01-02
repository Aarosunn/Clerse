use super::*;

pub(super) fn canvas_diff_failed() -> Scene {
    let mut scene = canvas_1();
    for w in &mut scene.windows {
        if let Body::Unified { banner, .. } = &mut w.body {
            *banner = Some(DiffBanner {
                text: "Edit did not apply \u{b7} Nothing changed".into(),
                failed: true,
            });
        }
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
            bytes: include_bytes!("../../../../../docs/artifact/preview/ref-t3code.png")
                .as_slice()
                .into(),
        };
    }
    scene
}

pub(super) fn canvas_cards() -> Scene {
    let mut scene = canvas_1();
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
        ..diff
    };
    if let Body::Unified {
        new_file, hunks, ..
    } = &mut scene.windows[first].body
    {
        (*new_file, *hunks) = (true, Hunks::Count(2));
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

const READ: &str = "\
# Retry idea

Back off **200 ms**, then double it up to `5 s`.
The [protocol](https://example.org/protocol) stays as it is.

## What is left

- [x] Read the permission bridge
- [ ] Try it with a slow disk
- A plain point, long enough to need a second line in a card of this width
  - and one below it

### The wait

```rust
fn wait(n: u32) -> u64 {
    (200 << n).min(5_000)
}
```

| Try | Wait |
|---|---|
| 1 | 200 ms |
| 2 | 400 ms |
";

pub(super) fn canvas_note_read() -> Scene {
    let mut scene = canvas_note();
    scene.windows.retain(|w| w.kind == WinKind::Note);
    scene.sections.clear();
    scene.links.clear();
    for w in &mut scene.windows {
        w.rect = r(100., 80., 460., 700.);
        w.body = Body::Note { text: READ.into() };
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
