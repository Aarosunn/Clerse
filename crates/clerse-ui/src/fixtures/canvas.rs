use super::*;

pub(super) fn canvas_1() -> Scene {
    let mut main_items = main_items(vec![att(None); 3], true);
    if let Some(Item::Assistant { attachments, .. }) = main_items.get_mut(5) {
        *attachments = vec![att(Some(7))];
    }
    let edit = ToolRow {
        opens: true,
        ..tool_row("Edit", "src/settings.rs", Some("+18 \u{2212}2"))
    };
    main_items.insert(6, Item::Tool(edit));

    let main = Win {
        section: Some(3),
        status: TabStatus::Waiting,
        scroll_end: true,
        pane: Some(crate::chat::pane::WindowKind::Chat),
        ..Win::new(
            1,
            WinKind::Thread,
            "Permission timeouts",
            r(382.0, 124.0, 511.0, 773.0),
            Body::Thread {
                items: main_items.into(),
                composer: main_composer(),
            },
        )
    };

    let survive = Win {
        section: Some(4),
        status: TabStatus::Idle("1 h ago".into()),
        pane: Some(crate::chat::pane::WindowKind::Chat),
        ..Win::new(
            2,
            WinKind::Thread,
            "Survive a daemon restart",
            r(960.0, 121.0, 588.0, 186.0),
            Body::Thread {
                items: survive_items(false).into(),
                composer: compact("Reply on restart"),
            },
        )
    };

    let per_tool = Win {
        section: Some(4),
        status: TabStatus::Writing,
        turn_time: Some("12s".into()),
        pane: Some(crate::chat::pane::WindowKind::Chat),
        ..Win::new(
            3,
            WinKind::Thread,
            "Per-tool timeouts",
            r(960.0, 338.0, 588.0, 187.0),
            Body::Thread {
                items: vec![
                    asst(
                        vec![s(
                            "control_request already carries the tool name, so each pending entry can look up its own deadline. I'd keep one default and let a few tools override it.",
                        )],
                        vec![],
                    ),
                    tool("Edit", "src/settings.rs", Some("+22 −4")),
                    streaming(vec![
                        s("Adding a "),
                        c("per_tool"),
                        s(
                            " map to PermissionSettings. A tool that isn't listed falls back to the default",
                        ),
                    ]),
                ].into(),
                composer: compact("Reply on per-tool"),
            },
        )
    };

    let diff = Win {
        section: Some(5),
        meta: Some("+18 −2".into()),
        ..Win::new(
            7,
            WinKind::Diff,
            "settings.rs",
            r(960.0, 624.0, 583.0, 171.0),
            parts::diff(
                "crates/clerse-daemon/src/settings.rs",
                crate::derive::unified(
                    "pub struct PermissionSettings {\n    pub enabled: bool,\n}",
                    "pub struct PermissionSettings {\n    pub enabled: bool,\n    /// Seconds before denying.\n    pub timeout: u64,\n}",
                ),
                1,
            ),
        )
    };

    let context = [
        (4, "design-v0.pdf", "p. 4", Dot::None),
        (5, "Files", "3 changed", Dot::None),
    ];
    let mut windows = folded_col(1, WinKind::Pdf, 110.0, 119.0, 221.0, 72.0, &context);
    windows[1].kind = WinKind::File;
    let parked = [
        (8, ":set modal", "merged", Dot::Idle),
        (9, "Hot-reload", "merged", Dot::Idle),
        (10, "Fork storage", "done", Dot::Idle),
        (11, "Tidy tree", "idle", Dot::Idle),
    ];
    windows.extend(folded_col(
        2,
        WinKind::Thread,
        110.0,
        324.0,
        221.0,
        72.0,
        &parked,
    ));
    windows.extend([main, survive, per_tool, diff]);

    scene(
        crumbs("Permission timeouts", "main"),
        vec![
            sec(1, "Context", Some(2), r(96.0, 104.0, 249.0, 176.0)),
            sec(2, "Parked", Some(4), r(96.0, 311.0, 249.0, 304.0)),
            sec(3, "Main thread", None, r(364.0, 104.0, 547.0, 828.0)),
            sec(4, "Branches", Some(2), r(945.0, 104.0, 613.0, 444.0)),
            sec(5, "Changes", Some(1), r(945.0, 600.0, 613.0, 204.0)),
        ],
        windows,
        vec![branch(1, 1, 2), attach(1, 5, Some(0), 7), branch(1, 3, 3)],
    )
}

pub(super) fn canvas_modes() -> Scene {
    use clerse_protocol::{Driver, PermissionMode as P};
    let mut scene = canvas_1();
    let survive = scene.windows.iter().find(|w| w.id == 2).cloned();
    for w in scene.windows.iter_mut().filter(|w| w.id <= 3) {
        w.mode = Some((P::Auto, Driver::Claude));
    }
    if let (Some(w), Some(base)) = (scene.windows.iter_mut().find(|w| w.id == 7), survive) {
        *w = Win {
            id: 7,
            section: w.section,
            title: "Cleanup pass".into(),
            mode: Some((P::Bypass, Driver::Claude)),
            rect: w.rect,
            branch: None,
            pane: Some(crate::chat::pane::WindowKind::Branch),
            ..base
        };
    }
    scene
}

pub(super) fn canvas_panes() -> Scene {
    use crate::chat::pane::WindowKind;
    let mut scene = canvas_1();
    scene.links.clear();
    scene.windows.retain(|w| w.id <= 3);
    for w in &mut scene.windows {
        match w.id {
            2 => {
                w.pane = Some(WindowKind::Agent);
                w.title = "Find every caller of the bridge".into();
                w.rect = r(960.0, 121.0, 588.0, 400.0);
                w.body = thread(
                    vec![
                        user("Find every caller of the permission bridge."),
                        asst(
                            vec![s("Three callers, all in the daemon's driver.")],
                            vec![],
                        ),
                    ],
                    Composer::Full {
                        branch: "agent".into(),
                        placeholder: "Agents are read only for now".into(),
                        mode: "normal",
                        context_tokens: "9.2k".into(),
                        agents: Default::default(),
                        context_fill: 0.1,
                        context_base: None,
                        model_id: Some("haiku".into()),
                        context: sample_context().into(),
                        model: "Haiku 5.5".into(),
                        effort: String::new(),
                        repos: None,
                        copies: None,
                    },
                );
            }
            3 => {
                w.pane = Some(WindowKind::Shell);
                w.title = "cargo test".into();
                w.rect = r(960.0, 560.0, 588.0, 240.0);
                let out = [
                    "$ cargo test -p clerse-daemon",
                    "running 2 tests",
                    "test bridge::denies_after_deadline ... ok",
                    "test bridge::answers_once ... ok",
                    "",
                    "test result: ok. 2 passed; 0 failed",
                ];
                w.body = thread(
                    (out.into_iter().zip(0..))
                        .map(|(l, n)| Item::Output { n, line: l.into() })
                        .collect(),
                    Composer::Absent,
                );
            }
            _ => {}
        }
    }
    scene
}
