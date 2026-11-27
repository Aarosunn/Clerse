//! Canned scenes with the mockups' sample data, for `clerse --fixture <name>`.

use crate::scene::*;

pub fn names() -> &'static [&'static str] {
    &["canvas-1"]
}

/// Every valid `--fixture` name: scenes plus the theme gallery pages.
pub fn all_names() -> Vec<&'static str> {
    let mut v = names().to_vec();
    v.extend(GALLERY);
    v
}

const GALLERY: [&str; 2] = ["gallery", "gallery-menu"];

/// Theme gallery fixtures (drawn by `clerse_theme::gallery`, not a [`Scene`]): their page number.
pub fn gallery_page(name: &str) -> Option<usize> {
    GALLERY.iter().position(|g| *g == name)
}

pub fn load(name: &str) -> Option<Scene> {
    match name {
        "canvas-1" => Some(canvas_1()),
        _ => None,
    }
}

fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn s(text: &str) -> Span {
    Span {
        text: text.into(),
        code: false,
    }
}

fn c(text: &str) -> Span {
    Span {
        text: text.into(),
        code: true,
    }
}

fn user(t: &str) -> Item {
    Item::User(vec![s(t)])
}

fn asst(spans: Vec<Span>, attachments: Vec<Attachment>) -> Item {
    Item::Assistant {
        spans,
        attachments,
        streaming: false,
    }
}

fn att(kind: WinKind, opens: Option<WinId>, active: bool) -> Attachment {
    Attachment {
        kind,
        opens,
        active,
    }
}

fn compact(p: &str) -> Composer {
    Composer::Compact {
        placeholder: p.into(),
    }
}

fn folded(
    id: WinId,
    section: SectionId,
    kind: WinKind,
    title: &str,
    meta: &str,
    dot: Dot,
    rect: Rect,
) -> Win {
    Win {
        id,
        section: Some(section),
        kind,
        title: title.into(),
        meta: Some(meta.into()),
        dot,
        folded: true,
        rect,
        body: Body::Empty,
    }
}

fn dl(number: u32, text: &str, kind: DiffKind) -> DiffLine {
    DiffLine {
        number,
        text: text.into(),
        kind,
    }
}

fn canvas_1() -> Scene {
    let sec = |id, label: &str, count, rect| Section {
        id,
        label: label.into(),
        count,
        rect,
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
        Item::Permission(PermissionCard {
            title: "Allow Claude to run this command?".into(),
            command: "cargo clippy -p clerse-daemon -- -D warnings".into(),
            seconds_left: 41,
            options: vec![
                // The mockup shows keys 1/2/3; the product keys are y / a / n (spec wins).
                PermOption {
                    key: "y".into(),
                    label: "Allow once".into(),
                    primary: true,
                },
                PermOption {
                    key: "a".into(),
                    label: "Always allow clippy".into(),
                    primary: false,
                },
                PermOption {
                    key: "n".into(),
                    label: "Deny".into(),
                    primary: false,
                },
            ],
        }),
    ];

    let main = Win {
        id: 1,
        section: Some(3),
        kind: WinKind::Thread,
        title: "Permission timeouts".into(),
        meta: Some("4 min ago".into()),
        dot: Dot::Waiting,
        folded: false,
        rect: r(382.0, 124.0, 511.0, 773.0),
        body: Body::Thread {
            items: main_items,
            composer: Composer::Full {
                branch: "main".into(),
                placeholder: "Reply, or press / for commands".into(),
                mode: "normal".into(),
                continue_selected: true,
                context_tokens: "11.8k".into(),
                context_fill: 0.1,
                model: "Opus 5.5".into(),
            },
        },
    };

    let survive = Win {
        id: 2,
        section: Some(4),
        kind: WinKind::Thread,
        title: "Survive a daemon restart".into(),
        meta: Some("1 h ago".into()),
        dot: Dot::Idle,
        folded: false,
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
        meta: Some("writing".into()),
        dot: Dot::Running,
        folded: false,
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
                Item::ToolLine {
                    verb: "Edit".into(),
                    target: "src/settings.rs".into(),
                    stat: Some("+22 −4".into()),
                },
                Item::Assistant {
                    spans: vec![
                        s("Adding a "),
                        c("per_tool"),
                        s(
                            " map to PermissionSettings. A tool that isn't listed falls back to the default",
                        ),
                    ],
                    attachments: vec![],
                    streaming: true,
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
        dot: Dot::None,
        folded: false,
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
            r(110.0, 119.0, 221.0, 44.0),
        ),
        folded(
            5,
            1,
            WinKind::File,
            "Files",
            "3 changed",
            Dot::None,
            r(110.0, 175.0, 221.0, 44.0),
        ),
        folded(
            8,
            2,
            WinKind::Thread,
            ":set modal",
            "merged",
            Dot::Done,
            r(110.0, 324.0, 221.0, 45.0),
        ),
        folded(
            9,
            2,
            WinKind::Thread,
            "Hot-reload",
            "merged",
            Dot::Done,
            r(110.0, 380.0, 221.0, 45.0),
        ),
        folded(
            10,
            2,
            WinKind::Thread,
            "Fork storage",
            "done",
            Dot::Done,
            r(110.0, 436.0, 221.0, 45.0),
        ),
        folded(
            11,
            2,
            WinKind::Thread,
            "Tidy tree",
            "idle",
            Dot::Idle,
            r(110.0, 492.0, 221.0, 45.0),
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
            sec(1, "Context", Some(2), r(96.0, 104.0, 249.0, 149.0)),
            sec(2, "Parked", Some(4), r(96.0, 311.0, 249.0, 266.0)),
            sec(3, "Main thread", None, r(364.0, 104.0, 547.0, 828.0)),
            sec(4, "Branches", Some(2), r(945.0, 104.0, 613.0, 444.0)),
            sec(5, "Changes", Some(1), r(945.0, 600.0, 613.0, 204.0)),
        ],
        windows,
        links: vec![
            // Lines leave the main window level with the top of these messages.
            branch(1, 2),
            branch(3, 3),
            Link {
                kind: LinkKind::Attachment,
                from_win: 1,
                from_item: 5,
                from_attachment: Some(0),
                to_win: 7,
            },
        ],
        selected: Some(1),
        zoom_percent: 72,
        inbox: 1,
        minimap: true,
        sample_data: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_1_is_valid() {
        let s = load("canvas-1").unwrap();
        assert_eq!(s.validate(), Ok(()));
        assert_eq!(s.windows.len(), 10);
    }

    #[test]
    fn every_name_loads_and_validates() {
        for n in names() {
            assert_eq!(load(n).expect(n).validate(), Ok(()), "{n}");
        }
    }

    #[test]
    fn gallery_names_are_listed_and_map_to_pages() {
        assert_eq!(gallery_page("gallery"), Some(0));
        assert_eq!(gallery_page("gallery-menu"), Some(1));
        assert_eq!(gallery_page("canvas-1"), None);
        for n in ["canvas-1", "gallery", "gallery-menu"] {
            assert!(all_names().contains(&n), "{n}");
        }
    }

    #[test]
    fn unknown_name_is_none() {
        assert!(load("nope").is_none());
    }
}
