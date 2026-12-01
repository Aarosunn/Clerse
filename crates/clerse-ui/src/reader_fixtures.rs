//! reading-1 and reading-2 as data, measured from design/reading/*.png (CSS px, 1600x1000).

use crate::fixtures::{crumbs, main_composer, main_items, perm_card, r};
use crate::reader::*;
use crate::scene::*;

pub fn load(name: &str) -> Option<ReaderScene> {
    match name {
        "reading-1" => Some(reading_1()),
        "reading-2" => Some(reading_2()),
        _ => None,
    }
}

fn icon(kind: SideKind, y: f32, open: bool) -> MarginIcon {
    MarginIcon { kind, open, y }
}

/// The main thread's seven items (no attachments on them) with measured rects and margin icons.
fn items(rects: [Rect; 7], icons: [Vec<MarginIcon>; 7]) -> Vec<ReaderItem> {
    let mut perm = Some(perm_card());
    main_items(vec![], true)
        .into_iter()
        .zip(rects)
        .zip(icons)
        .map(|((it, rect), icons)| ReaderItem {
            node: None,
            item: match it {
                Item::Assistant {
                    blocks, streaming, ..
                } => Item::Assistant {
                    blocks,
                    attachments: vec![],
                    streaming,
                },
                Item::Permission(_) => perm.take().unwrap(),
                other => other,
            },
            rect,
            icons,
        })
        .collect()
}

fn pane(x: f32, w: f32, rects: [Rect; 7], icons: [Vec<MarginIcon>; 7]) -> ThreadPane {
    // Controls re-measured: glyph centres 1028.5 and 1055.5 in reading-1 (pane right 1066).
    let (mx, cx) = (x + w - 35.0, x + w - 10.5);
    ThreadPane {
        title: "Permission timeouts".into(),
        tab: r(x, 74.0, 354.0, 59.0),
        rect: r(x, 132.0, w, 832.0),
        meta_y: 159.0,
        meta: ThreadMeta {
            branch: "main".into(),
            started: "started yesterday".into(),
            files_changed: "4 files changed".into(),
            dot: Dot::Waiting,
            status: "Waiting on you".into(),
        },
        controls: vec![
            WindowControl {
                kind: ControlKind::Canvas,
                x: cx - 27.5,
                y: 103.0,
            },
            WindowControl {
                kind: ControlKind::Expand,
                x: cx,
                y: 103.0,
            },
        ],
        items: items(rects, icons),
        from: None,
        margin_x: mx,
        composer: main_composer(),
        composer_rect: r(x + 15.0, 864.0, w - 30.0, 84.0),
    }
}

/// Icon rows in the margin: (item 1) chat + diff, (item 3) note, diff, terminal, diagram,
/// (item 5) note + diff. `y5` differs because reading-2 wraps the text further down.
fn margin(open: [bool; 8], y5: f32) -> [Vec<MarginIcon>; 7] {
    use SideKind::*;
    let ys = [285.0, 314.0, 462.0, 491.0, 522.0, 551.0, y5, y5 + 30.0];
    let ks = [Btw, Diff, Note, Diff, Terminal, Diagram, Note, Diff];
    let ic = |i: usize| icon(ks[i], ys[i], open[i]);
    [
        vec![],
        vec![ic(0), ic(1)],
        vec![],
        vec![ic(2), ic(3), ic(4), ic(5)],
        vec![],
        vec![ic(6), ic(7)],
        vec![],
    ]
}

fn bubble(from_user: bool, text: &str) -> Bubble {
    Bubble {
        from_user,
        text: text.into(),
    }
}

fn chat(q: &str, a: &str) -> SideBody {
    SideBody::Chat {
        bubbles: vec![bubble(true, q), bubble(false, a)],
    }
}

#[allow(clippy::too_many_arguments)]
fn side(
    kind: SideKind,
    title: &str,
    meta: Option<&str>,
    open: bool,
    rect: Rect,
    anchor: Option<usize>,
    body: SideBody,
) -> SideItem {
    SideItem {
        kind,
        title: title.into(),
        meta: meta.map(Into::into),
        dot: Dot::None,
        open,
        rect,
        anchor,
        stack: None,
        front: true,
        tab: None,
        id: None,
        body,
    }
}

fn folded(kind: SideKind, title: &str, meta: &str, rect: Rect, anchor: Option<usize>) -> SideItem {
    side(
        kind,
        title,
        Some(meta),
        false,
        rect,
        anchor,
        SideBody::Hidden,
    )
}

