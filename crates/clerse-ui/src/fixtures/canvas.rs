use super::*;

pub(super) fn canvas_1() -> Scene {
    let mut main_items = main_items(closed_icons(), true);
    if let Some(Item::Assistant { attachments, .. }) = main_items.get_mut(5) {
        *attachments = vec![att(WinKind::Diff, Some(7), true)];
    }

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
            Body::Diff {
                before: vec![
                    dl(12, "pub struct PermissionSettings {", DiffKind::Context),
                    dl(13, "    pub enabled: bool,", DiffKind::Context),
                    dl(14, "}", DiffKind::Context),
                ],
                after: vec![
                    dl(12, "pub struct PermissionSettings {", DiffKind::Context),
                    dl(13, "    pub enabled: bool,", DiffKind::Context),
                    dl(14, "    /// Seconds before denying.", DiffKind::Added),
                    dl(15, "    pub timeout: u64,", DiffKind::Added),
                    dl(16, "}", DiffKind::Context),
                ],
            },
        )
    };

    let context = [
        (4, "design-v0.pdf", "p. 4", Dot::None),
        (5, "Files", "3 changed", Dot::None),
    ];
    let mut windows = folded_col(1, WinKind::Pdf, 110.0, 119.0, 221.0, 72.0, &context);
    windows[1].kind = WinKind::File;
    let parked = [
        (8, ":set modal", "merged", Dot::Done),
        (9, "Hot-reload", "merged", Dot::Done),
        (10, "Fork storage", "done", Dot::Done),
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

pub(super) fn canvas_2() -> Scene {
    let main = win(
        Place {
            id: 1,
            section: 1,
            rect: r(114.0, 124.0, 503.0, 774.0),
        },
        WinKind::Thread,
        "Permission timeouts",
        Some("4 min ago"),
        Dot::Waiting,
        thread(main_items(closed_icons(), true), main_composer()),
    );
    let main = Win {
        pane: Some(crate::chat::pane::WindowKind::Chat),
        ..main
    };
    let stack = |w: Win| Win {
        stack: Some(1),
        ..w
    };
    let animate = stack(win(
        Place {
            id: 2,
            section: 2,
            rect: r(686.0, 156.0, 466.0, 380.0),
        },
        WinKind::Thread,
        "Animate re-layout",
        Some("2 h ago"),
        Dot::Idle,
        Body::Empty,
    ));
    let force = stack(win(
        Place {
            id: 3,
            section: 2,
            rect: r(686.0, 196.0, 466.0, 340.0),
        },
        WinKind::Thread,
        "Force layout",
        Some("3 h ago"),
        Dot::Idle,
        Body::Empty,
    ));
    let tidy = stack(win(
        Place {
            id: 4,
            section: 2,
            rect: r(686.0, 232.0, 466.0, 304.0),
        },
        WinKind::Thread,
        "Tidy tree",
        None,
        Dot::Running,
        thread(
            vec![
                user("Lay the tree out with Reingold–Tilford and keep the main line straight."),
                asst(
                    vec![
                        s("Done in "),
                        c("layout/tidy.rs"),
                        s(
                            ": one contour walk, O(n). Main-line children stay on their parent's row and branches pack below.",
                        ),
                    ],
                    vec![],
                ),
                tool("Run", "cargo test layout", Some("9 passed")),
            ],
            compact("Reply on tidy-tree"),
        ),
    ));
    let per_tool = win(
        Place {
            id: 5,
            section: 3,
            rect: r(686.0, 616.0, 467.0, 210.0),
        },
        WinKind::Thread,
        "Per-tool timeouts",
        Some("writing"),
        Dot::Running,
        thread(per_tool_items(false), compact("Reply on per-tool")),
    );
    let mut windows = vec![main, animate, force, tidy, per_tool];
    windows.push(folded(
        6,
        3,
        WinKind::Thread,
        "Survive a daemon restart",
        "1 h ago",
        Dot::Idle,
        r(686.0, 846.0, 466.0, 64.0),
    ));
    let ideas = [
        (7, ":set modal", "", Dot::Idle),
        (9, "Fork storage", "", Dot::Idle),
        (11, "Mem0", "", Dot::Idle),
    ];
    let ideas_r = [
        (8, "Hot-reload", "", Dot::Idle),
        (10, "Codex", "", Dot::Idle),
        (12, "gix worktrees", "", Dot::Idle),
    ];
    for (rows, x, w) in [(&ideas, 1214.0, 162.0), (&ideas_r, 1386.0, 159.0)] {
        windows.extend(folded_col(4, WinKind::Thread, x, 118.0, w, 72.0, rows));
    }
    windows.push(folded(
        13,
        5,
        WinKind::Pdf,
        "design-v0.pdf",
        "p. 4",
        Dot::None,
        r(1214.0, 382.0, 331.0, 64.0),
    ));
    windows.push(folded(
        14,
        5,
        WinKind::File,
        "Files",
        "3 changed",
        Dot::None,
        r(1214.0, 454.0, 331.0, 64.0),
    ));
    scene(
        crumbs("Permission timeouts", "main"),
        vec![
            sec(1, "Main thread", None, r(96.0, 104.0, 540.0, 828.0)),
            sec(
                2,
                "Layout experiments",
                Some(3),
                r(670.0, 104.0, 498.0, 452.0),
            ),
            sec(3, "Branches", Some(2), r(670.0, 602.0, 498.0, 314.0)),
            sec(4, "Ideas", Some(6), r(1200.0, 104.0, 360.0, 238.0)),
            sec(5, "Context", Some(2), r(1200.0, 366.0, 360.0, 160.0)),
        ],
        windows,
        vec![branch(1, 1, 4), branch(1, 3, 5)],
    )
}

fn card(
    at: Place,
    title: &str,
    dot: Dot,
    spans: Vec<Span>,
    streaming: bool,
    foot: (&str, Option<&str>, Option<&str>, Option<&str>),
) -> Win {
    win(
        at,
        WinKind::Thread,
        title,
        None,
        dot,
        Body::Summary {
            spans,
            streaming,
            meta: foot.0.into(),
            note: foot.1.map(Into::into),
            added: foot.2.map(Into::into),
            removed: foot.3.map(Into::into),
        },
    )
}

pub(super) fn canvas_3() -> Scene {
    let mut windows = vec![
        Win {
            pane: Some(crate::chat::pane::WindowKind::Chat),
            ..win(
                Place {
                    id: 1,
                    section: 1,
                    rect: r(110.0, 124.0, 475.0, 774.0),
                },
                WinKind::Thread,
                "Permission timeouts",
                Some("4 min ago"),
                Dot::Waiting,
                thread(main_items(closed_icons(), true), main_composer()),
            )
        },
        card(
            Place {
                id: 2,
                section: 2,
                rect: r(636.0, 116.0, 284.0, 144.0),
            },
            "Per-tool timeouts",
            Dot::Running,
            vec![
                s("Adding a "),
                c("per_tool"),
                s(" map to PermissionSettings. A tool that isn't listed falls back to the default"),
            ],
            true,
            ("writing", None, Some("+22"), Some("−4")),
        ),
        card(
            Place {
                id: 3,
                section: 2,
                rect: r(636.0, 306.0, 284.0, 123.0),
            },
            "Tidy tree layout",
            Dot::Running,
            vec![
                s("Running "),
                c("cargo test layout"),
                s(" after the contour walk change."),
            ],
            false,
            ("running 0:48", None, Some("+188"), Some("−22")),
        ),
        card(
            Place {
                id: 4,
                section: 3,
                rect: r(968.0, 116.0, 284.0, 144.0),
            },
            "Survive a daemon restart",
            Dot::Idle,
            vec![s(
                "Probably not worth it for v0. Restarts mid-request are rare and a denied request is easy to retry.",
            )],
            false,
            ("1 h ago", Some("4 messages"), None, None),
        ),
        card(
            Place {
                id: 5,
                section: 3,
                rect: r(968.0, 316.0, 284.0, 124.0),
            },
            "Force-directed layout",
            Dot::Idle,
            vec![s(
                "Barnes–Hut repulsion plus edge springs. Settles in about 40 ticks.",
            )],
            false,
            ("3 h ago", None, Some("+241"), Some("−9")),
        ),
        folded(
            6,
            3,
            WinKind::Thread,
            "Codex adapter",
            "yesterday",
            Dot::Idle,
            r(968.0, 498.0, 284.0, 64.0),
        ),
    ];
    windows.extend(folded_col(
        4,
        WinKind::Thread,
        1302.0,
        118.0,
        243.0,
        72.0,
        &[
            (7, ":set modal", "merged", Dot::Done),
            (8, "Hot-reload settings", "merged", Dot::Done),
            (9, "Fork storage", "done", Dot::Done),
            (10, "gpui-flow spike", "done", Dot::Done),
        ],
    ));
    scene(
        vec![
            crumb("clerse", false, false),
            crumb("All threads", false, true),
            crumb("by state", true, false),
        ],
        vec![
            Section {
                dot: Dot::Waiting,
                ..sec(1, "Waiting on you", Some(1), r(96.0, 104.0, 504.0, 828.0))
            },
            sec(2, "Running", Some(2), r(624.0, 104.0, 308.0, 828.0)),
            sec(3, "Exploring", Some(3), r(956.0, 104.0, 308.0, 828.0)),
            sec(4, "Done", Some(4), r(1288.0, 104.0, 272.0, 688.0)),
        ],
        windows,
        vec![],
    )
}

fn diff_body(before: Vec<DiffLine>, after: Vec<DiffLine>) -> Body {
    Body::Diff { before, after }
}

pub(super) fn canvas_4() -> Scene {
    use DiffKind::*;
    let main = win(
        Place {
            id: 1,
            section: 1,
            rect: r(150.0, 110.0, 599.0, 460.0),
        },
        WinKind::Thread,
        "Permission timeouts",
        Some("4 min ago"),
        Dot::Waiting,
        thread(
            main_items(
                vec![
                    att(WinKind::File, None, false),
                    att(WinKind::Diff, Some(2), true),
                    att(WinKind::Terminal, Some(3), true),
                ],
                false,
            ),
            main_composer(),
        ),
    );
    let main = Win {
        scroll_end: true,
        picked: false,
        linked: false,
        about: None,
        side: Default::default(),
        pane: Some(crate::chat::pane::WindowKind::Chat),
        ..main
    };
    let ipc = win(
        Place {
            id: 2,
            section: 1,
            rect: r(800.0, 118.0, 560.0, 192.0),
        },
        WinKind::Diff,
        "ipc.rs",
        Some("+24 −3"),
        Dot::None,
        diff_body(
            vec![
                dl(110, "match ev {", Context),
                dl(111, "    ControlRequest(r) => {", Context),
                dl(112, "        deny(&r.id).await?;", Removed),
                dl(113, "    }", Context),
            ],
            vec![
                dl(110, "match ev {", Context),
                dl(111, "    ControlRequest(r) => {", Context),
                dl(112, "        emit(&tx, &r).await;", Added),
                dl(113, "        let rx = open(r);", Added),
                dl(114, "        spawn(decide(rx));", Added),
                dl(115, "    }", Context),
            ],
        ),
    );
    let term = Win {
        folded: true,
        body: Body::Empty,
        ..win(
            Place {
                id: 3,
                section: 1,
                rect: r(800.0, 340.0, 560.0, 46.0),
            },
            WinKind::Terminal,
            "cargo test permissions",
            Some("12 passed"),
            Dot::None,
            Body::Empty,
        )
    };
    let per_tool = win(
        Place {
            id: 4,
            section: 2,
            rect: r(150.0, 636.0, 531.0, 146.0),
        },
        WinKind::Thread,
        "Per-tool timeouts",
        Some("writing"),
        Dot::Running,
        thread(per_tool_items(false), compact("Reply on per-tool")),
    );
    let per_tool = Win {
        scale: 0.9,
        ..per_tool
    };
    let settings = win(
        Place {
            id: 5,
            section: 2,
            rect: r(800.0, 632.0, 560.0, 132.0),
        },
        WinKind::Diff,
        "settings.rs",
        Some("+22 −4"),
        Dot::None,
        diff_body(
            vec![
                dl(15, "    pub timeout: u64,", Context),
                dl(16, "}", Context),
            ],
            vec![
                dl(15, "    pub timeout: u64,", Context),
                dl(16, "    pub per_tool: HashMap<String, u64>,", Added),
                dl(17, "}", Context),
            ],
        ),
    );
    let restart = folded(
        6,
        3,
        WinKind::Thread,
        "Survive a daemon restart",
        "1 h ago",
        Dot::Idle,
        r(150.0, 852.0, 379.0, 64.0),
    );
    let lane = |id, label: &str, detail: Option<&str>, rect| Section {
        detail: detail.map(Into::into),
        label_inset: 40.0,
        ..sec(id, label, None, rect)
    };
    scene(
        crumbs("Permission timeouts", "main"),
        vec![
            lane(1, "main", None, r(96.0, 104.0, 1464.0, 480.0)),
            lane(
                2,
                "per-tool",
                Some("from turn 2"),
                r(96.0, 620.0, 1464.0, 184.0),
            ),
            lane(
                3,
                "restart",
                Some("from turn 1"),
                r(96.0, 840.0, 452.0, 98.0),
            ),
        ],
        vec![main, ipc, term, per_tool, settings, restart],
        vec![
            branch(1, 1, 6),
            branch(1, 3, 4),
            attach(1, 3, Some(1), 2),
            attach(1, 3, Some(2), 3),
            attach(4, 1, None, 5),
        ],
    )
}

pub(super) fn canvas_5() -> Scene {
    let dim = |w: Win| Win { dimmed: true, ..w };
    let mut windows = vec![Win {
        pane: Some(crate::chat::pane::WindowKind::Chat),
        ..win(
            Place {
                id: 1,
                section: 3,
                rect: r(418.0, 128.0, 751.0, 768.0),
            },
            WinKind::Thread,
            "Permission timeouts",
            Some("4 min ago"),
            Dot::Waiting,
            thread(main_items(closed_icons(), true), main_composer()),
        )
    }];
    windows.push(dim(win(
        Place {
            id: 2,
            section: 4,
            rect: r(1250.0, 128.0, 294.0, 224.0),
        },
        WinKind::Thread,
        "Survive a daemon restart",
        None,
        Dot::Idle,
        thread(survive_items(true), compact("Reply on restart")),
    )));
    windows[1].scale = 0.62;
    windows.push(dim(win(
        Place {
            id: 3,
            section: 4,
            rect: r(1250.0, 392.0, 294.0, 224.0),
        },
        WinKind::Thread,
        "Per-tool timeouts",
        None,
        Dot::Running,
        thread(per_tool_items(true), compact("Reply on per-tool")),
    )));
    windows[2].scale = 0.62;
    windows.extend(
        folded_col(
            1,
            WinKind::Pdf,
            110.0,
            118.0,
            226.0,
            72.0,
            &[(4, "design-v0.pdf", "p. 4", Dot::None)],
        )
        .into_iter()
        .chain(folded_col(
            1,
            WinKind::File,
            110.0,
            190.0,
            226.0,
            72.0,
            &[(5, "Files", "3 changed", Dot::None)],
        ))
        .chain(folded_col(
            2,
            WinKind::Thread,
            110.0,
            324.0,
            226.0,
            72.0,
            &[
                (6, ":set modal", "merged", Dot::Done),
                (7, "Hot-reload", "merged", Dot::Done),
                (8, "Fork storage", "done", Dot::Done),
                (9, "Tidy tree", "idle", Dot::Idle),
            ],
        ))
        .map(dim),
    );
    let mut sc = scene(
        crumbs("Permission timeouts", "focus"),
        vec![
            sec(1, "Context", Some(2), r(96.0, 104.0, 254.0, 176.0)),
            sec(2, "Parked", Some(4), r(96.0, 310.0, 254.0, 304.0)),
            sec(3, "Focus", None, r(386.0, 104.0, 815.0, 812.0)),
            sec(4, "Branches", Some(2), r(1236.0, 104.0, 324.0, 600.0)),
        ],
        windows,
        vec![branch(1, 1, 2), branch(1, 3, 3)],
    );
    sc.zoom_percent = 100;
    sc.focus = true;
    sc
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
                        agents: 0,
                        context_fill: 0.1,
                        context_base: None,
                        model_id: Some("haiku".into()),
                        context: sample_context().into(),
                        model: "Haiku 5.5".into(),
                        effort: String::new(),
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
