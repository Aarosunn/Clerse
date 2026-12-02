//! The Inbox: pending requests and the request pane.

use super::*;

pub(super) fn inbox(
    cx: &Ctx,
    pending: &[&PermissionRequest],
    sel: Option<&PermissionRequest>,
    cur: bool,
) -> Inbox {
    let now = cx.live.now_ms;
    let count = |kind: Option<&str>| {
        waiting(cx.live, cx.s)
            .filter(|r| kind.is_none_or(|k| ask(r).kind == k))
            .count()
    };
    let filters = chips(cx.live, cx.s)
        .into_iter()
        .map(|(label, kind, glyph)| Chip {
            label: s(label),
            count: Some(count(kind) as u32),
            glyph,
            dropdown: false,
            selected: cx.s.ikind == kind,
        })
        .collect();
    let rows = pending
        .iter()
        .map(|r| {
            let a = ask(r);
            let (w, th) = cx.owner(r);
            let mut sub = w.map_or_else(
                || format!("workspace {}", r.project_id),
                |w| w.p.name.clone(),
            );
            if let Some(th) = th {
                sub = format!("{sub} / {}", th.title);
            }
            let left = secs_left(r, now);
            PendingRow {
                glyph: a.glyph,
                command: a.row,
                sub: format!("{sub}, {AGENT}"),
                left: format!("{}:{:02}", left / 60, left % 60),
                cursor: cur && sel.is_some_and(|x| x.request_id == r.request_id),
            }
        })
        .collect();
    // Held answers first: decided here, sent when their undo window ends.
    let decided: Vec<Decided> =
        cx.s.held
            .iter()
            .rev()
            .map(|h| Decided {
                verdict: match h.word {
                    "Allowed once" => Verdict::Allowed,
                    "Allowed always" => Verdict::Rule,
                    _ => Verdict::Denied,
                },
                word: s(h.word),
                command: ask(&h.request).row,
                workspace: Some(
                    cx.all
                        .iter()
                        .find(|w| w.p.id == h.request.project_id)
                        .map_or_else(|| s("—"), |w| w.p.name.clone()),
                ),
                time: s("u undo"),
            })
            .chain(decided_today(cx.live).map(|d| decided_row(cx, d, true)))
            .collect();
    let all = count(None);
    let empty = pending.is_empty().then(|| match cx.s.ikind {
        Some(k) if all > 0 => {
            let label = KINDS.iter().find(|x| x.1 == k).map_or(k, |x| x.0);
            let n = all;
            (
                format!("No {} waiting", label.to_lowercase()),
                format!(
                    "{} waiting under All.",
                    if n == 1 {
                        s("1 other request is")
                    } else {
                        format!("{n} other requests are")
                    }
                ),
            )
        }
        _ => (
            s("Nothing is waiting on you"),
            s("Permission requests from running chats appear here."),
        ),
    });
    Inbox {
        head: head("Waiting on you", pending.len()),
        filters,
        pending_label: s("Pending"),
        pending: rows,
        decided_head: head("Decided today", decided.len()),
        decided,
        decided_open: cx.s.decided_open,
        empty,
    }
}

pub(super) fn request_pane(cx: &Ctx, r: &PermissionRequest) -> RequestPane {
    let now = cx.live.now_ms;
    let a = ask(r);
    let (w, th) = cx.owner(r);
    let timeout = cx.live.timeout_secs.unwrap_or(TIMEOUT_DEFAULT).max(1);
    let left = secs_left(r, now);
    let said = th
        .and_then(|th| th.nodes.iter().find(|n| n.id == r.node_id))
        .map(|n| markdown::excerpt(&n.content.text, EXCERPT))
        .unwrap_or_default();
    let changes: Vec<FileRow> = th.map_or(vec![], |th| {
        th.tools()
            // Finished edits only: the one awaiting this approval has not changed anything.
            .filter(|(_, t)| attach_kind(&t.name) == Some(WinKind::Diff) && t.result.is_some())
            .map(|(_, t)| FileRow {
                name: str_of(&t.input, "file_path"),
                hint: None,
                ..file_row(t)
            })
            .collect()
    });
    let earlier: Vec<Decided> = th.map_or(vec![], |th| {
        cx.live
            .decided
            .iter()
            .filter(|d| th.nodes.iter().any(|n| n.id == d.request.node_id))
            .take(5)
            .map(|d| decided_row(cx, d, false))
            .collect()
    });
    let question = is_question(r);
    let first = if question {
        vec![btn("n", "Decline", BtnStyle::Ghost)]
    } else {
        vec![
            btn("y", "Allow once", BtnStyle::Raised),
            btn(
                "a",
                &format!("Always allow {}", r.tool_name),
                BtnStyle::Raised,
            ),
            btn("n", "Deny", BtnStyle::Ghost),
        ]
    };
    let mut rules = vec![RuleRow {
        glyph: Glyph::Clock,
        spans: vec![t(&format!(
            "Denied automatically when the time runs out ({timeout} s timeout)"
        ))],
    }];
    if question {
        rules.push(RuleRow {
            glyph: Glyph::Info,
            spans: vec![t("Pick an answer on the canvas: ↵ opens the chat")],
        });
    }
    RequestPane {
        path: vec![
            w.map_or_else(
                || format!("workspace {}", r.project_id),
                |w| w.p.name.clone(),
            ),
            th.map_or_else(|| s("chat"), |t| t.title.clone()),
        ],
        left: format!("{left} s left"),
        title: a.title,
        fraction: (left as f32 / timeout as f32).clamp(0.0, 1.0),
        command: a.command,
        said_label: s("Claude said"),
        said,
        changes_head: Head {
            label: s("Changes in this chat"),
            count: Some(changes.len() as u32),
            unit: Some(s(if changes.len() == 1 { "file" } else { "files" })),
        },
        changes,
        rules_label: s("Rules"),
        rules,
        buttons: vec![
            first,
            vec![
                btn("N", "Deny and tell Claude why", BtnStyle::Ghost),
                btn("↵", "Open chat", BtnStyle::Ghost),
            ],
        ],
        earlier_head: head("Earlier in this chat", earlier.len()),
        earlier,
        why: (cx.s.editing == Editing::Why).then(|| cx.s.text.clone()),
    }
}