fn row(n: u32, text: &str, kind: DiffKind) -> DiffRow {
    DiffRow::Line(DiffLine {
        number: n,
        text: text.into(),
        kind,
    })
}

fn sec(t: &str) -> DiffRow {
    DiffRow::Section(t.into())
}

fn term(parts: &[(&str, TermStyle)]) -> Vec<TermSpan> {
    parts
        .iter()
        .map(|(t, s)| TermSpan {
            text: (*t).into(),
            style: *s,
        })
        .collect()
}

fn footer() -> TermFooter {
    TermFooter {
        exit: 0,
        took: "0.84 s".into(),
        turn: "turn 2".into(),
        action: "Rerun".into(),
    }
}

fn thumb_content(rect_h: f32, thumb_h: f32) -> f32 {
    (rect_h * 802.0 / thumb_h).round()
}

fn column(label: &str, count: u32, rect: Rect, thumb: Thumb, groups: Vec<SideGroup>) -> SideColumn {
    SideColumn {
        label: label.into(),
        count,
        hint: None,
        content_h: thumb_content(rect.h, thumb.h),
        rect,
        scroll: 0.0,
        thumb,
        groups,
    }
}

fn flat(items: Vec<SideItem>) -> Vec<SideGroup> {
    vec![SideGroup { label: None, items }]
}

use DiffKind::{Added as A, Context as C, Removed as D};
use TermStyle::{Bright, Dim, Normal, Ok as G};

/// The ipc.rs diff as far as reading-1 shows it (text cut at the column edge).
fn ipc_cut() -> SideBody {
    SideBody::Diff {
        nav: None,
        before: vec![
            row(110, "match ev {", C),
            row(111, "    ControlRequest(r) => {", C),
            row(112, "        deny(&r.id).await?;", D),
            row(113, "    }", C),
        ],
        after: vec![
            row(110, "match ev {", C),
            row(111, "    ControlRequest(r) => {", C),
            row(112, "        emit(&tx, &r).await", A),
            row(113, "        let rx = open(r);", A),
            row(114, "        spawn(decide(rx));", A),
            row(115, "    }", C),
        ],
    }
}

