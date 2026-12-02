//! The live Reader: `reader_scene` builds the scene from the model.

use super::*;

/// The Reader of the live model, plus what the view needs to map it back.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveReader {
    pub scene: ReaderScene,
    /// The thread shown (its head node, as on the canvas).
    pub win: WinId,
    /// Item showing `Model.selected`.
    pub cursor: Option<usize>,
    /// Item of the permission card that has the keys, when it is in this thread.
    pub card: Option<usize>,
    pub node_of_item: HashMap<(WinId, usize), NodeId>,
    pub win_of_node: HashMap<NodeId, WinId>,
}

/// The selected thread in read mode (V010-SPEC 8): its chain in the centre; left its btw items
/// and note Views, right its branches and other Views, each level with the reply it belongs to.
/// No subagents, no terminal. None when no thread is selected (no project, parked thread).
pub fn reader_scene(model: &Model, ui: &UiState, now_ms: i64, wide: bool) -> Option<LiveReader> {
    // The canvas derive gives the thread's items, composer and card, and the View and branch
    // windows exactly as the canvas draws them; but not dimmed by the canvas's `z` focus.
    let d = if ui.focus {
        let ui = UiState {
            focus: false,
            ..ui.clone()
        };
        derive(model, &ui, now_ms)
    } else {
        derive(model, ui, now_ms)
    };
    let win = d.scene.selected?;
    let w = d.scene.windows.iter().find(|w| w.id == win)?;
    let Body::Thread { items, composer } = &w.body else {
        return None;
    };
    let g = geometry(wide);
    let col_w = g.thread_w - 80.0;
    let item_x = g.thread_x + 21.0;
    // Fallback tops until the view has measured the messages (it places by measured tops).
    let fallback = |i: usize| Rect {
        x: item_x,
        y: (187.0 + 60.0 * i as f32).min(900.0),
        w: col_w,
        h: 50.0,
    };
    let first_reply = |node: NodeId| {
        (0..items.len()).find(|&i| {
            d.node_of_item.get(&(win, i)) == Some(&node)
                && matches!(items[i], Item::Assistant { .. })
        })
    };

    let node = |id: NodeId| model.index_of(id).map(|i| &model.nodes[i]);
    let in_thread: std::collections::HashSet<NodeId> = model
        .nodes
        .iter()
        .filter(|n| d.win_of_node.get(&n.id) == Some(&win))
        .map(|n| n.id)
        .collect();
    // Files this thread changed: edits that finished without error.
    let mut files = std::collections::BTreeSet::new();
    for n in model.nodes.iter().filter(|n| in_thread.contains(&n.id)) {
        for tc in &n.content.tools {
            if matches!(tc.name.as_str(), "Edit" | "Write" | "MultiEdit")
                && tc.result.is_some()
                && !tc.is_error
                && let Some(p) = tc.input.get("file_path").and_then(|v| v.as_str())
            {
                files.insert(p);
            }
        }
    }
    // An item sits level with its node's reply (its first item when it has no reply yet).
    let anchor_of = |n: NodeId| {
        first_reply(n)
            .or_else(|| (0..items.len()).find(|&i| d.node_of_item.get(&(win, i)) == Some(&n)))
    };
    let (mut left, mut right) = (vec![], vec![]);
    let mut icons: HashMap<usize, Vec<MarginIcon>> = HashMap::new();
    let mut put = |side: Rect, it: SideItem| {
        if let Some(a) = it.anchor {
            let at = icons.entry(a).or_default();
            at.push(MarginIcon {
                kind: it.kind,
                open: true,
                y: fallback(a).y + 14.0 + 29.0 * at.len() as f32,
            });
        }
        if side == g.left {
            left.push(it);
        } else {
            right.push(it);
        }
    };
    let item = |col: Rect, kind, title: String, h: f32, anchor, id: String, body| {
        let (x, w) = item_x_w(col);
        SideItem {
            kind,
            title,
            meta: None,
            dot: Dot::None,
            open: true,
            rect: Rect {
                x,
                y: col.y + COLUMN_PAD,
                w,
                h: h.min(col.h - 2.0 * COLUMN_PAD),
            },
            anchor,
            stack: None,
            front: true,
            tab: None,
            id: Some(id),
            body,
        }
    };

    // btw items (the daemon's `aside.*`) asked on this thread's messages, oldest first. Read
    // only: no "Ask on the side" box (V010 §8).
    let mut asides: Vec<_> = model
        .asides
        .iter()
        .filter(|a| a.node_id.is_some_and(|n| in_thread.contains(&n)))
        .collect();
    asides.sort_by_key(|a| a.id);
    for a in asides {
        let Some(anchor) = a.node_id.and_then(anchor_of) else {
            continue;
        };
        let streaming = a.status == clerse_protocol::NodeStatus::Streaming;
        let answer = match (&a.content.error, a.content.text.is_empty()) {
            (Some(e), true) => e.clone(),
            (_, true) => "…".into(),
            _ => a.content.text.clone(),
        };
        // ponytail: height from character counts (30 per bubble line, 36 per answer line), not
        // measured; a wrong guess pads or clips the card a little.
        let lines = |s: &str, per: usize| s.chars().count().div_ceil(per).max(1) as f32;
        let h = 86.0 + 19.0 * (lines(&a.question, 30) + lines(&answer, 36));
        let mut it = item(
            g.left,
            SideKind::Btw,
            "btw".into(),
            h,
            Some(anchor),
            format!("a{}", a.id),
            SideBody::Chat {
                bubbles: vec![
                    Bubble {
                        from_user: true,
                        text: a.question.clone(),
                    },
                    Bubble {
                        from_user: false,
                        text: answer,
                    },
                ],
            },
        );
        it.meta = Some(
            match (a.status, a.branch_node_id.is_some()) {
                (clerse_protocol::NodeStatus::Streaming, _) => "answering",
                (clerse_protocol::NodeStatus::Error, _) => "failed",
                // Short enough for a side item's tab ("not in context · branch" was cut to
                // "· branc", F verify4 W10); the same words as the btw history's tag.
                (_, true) => "→ branch",
                _ => "not in context",
            }
            .into(),
        );
        it.dot = if streaming { Dot::Running } else { Dot::None };
        put(g.left, it);
    }

    // Views made at this thread's messages, as the canvas draws them: notes on the left, the
    // rest on the right. Branches leaving this thread's messages on the right.
    let mut side_wins: Vec<(Rect, SideKind, &Win, NodeId)> = vec![];
    for w in &d.scene.windows {
        if let Some(vid) = crate::viewer::view_of_win(w.id) {
            let Some(v) = model.views.iter().find(|v| v.id == vid) else {
                continue;
            };
            let Some(n) = v.node_id.filter(|n| in_thread.contains(n)) else {
                continue;
            };
            let notes = v
                .tabs
                .iter()
                .all(|t| t.kind == clerse_protocol::ViewKind::Note);
            side_wins.push((if notes { g.left } else { g.right }, SideKind::View, w, n));
        } else if w.kind == WinKind::Thread
            && w.id != win
            && let Some(p) = node(w.id as NodeId).and_then(|n| n.parent_id)
            && in_thread.contains(&p)
        {
            side_wins.push((g.right, SideKind::Branch, w, p));
        }
    }
    for (col, kind, w, n) in side_wins {
        let Some(anchor) = anchor_of(n) else {
            continue;
        };
        let h = if w.folded { FOLDED_H } else { w.rect.h };
        let id = match kind {
            SideKind::Branch => format!("b{}", w.id),
            _ => format!("v{}", w.id),
        };
        let body = SideBody::Window(Box::new(w.clone()));
        put(
            col,
            item(col, kind, w.title.clone(), h, Some(anchor), id, body),
        );
    }

    // Column order = reply order (btws before Views at one reply).
    left.sort_by_key(|i| i.anchor);
    right.sort_by_key(|i| i.anchor);
    let reader_items = items
        .iter()
        .enumerate()
        .map(|(i, it)| ReaderItem {
            node: d.node_of_item.get(&(win, i)).copied(),
            item: match it {
                Item::Assistant {
                    blocks, streaming, ..
                } => Item::Assistant {
                    blocks: blocks.clone(),
                    attachments: vec![],
                    streaming: *streaming,
                },
                other => other.clone(),
            },
            rect: fallback(i),
            icons: icons.remove(&i).unwrap_or_default(),
        })
        .collect();
    let column = |label: &str, rect: Rect, items: Vec<SideItem>, hint: bool| SideColumn {
        label: label.into(),
        count: items.len() as u32,
        hint: hint.then(|| KeyHint {
            key: "e".into(),
            label: if wide { "narrow" } else { "widen" }.into(),
        }),
        rect,
        scroll: 0.0,
        content_h: rect.h,
        thumb: Thumb {
            x: rect.x + rect.w - 12.0,
            y: rect.y + 16.5,
            h: rect.h - 24.0,
        },
        groups: vec![SideGroup { label: None, items }],
    };
    let files = files.len();
    // Reading a branch: where it leaves its parent, counted in the parent's turns.
    let from = node(win as NodeId).and_then(|head| {
        let p = head.parent_id?;
        let pw = *d.win_of_node.get(&p)?;
        let mut turn = 0;
        let mut at = Some(p);
        while let Some(n) = at
            .and_then(node)
            .filter(|n| d.win_of_node.get(&n.id) == Some(&pw))
        {
            turn += usize::from(n.role == clerse_protocol::Role::User);
            at = n.parent_id;
        }
        Some(BranchFrom {
            turn: turn.max(1),
            parent: d
                .scene
                .windows
                .iter()
                .find(|w| w.id == pw)
                .map_or_else(|| "this chat".into(), |w| w.title.clone()),
            node: p,
        })
    });
    // The chat's collection (G2's Views panel rows), for the pinned button.
    let pins = crate::viewer::collection(model, crate::viewer::root(model, win as NodeId))
        .into_iter()
        .map(|r| PinRow {
            view: r.view,
            name: r.name,
            state: crate::viewer::state_word(r.state),
            open: r.state == clerse_protocol::ViewState::Open,
        })
        .collect();
    let (x, tw) = (g.thread_x, g.thread_w);
    let thread = ThreadPane {
        title: w.title.clone(),
        tab: Rect {
            x,
            y: 74.0,
            w: 354.0,
            h: 59.0,
        },
        rect: Rect {
            x,
            y: 132.0,
            w: tw,
            h: 832.0,
        },
        meta_y: 159.0,
        meta: ThreadMeta {
            branch: w.branch.clone().unwrap_or_default(),
            // Last activity ("4 min ago"), or how the last turn ended; the daemon keeps no
            // start. A live or waiting chat says so in `status` below instead.
            started: match &w.status {
                TabStatus::Idle(_) | TabStatus::Failed | TabStatus::Stopped => w.status.word(),
                _ => "",
            }
            .into(),
            files_changed: match files {
                0 => String::new(),
                1 => "1 file changed".into(),
                n => format!("{n} files changed"),
            },
            dot: match &w.status {
                TabStatus::Waiting => Dot::Waiting,
                s if s.live() => Dot::Running,
                _ => Dot::Idle,
            },
            status: match &w.status {
                TabStatus::Waiting => "Waiting on you",
                TabStatus::Thinking => "Thinking",
                TabStatus::Reading => "Reading",
                TabStatus::Running => "Running",
                TabStatus::Writing => "Writing",
                _ => "",
            }
            .into(),
        },
        // Minimise and un-expand both leave read mode (owner note, run 7); the Canvas glyph too.
        controls: [
            (ControlKind::Minimise, -55.0),
            (ControlKind::Canvas, -27.5),
            (ControlKind::Expand, 0.0),
        ]
        .into_iter()
        .map(|(kind, dx)| WindowControl {
            kind,
            x: x + tw - 10.5 + dx,
            y: 103.0,
        })
        .collect(),
        items: reader_items,
        from,
        margin_x: x + tw - 35.0,
        composer: composer.clone(),
        composer_rect: Rect {
            x: x + 15.0,
            y: 864.0,
            w: tw - 30.0,
            h: 84.0,
        },
    };
    let front = model.front_request();
    let card = (0..items.len()).find(|&i| {
        d.request_of_item.get(&(win, i)).map(String::as_str) == front && front.is_some()
    });
    let cursor = d.cursor.filter(|c| c.0 == win).map(|c| c.1);
    Some(LiveReader {
        scene: ReaderScene {
            crumb: d.scene.crumb.clone(),
            sample_data: false,
            inbox: model.permissions.len() as u32,
            view: RailView::Reader,
            thread,
            left: column("btw and notes", g.left, left, false),
            right: column("Branches and Views", g.right, right, true),
            pins,
            pins_open: model.collection_open,
        },
        win,
        cursor,
        card,
        node_of_item: d.node_of_item,
        win_of_node: d.win_of_node,
    })
}
