//! The canvas mockup scenes: canvas-1 to canvas-5.

use super::*;

pub(super) fn canvas_1() -> Scene {
    let sec = |id, label: &str, count, rect| Section {
        id,
        label: label.into(),
        count,
        detail: None,
        dot: Dot::None,
        label_inset: 0.0,
        rect,
        tiled: None,
    };
    let crumb = |text: &str, mono, current| Crumb {
        text: text.into(),
        mono,
        current,
    };

    let main_items = vec![
        user("Show permission requests on the canvas instead of denying them in headless mode."),
        asst(
            vec![
                s(
                    "Requests now appear as an inline card with the command, a countdown and three choices. Answers go back to Claude through ",
                ),
                c("permission.respond"),
                s("."),
            ],
            vec![],
        ),
        user("Requests from Claude should time out after 60 seconds and be denied automatically."),
        // The three collapsed margin icons: file, diff, terminal.
        asst(
            vec![s(
                "Each pending request now gets a deadline. If you haven't answered when it passes, the daemon writes a deny back to Claude and the turn carries on.",
            )],
            vec![
                att(WinKind::File, None, false),
                att(WinKind::Diff, None, false),
                att(WinKind::Terminal, None, false),
            ],
        ),
        user("Make the timeout configurable, up to 120 seconds."),
        asst(
            vec![
                s("Added "),
                c("permission.timeout"),
                s(" to settings, clamped to 10–120 s. I'd like to run clippy before finishing."),
            ],
            vec![att(WinKind::Diff, Some(7), true)],
        ),
        perm_card(),
    ];

    let main = Win {
        id: 1,
        section: Some(3),
        kind: WinKind::Thread,
        title: "Permission timeouts".into(),
        meta: None,
        status: TabStatus::Waiting,
        turn_time: None,
        mode: None,
        folded: false,
        stack: None,
        dimmed: false,
        clay: false,
        own: false,
        // As live: a thread that waits on a card shows the whole card (its four options wrap).
        scroll_end: true,
        picked: false,
        linked: false,
        about: None,
        side: Default::default(),
        scale: 1.0,
        branch: None,
        pane: Some(crate::chat::pane::WindowKind::Chat),
        rect: r(382.0, 124.0, 511.0, 773.0),
        body: Body::Thread {
            items: main_items,
            composer: main_composer(),
        },
    };

    let survive = Win {
        id: 2,
        section: Some(4),
        kind: WinKind::Thread,
        title: "Survive a daemon restart".into(),
        meta: None,
        status: TabStatus::Idle("1 h ago".into()),
        turn_time: None,
        mode: None,
        folded: false,
        stack: None,
        dimmed: false,
        clay: false,
        own: false,
        scroll_end: false,
        picked: false,
        linked: false,
        about: None,
        side: Default::default(),
        scale: 1.0,
        branch: None,
        pane: Some(crate::chat::pane::WindowKind::Chat),
        rect: r(960.0, 121.0, 588.0, 186.0),
        body: Body::Thread {
            items: vec![
                user("Is that worth doing for v0?"),
                asst(
                    vec![s(
                        "Probably not. Restarts mid-request are rare and a denied request is easy to retry. I'd note it as a known limitation.",
                    )],
                    vec![],
                ),
            ],
            composer: compact("Reply on restart"),
        },
    };

    let per_tool = Win {
        id: 3,
        section: Some(4),
        kind: WinKind::Thread,
        title: "Per-tool timeouts".into(),
        meta: None,
        status: TabStatus::Writing,
        // Not in the mockup: a live turn shows its seconds after the pill.
        turn_time: Some("12s".into()),
        mode: None,
        folded: false,
        stack: None,
        dimmed: false,
        clay: false,
        own: false,
        scroll_end: false,
        picked: false,
        linked: false,
        about: None,
        side: Default::default(),
        scale: 1.0,
        branch: None,
        pane: Some(crate::chat::pane::WindowKind::Chat),
        rect: r(960.0, 338.0, 588.0, 187.0),
        body: Body::Thread {
            items: vec![
                // Scrolled: the top of this message is cut off in the mockup.
                asst(
                    vec![s(
                        "control_request already carries the tool name, so each pending entry can look up its own deadline. I'd keep one default and let a few tools override it.",
                    )],
                    vec![],
                ),
                tool("Edit", "src/settings.rs", Some("+22 −4")),
                Item::Assistant {
                    blocks: paragraph(vec![
                        s("Adding a "),
                        c("per_tool"),
                        s(
                            " map to PermissionSettings. A tool that isn't listed falls back to the default",
                        ),
                    ])
                    .into(),
                    attachments: vec![],
                    streaming: true,
                    after: Default::default(),
                },
            ],
            composer: compact("Reply on per-tool"),
        },
    };

    let diff = Win {
        id: 7,
        section: Some(5),
        kind: WinKind::Diff,
        title: "settings.rs".into(),
        meta: Some("+18 −2".into()),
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
        linked: false,
        about: None,
        side: Default::default(),
        scale: 1.0,
        branch: None,
        pane: None,
        rect: r(960.0, 624.0, 583.0, 171.0),
        body: Body::Diff {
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
    };

    let windows = vec![
        folded(
            4,
            1,
            WinKind::Pdf,
            "design-v0.pdf",
            "p. 4",
            Dot::None,
            r(110.0, 119.0, 221.0, 64.0),
        ),
        folded(
            5,
            1,
            WinKind::File,
            "Files",
            "3 changed",
            Dot::None,
            r(110.0, 191.0, 221.0, 64.0),
        ),
        folded(
            8,
            2,
            WinKind::Thread,
            ":set modal",
            "merged",
            Dot::Done,
            r(110.0, 324.0, 221.0, 64.0),
        ),
        folded(
            9,
            2,
            WinKind::Thread,
            "Hot-reload",
            "merged",
            Dot::Done,
            r(110.0, 396.0, 221.0, 64.0),
        ),
        folded(
            10,
            2,
            WinKind::Thread,
            "Fork storage",
            "done",
            Dot::Done,
            r(110.0, 468.0, 221.0, 64.0),
        ),
        folded(
            11,
            2,
            WinKind::Thread,
            "Tidy tree",
            "idle",
            Dot::Idle,
            r(110.0, 540.0, 221.0, 64.0),
        ),
        main,
        survive,
        per_tool,
        diff,
    ];

    let branch = |from_item, to_win| Link {
        kind: LinkKind::Branch,
        from_win: 1,
        from_item,
        from_attachment: None,
        to_win,
    };

    Scene {
        crumb: vec![
            crumb("clerse", false, false),
            crumb("Permission timeouts", false, true),
            crumb("main", true, false),
        ],
        sections: vec![
            sec(1, "Context", Some(2), r(96.0, 104.0, 249.0, 176.0)),
            sec(2, "Parked", Some(4), r(96.0, 311.0, 249.0, 304.0)),
            sec(3, "Main thread", None, r(364.0, 104.0, 547.0, 828.0)),
            sec(4, "Branches", Some(2), r(945.0, 104.0, 613.0, 444.0)),
            sec(5, "Changes", Some(1), r(945.0, 600.0, 613.0, 204.0)),
        ],
        windows,
        links: vec![
            // Lines leave the main window level with the top of these messages.
            // Order matters to the router: links that could take any lane keep this order, nearest the
            // source first. The mockup runs the attachment line between the two branch lines.
            branch(1, 2),
            Link {
                kind: LinkKind::Attachment,
                from_win: 1,
                from_item: 5,
                from_attachment: Some(0),
                to_win: 7,
            },
            branch(3, 3),
        ],
        selected: Some(1),
        views_lit: false,
        zoom_percent: 72,
        inbox: 1,
        minimap: true,
        sample_data: true,
        focus: false,
        expanded: None,
    }
}

/// Folder canvas: main thread, a stack of experiment folders, branches, Ideas, Context.
pub(super) fn canvas_2() -> Scene {
    let main = win(
        1,
        1,
        WinKind::Thread,
        "Permission timeouts",
        Some("4 min ago"),
        Dot::Waiting,
        r(114.0, 124.0, 503.0, 774.0),
        thread(main_items(closed_icons(), true), main_composer()),
    );
    let main = Win {
        pane: Some(crate::chat::pane::WindowKind::Chat),
        ..main
    };
    // Back to front. Animate and Force are covered by Tidy tree in the mockup; their bodies
    // are plausible filler (only the tabs show), Tidy tree's text is read from the PNG.
    let stack = |w: Win| Win {
        stack: Some(1),
        ..w
    };
    let animate = stack(win(
        2,
        2,
        WinKind::Thread,
        "Animate re-layout",
        Some("2 h ago"),
        Dot::Idle,
        r(686.0, 156.0, 466.0, 380.0),
        // Behind the front window of the stack: only its tab shows in canvas-2, so no body text.
        Body::Empty,
    ));
    let force = stack(win(
        3,
        2,
        WinKind::Thread,
        "Force layout",
        Some("3 h ago"),
        Dot::Idle,
        r(686.0, 196.0, 466.0, 340.0),
        Body::Empty,
    ));
    let tidy = stack(win(
        4,
        2,
        WinKind::Thread,
        "Tidy tree",
        None,
        Dot::Running,
        r(686.0, 232.0, 466.0, 304.0),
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
        5,
        3,
        WinKind::Thread,
        "Per-tool timeouts",
        Some("writing"),
        Dot::Running,
        r(686.0, 616.0, 467.0, 210.0),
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
        // Lines leave the main window level with the top of these replies.
        vec![branch(1, 1, 4), branch(1, 3, 5)],
    )
}

/// A board card: title tab plus the latest text and a status footer.
#[allow(clippy::too_many_arguments)]
fn card(
    id: WinId,
    section: SectionId,
    title: &str,
    dot: Dot,
    rect: Rect,
    spans: Vec<Span>,
    streaming: bool,
    foot: (&str, Option<&str>, Option<&str>, Option<&str>),
) -> Win {
    win(
        id,
        section,
        WinKind::Thread,
        title,
        None,
        dot,
        rect,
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

/// Board by state: Waiting on you / Running / Exploring / Done.
pub(super) fn canvas_3() -> Scene {
    let mut windows = vec![
        Win {
            pane: Some(crate::chat::pane::WindowKind::Chat),
            ..win(
                1,
                1,
                WinKind::Thread,
                "Permission timeouts",
                Some("4 min ago"),
                Dot::Waiting,
                r(110.0, 124.0, 475.0, 774.0),
                thread(main_items(closed_icons(), true), main_composer()),
            )
        },
        card(
            2,
            2,
            "Per-tool timeouts",
            Dot::Running,
            r(636.0, 116.0, 284.0, 144.0),
            vec![
                s("Adding a "),
                c("per_tool"),
                s(" map to PermissionSettings. A tool that isn't listed falls back to the default"),
            ],
            true,
            ("writing", None, Some("+22"), Some("−4")),
        ),
        card(
            3,
            2,
            "Tidy tree layout",
            Dot::Running,
            r(636.0, 306.0, 284.0, 123.0),
            vec![
                s("Running "),
                c("cargo test layout"),
                s(" after the contour walk change."),
            ],
            false,
            ("running 0:48", None, Some("+188"), Some("−22")),
        ),
        card(
            4,
            3,
            "Survive a daemon restart",
            Dot::Idle,
            r(968.0, 116.0, 284.0, 144.0),
            vec![s(
                "Probably not worth it for v0. Restarts mid-request are rare and a denied request is easy to retry.",
            )],
            false,
            ("1 h ago", Some("4 messages"), None, None),
        ),
        card(
            5,
            3,
            "Force-directed layout",
            Dot::Idle,
            r(968.0, 316.0, 284.0, 124.0),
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

/// Lanes: main on top, per-tool and restart lanes below; gutter lines on the left.
pub(super) fn canvas_4() -> Scene {
    use DiffKind::*;
    let main = win(
        1,
        1,
        WinKind::Thread,
        "Permission timeouts",
        Some("4 min ago"),
        Dot::Waiting,
        r(150.0, 110.0, 599.0, 460.0),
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
    // The mockup shows this thread scrolled to its last messages, with a scrollbar thumb.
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
        2,
        1,
        WinKind::Diff,
        "ipc.rs",
        Some("+24 −3"),
        Dot::None,
        r(800.0, 118.0, 560.0, 192.0),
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
            3,
            1,
            WinKind::Terminal,
            "cargo test permissions",
            Some("12 passed"),
            Dot::None,
            r(800.0, 340.0, 560.0, 46.0),
            Body::Empty,
        )
    };
    let per_tool = win(
        4,
        2,
        WinKind::Thread,
        "Per-tool timeouts",
        Some("writing"),
        Dot::Running,
        r(150.0, 636.0, 531.0, 146.0),
        thread(per_tool_items(false), compact("Reply on per-tool")),
    );
    // The mockup draws this lane's window about 10% smaller than a normal side window.
    let per_tool = Win {
        scale: 0.9,
        ..per_tool
    };
    let settings = win(
        5,
        2,
        WinKind::Diff,
        "settings.rs",
        Some("+22 −4"),
        Dot::None,
        r(800.0, 632.0, 560.0, 132.0),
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
        // Lane labels start at x 142 in the mockup, clear of the gutter lines at 112 and 126.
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
            // Branch lines leave the main window's left side at turns 1 and 2.
            branch(1, 1, 6),
            branch(1, 3, 4),
            attach(1, 3, Some(1), 2),
            attach(1, 3, Some(2), 3),
            // From the Edit tool line.
            attach(4, 1, None, 5),
        ],
    )
}

/// Focus stage: the main thread centred at full size, everything else dimmed.
pub(super) fn canvas_5() -> Scene {
    let dim = |w: Win| Win { dimmed: true, ..w };
    let mut windows = vec![Win {
        pane: Some(crate::chat::pane::WindowKind::Chat),
        ..win(
            1,
            3,
            WinKind::Thread,
            "Permission timeouts",
            Some("4 min ago"),
            Dot::Waiting,
            r(418.0, 128.0, 751.0, 768.0),
            thread(main_items(closed_icons(), true), main_composer()),
        )
    }];
    windows.push(dim(win(
        2,
        4,
        WinKind::Thread,
        "Survive a daemon restart",
        None,
        Dot::Idle,
        r(1250.0, 128.0, 294.0, 224.0),
        thread(survive_items(true), compact("Reply on restart")),
    )));
    // Mockup: the dimmed branch windows keep their frame size but their content is ~0.62 scale.
    windows[1].scale = 0.62;
    windows.push(dim(win(
        3,
        4,
        WinKind::Thread,
        "Per-tool timeouts",
        None,
        Dot::Running,
        r(1250.0, 392.0, 294.0, 224.0),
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

/// Canvas 1 with each permission mode in its head pill (C23u): its three chats are on auto, and the
/// diff window's place holds a fourth chat that bypasses approvals (the brick pill).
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

/// Beside the chat: a subagent's window and a background shell's.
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
                        mode: "normal".into(),
                        context_tokens: "9.2k".into(),
                        agents: 0,
                        context_fill: 0.1,
                        context: Box::new(sample_context()),
                        model: "Haiku 5.5".into(),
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