fn reading_1() -> ReaderScene {
    let rects = [
        r(467.0, 187.0, 540.0, 67.0),
        r(467.0, 270.0, 540.0, 78.0),
        r(467.0, 366.0, 540.0, 67.0),
        r(467.0, 447.0, 540.0, 52.0),
        r(467.0, 516.0, 540.0, 43.0),
        r(467.0, 575.0, 540.0, 52.0),
        r(467.0, 645.0, 540.0, 135.0),
    ];
    let left = vec![
        folded(
            SideKind::Pdf,
            "design-v0.pdf",
            "p. 4",
            r(110.0, 148.0, 282.0, 46.0),
            None,
        ),
        folded(
            SideKind::Files,
            "Files",
            "4 changed",
            r(110.0, 210.0, 282.0, 46.0),
            None,
        ),
        side(
            SideKind::Btw,
            "btw",
            Some("not in context"),
            true,
            r(110.0, 272.0, 282.0, 227.0),
            Some(1),
            chat(
                "What happens if the daemon restarts while a request is pending?",
                "The entry is lost and Claude sees its pipe close, which ends the turn.",
            ),
        ),
        side(
            SideKind::Note,
            "Note",
            Some("you"),
            true,
            r(110.0, 515.0, 282.0, 102.0),
            Some(3),
            SideBody::Note(
                "Check what Claude Code does on SIGTERM before we persist anything.".into(),
            ),
        ),
        side(
            SideKind::Note,
            "Note",
            Some("you"),
            true,
            r(110.0, 633.0, 282.0, 102.0),
            Some(5),
            SideBody::Note(
                "Clamp, don't reject: a typo in settings shouldn't stop the daemon.".into(),
            ),
        ),
        side(
            SideKind::Btw,
            "btw",
            Some("not in context"),
            true,
            // Runs past the column bottom; the visible part.
            r(110.0, 751.0, 282.0, 207.0),
            Some(6),
            chat(
                "Does clippy run in CI too?",
                "Not yet. The workflow only runs cargo test.",
            ),
        ),
    ];
    let right = vec![
        folded(
            SideKind::Diff,
            "permission_card.rs",
            "+96",
            r(1110.0, 270.0, 426.0, 46.0),
            Some(1),
        ),
        side(
            SideKind::Diff,
            "ipc.rs",
            Some("+24 −3"),
            true,
            r(1110.0, 447.0, 426.0, 192.0),
            Some(3),
            ipc_cut(),
        ),
        side(
            SideKind::Terminal,
            "cargo test permissions",
            Some("12 passed"),
            true,
            r(1110.0, 655.0, 426.0, 187.0),
            Some(3),
            SideBody::Terminal {
                lines: vec![
                    term(&[("running 12 tests", Dim)]),
                    term(&[
                        ("test permissions::denies_on_timeout .. ", Normal),
                        ("ok", G),
                    ]),
                    term(&[
                        ("test permissions::clamps_timeout ..... ", Normal),
                        ("ok", G),
                    ]),
                    term(&[("10 more passed", Dim)]),
                    term(&[
                        ("test result: ", Bright),
                        ("ok", G),
                        (". 12 passed", Bright),
                    ]),
                ],
                footer: footer(),
            },
        ),
        side(
            SideKind::Diff,
            "settings.rs",
            Some("+18 −2"),
            true,
            // Cut by the column bottom, and faded.
            r(1110.0, 859.0, 426.0, 99.0),
            Some(5),
            SideBody::Diff {
                nav: None,
                before: vec![
                    row(12, "pub struct PermissionSetting", C),
                    row(13, "    pub enabled: bool,", C),
                ],
                after: vec![
                    row(12, "pub struct PermissionSettin", C),
                    row(13, "    pub enabled: bool,", C),
                ],
            },
        ),
    ];
    ReaderScene {
        crumb: crumbs("Permission timeouts", "main"),
        sample_data: true,
        pins: vec![],
        pins_open: false,
        inbox: 1,
        view: RailView::Reader,
        thread: pane(446.0, 620.0, rects, margin([true; 8], 589.0)),
        left: column(
            "Context and notes",
            6,
            r(96.0, 132.0, 320.0, 826.0),
            Thumb {
                x: 404.0,
                y: 148.5,
                h: 753.0,
            },
            flat(left),
        ),
        right: column(
            "From this conversation",
            5,
            r(1096.0, 132.0, 464.0, 826.0),
            Thumb {
                x: 1548.0,
                y: 148.5,
                h: 566.0,
            },
            flat(right),
        ),
    }
}

fn tab(mut it: SideItem, stack: StackId, front: bool, x: f32, w: f32, y: f32) -> SideItem {
    it.stack = Some(stack);
    it.front = front;
    it.tab = Some(r(x, y, w, 35.0));
    it
}

