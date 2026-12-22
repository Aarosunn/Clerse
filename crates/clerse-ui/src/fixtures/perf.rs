//! Deterministic scenes for the performance harness (`dev/scripts/tools/perf.sh`).
//!
//! Each scene is self-contained and pure so `dev/scripts/tools/perf.sh` can drive it through
//! `--fixture <name>` and input events without depending on internal layout numbers.

use super::*;

pub const PERF: [&str; 4] = [
    "perf-long-chat",
    "perf-tiles-20",
    "perf-large-ask",
    "perf-large-views",
];

pub(super) fn load(name: &str) -> Option<Scene> {
    match name {
        "perf-long-chat" => Some(perf_long_chat()),
        "perf-tiles-20" => Some(perf_tiles_20()),
        "perf-large-ask" => Some(perf_large_ask()),
        "perf-large-views" => Some(perf_large_views()),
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
        side: Default::default(),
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
            side: Default::default(),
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

/// Lines of a large file or output.
const LARGE: usize = 5_000;

/// Line `i` of a large file: most are short, some wrap, a few hold tabs or letters the code font
/// does not have.
fn large_line(i: usize) -> String {
    match i % 100 {
        7 => String::new(),
        n if n % 11 == 3 => format!(
            "    let joined_{i} = first.iter().chain(&second).map(|part| part.trim_end()).collect::<Vec<_>>().join(\", \"); // all of step {i}"
        ),
        20 => format!("\t\tif step == {i} {{ return Err(\"tabs\"); }}"),
        41 => format!(
            "// {i}: H\u{e4}user \u{2192} \u{6771}\u{4eac}\u{90fd} \u{2713} and so on, up to the edge of the card and past it, \u{6771}\u{4eac}\u{90fd}"
        ),
        _ => format!("    let value_{i} = compute({i}, 0.5);"),
    }
}

/// A change of [`LARGE`] rows: of every ten, one goes, two come, the rest stay.
fn large_change() -> Vec<DiffLine> {
    (0..LARGE)
        .map(|i| {
            let kind = match i % 10 {
                4 => DiffKind::Removed,
                5 | 6 => DiffKind::Added,
                _ => DiffKind::Context,
            };
            match i % 500 {
                250 => dl(0, "\u{22ef} 12 unchanged lines", DiffKind::Gap),
                _ => dl(i as u32 + 1, &large_line(i), kind),
            }
        })
        .collect()
}

/// A chat whose request to change [`LARGE`] rows stands open.
fn perf_large_ask() -> Scene {
    let mut sc = perf_long_chat();
    let rows = large_change();
    let count = |kind| rows.iter().filter(|r| r.kind == kind).count();
    let file = crate::canvas::scene::AskFile {
        path: "crates/clerse-ui/src/large.rs".into(),
        change: None,
        added: count(DiffKind::Added),
        removed: count(DiffKind::Removed),
        rows,
    };
    let Item::Permission(mut card) = perm_card() else {
        unreachable!("a request card");
    };
    card.title = "Claude wants to edit".into();
    card.command = file.path.clone();
    card.files = [file].into();
    card.open = true;
    let w = &mut sc.windows[0];
    let Body::Thread { items, .. } = &mut w.body else {
        unreachable!("a chat");
    };
    items.truncate(3);
    items.push(Item::Permission(card));
    w.status = TabStatus::Waiting;
    sc
}

/// Four Views of [`LARGE`] lines each: a diff side by side, one stacked, a file and an output.
fn perf_large_views() -> Scene {
    let lines = || (0..LARGE).map(large_line).collect();
    let diff = || Body::Unified {
        path: "crates/clerse-ui/src/large.rs".into(),
        rows: large_change().into(),
        banner: None,
        new_file: false,
        hunks: 11,
    };
    let bodies = [
        (WinKind::Diff, 700., diff()),
        (WinKind::Diff, 440., diff()),
        (
            WinKind::File,
            560.,
            Body::Code {
                lines: lines(),
                lang: CodeLang::Rust,
                first: 1,
                footer: Some("large.rs".into()),
            },
        ),
        (
            WinKind::Terminal,
            560.,
            Body::Terminal {
                lines: lines(),
                footer: Some("ok".into()),
            },
        ),
    ];
    let rect = r(40., 80., 1520., 840.);
    let windows = (1..).zip(bodies).map(|(id, (kind, w, body))| {
        let (row, right) = ((id - 1) / 2, id % 2 == 0);
        let at = r(
            if !right { 60. } else { 780. },
            120. + 410. * row as f32,
            w,
            360.,
        );
        win(id, 1, kind, "large", None, Dot::None, at, body)
    });
    let crumbs = crumbs("Large Views", "main");
    let section = sec(1, "Large Views", None, rect);
    scene(crumbs, vec![section], windows.collect(), vec![])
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
                ]
                .into(),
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
                lines: [
                    "$ cargo nextest run -p clerse-ui",
                    "PASS [0.412s] clerse-ui::perf_smoke",
                    "Summary: 1 passed, 0 failed",
                ]
                .map(String::from)
                .into(),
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
        side: Default::default(),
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
