//! Deterministic scenes for the performance harness (`dev/scripts/tools/perf.sh`).
//!
//! Each scene is self-contained and pure so `dev/scripts/tools/perf.sh` can drive it through
//! `--fixture <name>` and input events without depending on internal layout numbers.

use super::*;

pub const PERF: [&str; 3] = ["perf-long-chat", "perf-tiles-20", "perf-drag"];

pub(super) fn load(name: &str) -> Option<Scene> {
    match name {
        "perf-long-chat" => Some(perf_long_chat()),
        "perf-tiles-20" => Some(perf_tiles_20()),
        "perf-drag" => Some(perf_drag()),
        _ => None,
    }
}

/// One chat with 400 messages (200 user + 200 assistant), interleaved tool rows and fenced code
/// blocks, starting scrolled to the end (`scroll_end: true`).
fn perf_long_chat() -> Scene {
    let mut items = Vec::with_capacity(500);
    for i in 0..200usize {
        items.push(user(&format!(
            "Turn {}: inspect `crates/clerse-ui/src/canvas/layout.rs` around step {} and explain what changes.",
            i + 1,
            i * 3 + 1
        )));
        if i % 3 == 0 {
            items.push(tool(
                "Read",
                &format!("crates/clerse-ui/src/canvas/mod_{}.rs", i % 12),
                Some("142 lines"),
            ));
        } else if i % 3 == 1 {
            items.push(tool(
                "Edit",
                &format!("crates/clerse-daemon/src/store_{}.rs", i % 8),
                Some("+18 -6"),
            ));
        }
        let body = if i % 2 == 0 {
            format!(
                "Updated step {} in `layout::resolve_tile` so the viewport bounds stay clamped.\n\n\
                 ```rust\n\
                 pub fn clamp_tile_{i}(x: f32, y: f32, max_w: f32) -> (f32, f32) {{\n\
                     let nx = x.clamp(0.0, max_w);\n\
                     let ny = y.max(0.0);\n\
                     (nx, ny)\n\
                 }}\n\
                 ```\n\n\
                 Verified with `cargo nextest run -p clerse-ui`.",
                i + 1
            )
        } else {
            format!(
                "Checked the call sites for pass {}:\n\
                 - `Scene::validate` confirms every section reference exists.\n\
                 - `ThreadWindow` caches measured heights per item index.\n\
                 - No extra allocations on steady-state frames.",
                i + 1
            )
        };
        items.push(Item::Assistant {
            blocks: markdown::parse(&body, false).into(),
            attachments: if i % 4 == 0 {
                vec![
                    att(WinKind::File, None, false),
                    att(WinKind::Diff, None, false),
                ]
            } else {
                vec![]
            },
            streaming: false,
            after: Default::default(),
        });
    }

    let rect = r(440.0, 100.0, 720.0, 800.0);
    let main = Win {
        id: 1,
        section: Some(1),
        kind: WinKind::Thread,
        title: "Long conversation benchmark".into(),
        meta: None,
        status: TabStatus::Idle("just now".into()),
        turn_time: None,
        mode: None,
        folded: false,
        stack: None,
        dimmed: false,
        clay: false,
        own: false,
        scroll_end: true,
        picked: false,
        linked: false,
        about: None,
        agents: None,
        scale: 1.0,
        branch: Some("main".into()),
        pane: Some(crate::chat::pane::WindowKind::Chat),
        rect,
        body: thread(items, main_composer()),
    };

    let mut sc = scene(
        vec![
            crumb("clerse", false, false),
            crumb("Long conversation benchmark", false, true),
            crumb("main", true, false),
        ],
        vec![sec(1, "Long conversation benchmark", Some(1), pad(rect))],
        vec![main],
        vec![],
    );
    sc.selected = Some(1);
    sc
}