fn reading_2() -> ReaderScene {
    let rects = [
        r(407.0, 187.0, 500.0, 67.0),
        r(407.0, 270.0, 500.0, 78.0),
        r(407.0, 366.0, 500.0, 65.0),
        r(407.0, 447.0, 500.0, 78.0),
        r(407.0, 542.0, 500.0, 43.0),
        r(407.0, 601.0, 500.0, 52.0),
        r(407.0, 670.0, 500.0, 136.0),
    ];
    let open = [true, false, false, true, true, false, false, false];
    let left = vec![
        folded(
            SideKind::Pdf,
            "design-v0.pdf",
            "p. 4",
            r(110.0, 148.0, 222.0, 46.0),
            None,
        ),
        folded(
            SideKind::Files,
            "Files",
            "4 changed",
            r(110.0, 210.0, 222.0, 46.0),
            None,
        ),
        side(
            SideKind::Btw,
            "btw",
            None,
            true,
            r(110.0, 272.0, 222.0, 246.0),
            Some(1),
            chat(
                "What happens if the daemon restarts mid-request?",
                "The entry is lost and the turn ends.",
            ),
        ),
        folded(
            SideKind::Note,
            "Note",
            "SIGTERM",
            r(110.0, 534.0, 222.0, 46.0),
            Some(3),
        ),
        folded(
            SideKind::Note,
            "Note",
            "clamp",
            r(110.0, 596.0, 222.0, 46.0),
            Some(5),
        ),
        folded(
            SideKind::Btw,
            "btw",
            "clippy in CI",
            r(110.0, 658.0, 222.0, 46.0),
            Some(6),
        ),
    ];

    let diff_full = SideBody::Diff {
        nav: Some(HunkNav {
            current: "Hunk 1 of 3".into(),
            chips: vec!["match ev".into(), "fn decide".into(), "fn deny".into()],
            keys: vec!["[".into(), "]".into()],
        }),
        before: vec![
            row(110, "match ev {", C),
            row(111, "    ControlRequest(r) => {", C),
            row(112, "        deny(&r.id).await?;", D),
            row(113, "    }", C),
            sec("fn decide"),
            row(96, "fn decide(rx: Rx) -> Decision {", C),
            row(97, "    rx.await.unwrap_or(Deny)", D),
            row(98, "}", C),
        ],
        after: vec![
            row(110, "match ev {", C),
            row(111, "    ControlRequest(r) => {", C),
            row(112, "        emit(&tx, &r).await;", A),
            row(113, "        let rx = open(r);", A),
            row(114, "        spawn(decide(rx));", A),
            row(115, "    }", C),
            sec("fn decide"),
            row(96, "fn decide(rx: Rx) -> Decision {", C),
            row(97, "    let limit = deadline();", A),
            // Cut at the column edge.
            row(98, "    match timeout(limit, rx).await", A),
            row(99, "        Ok(Ok(d)) => d,", A),
            row(100, "        _ => Deny(\"timed out\"),", A),
            row(101, "}", C),
        ],
    };
    let dstack = r(1010.0, 177.0, 526.0, 384.0);
    let diffs = vec![
        tab(
            side(
                SideKind::Diff,
                "ipc.rs",
                Some("+24 −3"),
                true,
                dstack,
                Some(3),
                diff_full,
            ),
            1,
            true,
            1010.0,
            160.0,
            177.0,
        ),
        tab(
            side(
                SideKind::Diff,
                "settings.rs",
                Some("+18 −2"),
                false,
                dstack,
                Some(5),
                SideBody::Hidden,
            ),
            1,
            false,
            1145.0,
            175.0,
            177.0,
        ),
        tab(
            // No meta is visible: the tab is clipped.
            side(
                SideKind::Diff,
                "permission_card.rs",
                None,
                false,
                dstack,
                Some(1),
                SideBody::Hidden,
            ),
            1,
            false,
            1317.0,
            205.0,
            177.0,
        ),
    ];

    let tstack = r(1010.0, 605.0, 526.0, 228.0);
    let line = |name: &str, dots: &str| {
        term(&[
            (&format!("test permissions::{name} {dots} "), Normal),
            ("ok", G),
        ])
    };
    let cargo_test = side(
        SideKind::Terminal,
        "cargo test",
        Some("12 passed"),
        true,
        tstack,
        Some(3),
        SideBody::Terminal {
            lines: vec![
                term(&[("running 12 tests", Dim)]),
                line("opens_pending_entry", "..."),
                line("answers_allow", "........"),
                line("answers_deny", "........."),
                line("denies_on_timeout", "...."),
                line("clamps_timeout", "......."),
                term(&[
                    ("test result: ", Bright),
                    ("ok", G),
                    (". 12 passed; 0 failed", Bright),
                ]),
            ],
            footer: footer(),
        },
    );
    let mut clippy = side(
        SideKind::Terminal,
        "cargo clippy",
        Some("needs approval"),
        false,
        tstack,
        Some(6),
        SideBody::Hidden,
    );
    clippy.dot = Dot::Waiting;
    let build = side(
        SideKind::Terminal,
        "cargo build",
        None,
        false,
        tstack,
        None,
        SideBody::Hidden,
    );
    let terms = vec![
        tab(cargo_test, 2, true, 1010.0, 205.0, 605.0),
        tab(clippy, 2, false, 1190.0, 225.0, 605.0),
        tab(build, 2, false, 1397.0, 148.0, 605.0),
    ];

    let diagram = side(
        SideKind::Diagram,
        "How a request flows",
        Some("made by Claude"),
        true,
        // Cut by the column bottom.
        r(1010.0, 878.0, 526.0, 80.0),
        None,
        SideBody::Diagram {
            labels: vec!["allow or deny".into()],
        },
    );
    let group = |label: &str, detail: &str, y: f32, items| SideGroup {
        label: Some(GroupLabel {
            label: label.into(),
            detail: detail.into(),
            x: 1014.0,
            y,
        }),
        items,
    };
    let mut right = column(
        "From this conversation",
        9,
        r(996.0, 132.0, 564.0, 826.0),
        Thumb {
            x: 1548.0,
            y: 148.5,
            h: 664.0,
        },
        vec![
            group("Changes", "3 files, +138 −8", 155.0, diffs),
            group("Terminal", "3 runs in this thread", 583.0, terms),
            group("Diagrams", "1", 855.0, vec![diagram]),
        ],
    );
    right.hint = Some(KeyHint {
        key: "e".into(),
        label: "narrow".into(),
    });
    ReaderScene {
        crumb: crumbs("Permission timeouts", "main"),
        sample_data: true,
        pins: vec![],
        pins_open: false,
        inbox: 1,
        view: RailView::Reader,
        thread: pane(386.0, 580.0, rects, margin(open, 615.0)),
        left: column(
            "Context and notes",
            6,
            r(96.0, 132.0, 260.0, 826.0),
            Thumb {
                x: 344.0,
                y: 148.5,
                h: 800.0,
            },
            flat(left),
        ),
        right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n_items(c: &SideColumn) -> usize {
        c.groups.iter().map(|g| g.items.len()).sum()
    }

    fn open_icons(s: &ReaderScene) -> Vec<(usize, SideKind)> {
        let mut v = vec![];
        for (i, it) in s.thread.items.iter().enumerate() {
            v.extend(it.icons.iter().filter(|m| m.open).map(|m| (i, m.kind)));
        }
        v
    }

    #[test]
    fn both_validate() {
        for n in crate::fixtures::READER {
            assert_eq!(load(n).expect(n).validate(), Ok(()), "{n}");
        }
        assert!(load("nope").is_none());
    }

    #[test]
    fn counts_match_labels_where_visible() {
        for n in ["reading-1", "reading-2"] {
            assert_eq!(n_items(&load(n).unwrap().left), 6, "{n}");
        }
        // The labels count more than the mockups show: 5 vs 4 (reading-1), 9 vs 7 (reading-2).
        let (a, b) = (load("reading-1").unwrap(), load("reading-2").unwrap());
        assert_eq!((a.right.count, n_items(&a.right)), (5, 4));
        assert_eq!((b.right.count, n_items(&b.right)), (9, 7));
    }

    #[test]
    fn open_margin_icons_match_the_mockups() {
        use SideKind::*;
        let a = load("reading-1").unwrap();
        assert_eq!(open_icons(&a).len(), 8, "every icon is lit in reading-1");
        let b = load("reading-2").unwrap();
        assert_eq!(open_icons(&b), [(1, Btw), (3, Diff), (3, Terminal)]);
    }

    #[test]
    fn reading_2_stacks_have_one_front() {
        let b = load("reading-2").unwrap();
        let fronts: Vec<_> = b
            .right
            .groups
            .iter()
            .flat_map(|g| &g.items)
            .filter(|i| i.front && i.stack.is_some())
            .map(|i| i.title.as_str())
            .collect();
        assert_eq!(fronts, ["ipc.rs", "cargo test"]);
    }

    /// `place` over each column's entries (anchors = the measured message tops) lands every
    /// entry where the mockup draws it. reading-2's folded notes sit a little above their
    /// messages in the mockup (it stacks them tight), hence the looser bound there.
    #[test]
    fn place_reproduces_both_mockups() {
        for (name, tol) in [("reading-1", 2.0), ("reading-2", 12.5)] {
            let s = load(name).unwrap();
            for col in [&s.left, &s.right] {
                let es = entries(col);
                let ask: Vec<Want> = es
                    .iter()
                    .map(|e| Want {
                        at: e.anchor().map(|a| s.thread.items[a].rect.y),
                        h: e.height(),
                        manual: false,
                    })
                    .collect();
                let tops = place(&ask, col.rect.y + COLUMN_PAD, SIDE_GAP, col.rect.h, None);
                for (t, e) in tops.iter().zip(&es) {
                    let want = e.scene_y();
                    assert!((t - want).abs() <= tol, "{name} {e:?}: {t} vs {want}");
                }
            }
        }
    }

    #[test]
    fn invalid_anchor_and_stacks_are_rejected() {
        let mut s = load("reading-2").unwrap();
        s.left.groups[0].items[2].anchor = Some(99);
        assert!(s.validate().is_err());
        let mut s = load("reading-2").unwrap();
        s.right.groups[0].items[1].front = true;
        assert!(s.validate().is_err());
    }
}