/// 20 chat windows / tiles arranged in a 5x4 grid, with 10 open View windows linked beside them.
fn perf_tiles_20() -> Scene {
    let mut sections = Vec::with_capacity(20);
    let mut windows = Vec::with_capacity(30);
    let mut links = Vec::with_capacity(10);

    let cols = 5usize;
    let cell_w = 980.0f32;
    let cell_h = 560.0f32;
    let chat_w = 500.0f32;
    let chat_h = 460.0f32;
    let view_w = 360.0f32;
    let view_h = 340.0f32;

    for idx in 0..20usize {
        let col = (idx % cols) as f32;
        let row = (idx / cols) as f32;
        let x = 120.0 + col * cell_w;
        let y = 100.0 + row * cell_h;
        let win_id = (idx + 1) as WinId;
        let sec_id = (idx + 1) as SectionId;
        let has_view = idx < 10;
        let view_id = (21 + idx) as WinId;

        let items = vec![
            user(&format!(
                "Tile {}: tighten the hot path in module `{}`.",
                idx + 1,
                idx % 5
            )),
            tool(
                "Read",
                &format!("crates/clerse-ui/src/tile_{}.rs", idx + 1),
                Some("96 lines"),
            ),
            Item::Assistant {
                blocks: markdown::parse(
                    &format!(
                        "Removed redundant clones in tile {} and cached the derived spans.\n\n\
                         ```rust\n\
                         fn tile_{}(n: usize) -> usize {{ n * 2 + 1 }}\n\
                         ```",
                        idx + 1,
                        idx + 1
                    ),
                    false,
                )
                .into(),
                attachments: if has_view {
                    vec![att(view_kind(idx), Some(view_id), true)]
                } else {
                    vec![]
                },
                streaming: false,
                after: Default::default(),
            },
            user("Looks good, run the targeted test."),
            tool(
                "Bash",
                "cargo nextest run -p clerse-ui",
                Some("pass · 0.4s"),
            ),
            asst(
                vec![
                    s("All assertions passed for "),
                    c(&format!("tile_{}", idx + 1)),
                    s("."),
                ],
                vec![],
            ),
        ];

        let chat_rect = r(x, y, chat_w, chat_h);
        let composer = if idx == 0 {
            main_composer()
        } else {
            compact(&format!("Reply in tile {}", idx + 1))
        };

        windows.push(Win {
            id: win_id,
            section: Some(sec_id),
            kind: WinKind::Thread,
            title: format!("Tile {}", idx + 1),
            meta: None,
            status: TabStatus::Idle(format!("{} m ago", idx + 1)),
            turn_time: None,
            mode: None,
            folded: false,
            stack: None,
            dimmed: false,
            clay: false,
            own: false,
            scroll_end: true,
            picked: false,
            linked: false,
            about: None,
            agents: None,
            scale: 1.0,
            branch: (idx == 0).then(|| "main".into()),
            pane: Some(crate::chat::pane::WindowKind::Chat),
            rect: chat_rect,
            body: thread(items, composer),
        });

        let sec_rect = if has_view {
            let v_rect = r(x + chat_w + 36.0, y + 24.0, view_w, view_h);
            windows.push(make_view(view_id, sec_id, idx, v_rect));
            links.push(attach(win_id, 2, Some(0), view_id));
            r(
                x - 24.0,
                y - 36.0,
                chat_w + 36.0 + view_w + 48.0,
                chat_h + 60.0,
            )
        } else {
            pad(chat_rect)
        };

        sections.push(sec(
            sec_id,
            &format!("Tile {}", idx + 1),
            Some(if has_view { 2 } else { 1 }),
            sec_rect,
        ));
    }

    let mut sc = scene(
        vec![
            crumb("clerse", false, false),
            crumb("20 tiles benchmark", false, true),
            crumb("main", true, false),
        ],
        sections,
        windows,
        links,
    );
    sc.selected = Some(1);
    sc
}

/// Clean canvas with a chat window positioned at a known centered rect so `dev/scripts/tools/perf.sh`
/// can grab its head and drag it smoothly across the canvas for 5 seconds.
fn perf_drag() -> Scene {
    let chat_rect = r(480.0, 140.0, 520.0, 620.0);
    let view_rect = r(1040.0, 180.0, 380.0, 360.0);
    let chat = Win {
        id: 1,
        section: Some(1),
        kind: WinKind::Thread,
        title: "Drag target chat".into(),
        meta: None,
        status: TabStatus::Idle("2 m ago".into()),
        turn_time: None,
        mode: None,
        folded: false,
        stack: None,
        dimmed: false,
        clay: false,
        own: false,
        scroll_end: true,
        picked: false,
        linked: false,
        about: None,
        agents: None,
        scale: 1.0,
        branch: Some("main".into()),
        pane: Some(crate::chat::pane::WindowKind::Chat),
        rect: chat_rect,
        body: thread(
            vec![
                user("Move this window around the canvas to measure drag frame time."),
                tool(
                    "Read",
                    "crates/clerse-ui/src/canvas/drag.rs",
                    Some("120 lines"),
                ),
                asst(
                    vec![
                        s("Dragging the head moves the window and updates its section frame in "),
                        c("canvas::drag"),
                        s("."),
                    ],
                    vec![att(WinKind::Diff, Some(2), true)],
                ),
            ],
            main_composer(),
        ),
    };
    let diff = make_view(2, 1, 0, view_rect);
    let mut sc = scene(
        vec![
            crumb("clerse", false, false),
            crumb("Drag benchmark", false, true),
            crumb("main", true, false),
        ],
        vec![sec(
            1,
            "Drag target chat",
            Some(2),
            r(456.0, 104.0, 988.0, 680.0),
        )],
        vec![chat, diff],
        vec![attach(1, 2, Some(0), 2)],
    );
    sc.selected = Some(1);
    sc
}

fn pad(rect: Rect) -> Rect {
    r(rect.x - 24.0, rect.y - 36.0, rect.w + 48.0, rect.h + 60.0)
}

fn view_kind(idx: usize) -> WinKind {
    match idx % 4 {
        0 => WinKind::Diff,
        1 => WinKind::File,
        2 => WinKind::Note,
        _ => WinKind::Terminal,
    }
}

fn make_view(id: WinId, section: SectionId, idx: usize, rect: Rect) -> Win {
    let kind = view_kind(idx);
    let (title, meta, body) = match kind {
        WinKind::Diff => (
            format!("tile_{}.rs", idx + 1),
            Some("+1 -1".into()),
            Body::Unified {
                path: format!("crates/clerse-ui/src/tile_{}.rs", idx + 1),
                banner: None,
                new_file: false,
                hunks: 1,
                rows: vec![
                    dl(12, "pub fn step(x: f32) -> f32 {", DiffKind::Context),
                    dl(13, "    x * 1.5", DiffKind::Removed),
                    dl(13, "    (x * 1.5).clamp(0.0, 100.0)", DiffKind::Added),
                    dl(14, "}", DiffKind::Context),
                ],
            },
        ),
        WinKind::File => (
            format!("src/mod_{}.rs", idx + 1),
            Some("12 L".into()),
            Body::Code {
                lines: (1..=12)
                    .map(|n| format!("let v_{n} = compute({idx}, {n});"))
                    .collect(),
                lang: CodeLang::Rust,
                first: 1,
                footer: None,
            },
        ),
        WinKind::Note => (
            format!("Notes {}", idx + 1),
            None,
            Body::Note {
                text: format!(
                    "Tile {} checklist:\n- verify scroll caching\n- keep allocations bounded\n",
                    idx + 1
                ),
            },
        ),
        _ => (
            "cargo nextest".into(),
            Some("0.4s".into()),
            Body::Terminal {
                lines: vec![
                    "$ cargo nextest run -p clerse-ui".into(),
                    "PASS [0.412s] clerse-ui::perf_smoke".into(),
                    "Summary: 1 passed, 0 failed".into(),
                ],
                footer: Some("exit 0 · 0.4s".into()),
            },
        ),
    };
    Win {
        id,
        section: Some(section),
        kind,
        title,
        meta,
        status: TabStatus::None,
        turn_time: None,
        mode: None,
        folded: false,
        stack: None,
        dimmed: false,
        clay: false,
        own: false,
        scroll_end: false,
        picked: false,
        linked: true,
        about: None,
        agents: None,
        scale: 1.0,
        branch: None,
        pane: None,
        rect,
        body,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perf_fixtures_load_and_validate() {
        for name in PERF {
            let sc = crate::fixtures::load(name).expect(name);
            assert_eq!(sc.validate(), Ok(()), "{name}");
            assert!(crate::fixtures::all_names().contains(&name), "{name}");
        }
    }

    #[test]
    fn perf_long_chat_has_400_messages_with_tools_and_code() {
        let sc = crate::fixtures::load("perf-long-chat").unwrap();
        assert_eq!(sc.windows.len(), 1);
        let Body::Thread { items, .. } = &sc.windows[0].body else {
            panic!("expected thread");
        };
        let msgs = items
            .iter()
            .filter(|i| matches!(i, Item::User { .. } | Item::Assistant { .. }))
            .count();
        let tools = items.iter().filter(|i| matches!(i, Item::Tool(_))).count();
        let code_blocks = items
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    Item::Assistant { blocks, .. }
                        if blocks
                            .iter()
                            .any(|b| matches!(b, crate::markdown::Block::CodeBlock { .. }))
                )
            })
            .count();
        assert_eq!(msgs, 400);
        assert!(tools >= 100, "tools={tools}");
        assert_eq!(code_blocks, 100);
    }

    #[test]
    fn perf_tiles_20_has_20_chats_and_open_views() {
        let sc = crate::fixtures::load("perf-tiles-20").unwrap();
        let chats = sc.windows.iter().filter(|w| w.is_chat()).count();
        let views = sc
            .windows
            .iter()
            .filter(|w| !w.is_chat() && !w.folded)
            .count();
        assert_eq!(chats, 20);
        assert_eq!(views, 10);
        assert_eq!(sc.links.len(), 10);
    }
}
