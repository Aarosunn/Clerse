//! Window builders: View windows, threads and their windows, tab status.

use super::*;

/// View `v` as a window: the tab strip names its tabs, the body is the shown tab's. The window
/// tab says "View" and how many tabs it holds; a minimised View is folded (drawn as tab + base).
pub(super) fn view_window(
    model: &Model,
    ui: &UiState,
    v: &clerse_protocol::View,
    rect: Rect,
) -> Win {
    let shown = shown_tab(ui, v);
    let (kind, _, mut body) = viewer::tab_window(model, &v.tabs[shown]);
    if v.tabs[shown].kind == clerse_protocol::ViewKind::Progress {
        body = viewer::progress_body(model, v, &v.tabs[shown]);
    }
    Win {
        id: viewer::view_win(v.id),
        section: None,
        kind,
        title: "View".into(),
        meta: Some(v.tabs.len().to_string()),
        status: TabStatus::None,
        turn_time: None,
        folded: v.state == clerse_protocol::ViewState::Minimised,
        stack: None,
        dimmed: false,
        scroll_end: false,
        picked: ui.view_sel == Some(v.id),
        linked: v.linked_id.is_some(),
        scale: 1.0,
        branch: None,
        rect,
        body,
        tabs: v
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| WinTab {
                id: viewer::tab_id(v.id, i),
                title: t.title.clone(),
                active: i == shown,
            })
            .collect(),
    }
}

/// Branch window height: tab, its items (estimated, at least three lines) and its composer
/// (the full one when selected), within 220..420; longer threads scroll inside the window.
/// ponytail: a character-count estimate, not a text measurement; off by a line or two only
/// changes how much scrolls.
pub(super) fn branch_height(w: &Win) -> f32 {
    // The selected tab (the tallest) plus the body's borders.
    const TAB: f32 = clerse_theme::tokens::TAB_SELECTED + 2.;
    const PAD: f32 = 27.; // list padding top and bottom
    const LINE: f32 = 18.;
    const CHARS_PER_LINE: usize = 70;
    const ITEM_GAP: f32 = 14.;
    const COMPOSER_FULL: f32 = 144.;
    const COMPOSER_COMPACT: f32 = 56.;
    let Body::Thread { items, composer } = &w.body else {
        return 220.;
    };
    let lines = |blocks: &[Block]| markdown::estimate_lines(blocks, CHARS_PER_LINE);
    let body: f32 = items
        .iter()
        .map(|it| {
            ITEM_GAP
                + match it {
                    Item::User(s) => lines(s) * LINE + 22.,
                    Item::Assistant { blocks, .. } => lines(blocks) * LINE,
                    Item::Tool(_) | Item::ToolsFolded(_) => 22.,
                    Item::ToolGroup(g) if g.open => 22. * (1 + g.rows.len()) as f32,
                    Item::ToolGroup(_) => 22.,
                    Item::Stopped(_)
                    | Item::Failed(_)
                    | Item::PlanNote { .. }
                    | Item::Description { .. } => 22.,
                    Item::Plan(p) => 30. + 22. * p.len() as f32,
                    Item::Permission(p) => {
                        170. + 20. * (p.preview.len() + (p.preview_more > 0) as usize) as f32
                    }
                }
        })
        .sum();
    let composer = match composer {
        Composer::Full { .. } => COMPOSER_FULL,
        _ => COMPOSER_COMPACT,
    };
    (TAB + PAD + body.max(3. * LINE) + composer).clamp(220., 420.)
}

pub(super) struct Ctx<'a> {
    pub(super) model: &'a Model,
    pub(super) ui: &'a UiState,
    pub(super) now_ms: i64,
    pub(super) selected_win: Option<WinId>,
}

pub(super) const ZERO: Rect = Rect {
    x: 0.,
    y: 0.,
    w: 0.,
    h: 0.,
};

pub(crate) struct Thread {
    pub(crate) head: NodeId,
    /// Indices into `Model::nodes`, head first.
    pub(crate) nodes: Vec<usize>,
}

/// Threads in tree order (see below).
pub(crate) fn threads(nodes: &[Node], fork_heads: &BTreeSet<NodeId>) -> Vec<Thread> {
    let index: HashMap<NodeId, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    // A fork head, or a re-ask (`resend_of`) of one: it starts a thread of its own.
    let is_fork = |n: &Node| {
        let mut cur = n;
        loop {
            if fork_heads.contains(&cur.id) {
                return true;
            }
            match cur.content.resend_of.and_then(|r| index.get(&r)) {
                Some(&i) => cur = &nodes[i],
                None => return false,
            }
        }
    };
    // The lowest-id non-fork child of each node: its continuation.
    let mut next: HashMap<NodeId, usize> = HashMap::new();
    // Re-asks of a node (retry, edit-and-resend), by the node they re-ask.
    let mut resends: HashMap<NodeId, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        let Some(p) = n.parent_id.filter(|p| index.contains_key(p)) else {
            continue;
        };
        if is_fork(n) {
            continue;
        }
        if let Some(r) = n.content.resend_of {
            resends.entry(r).or_default().push(i);
        }
        let e = next.entry(p).or_insert(i);
        if nodes[*e].id > n.id {
            *e = i;
        }
    }
    // The newest attempt takes the old one's place in the chain (ADR 0005). The replaced
    // attempts stay on the canvas as branches, not hidden: they ran tools.
    for e in next.values_mut() {
        while let Some(&j) = resends
            .get(&nodes[*e].id)
            .and_then(|v| v.iter().max_by_key(|&&j| nodes[j].id))
        {
            *e = j;
        }
    }
    // Heads that hang off each node (roots under None), lowest id first: `nodes` is preorder,
    // and preorder lists siblings by id.
    let mut forks: HashMap<Option<NodeId>, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        let p = n.parent_id.filter(|p| index.contains_key(p));
        if p.is_none_or(|p| next.get(&p) != Some(&i)) {
            forks.entry(p).or_default().push(i);
        }
    }
    // Thread-level preorder: a thread, then the threads forked from its chain, top to bottom.
    // (Node preorder would list a fork off an early message after the whole rest of the chain.)
    let mut out = vec![];
    let mut todo: Vec<usize> = forks
        .get(&None)
        .into_iter()
        .flatten()
        .rev()
        .copied()
        .collect();
    while let Some(h) = todo.pop() {
        let mut chain = vec![h];
        while let Some(&c) = next.get(&nodes[*chain.last().unwrap()].id) {
            chain.push(c);
        }
        for &i in chain.iter().rev() {
            todo.extend(forks.get(&Some(nodes[i].id)).into_iter().flatten().rev());
        }
        out.push(Thread {
            head: nodes[h].id,
            nodes: chain,
        });
    }
    out
}

/// A thread window (or the empty project's "New chat" when `head` is None). Fills the item maps.
pub(super) fn thread_win(
    ctx: &Ctx,
    d: &mut Derived,
    head: Option<NodeId>,
    chain: &[usize],
    rect: Rect,
) -> Win {
    let model = ctx.model;
    let id = head.map_or(EMPTY_WIN, |h| h as WinId);
    let nodes: Vec<&Node> = chain.iter().map(|&i| &model.nodes[i]).collect();
    let mut items = vec![];
    // A chat (a thread that starts at a root node) carries its metadata on that root.
    let chat_root = nodes.first().copied().filter(|n| n.parent_id.is_none());
    if let Some(root) = chat_root
        && let Some(text) = &root.content.description
    {
        d.node_of_item.insert((id, 0), root.id);
        items.push(Item::Description {
            text: text.clone(),
            by_agent: root.content.described_by == Some(Author::Agent),
        });
    }
    // The plan card (V010-SPEC 10) stands where the thread last used a Task tool and shows the
    // daemon's plan at the thread's tip (`Model::plan_at`); Task tool lines are not drawn.
    let plan_anchor = nodes
        .iter()
        .rev()
        .find(|n| n.content.tools.iter().any(|t| is_task_tool(&t.name)))
        .map(|n| n.id);
    let plan = plan_anchor
        .and(nodes.last())
        .and_then(|tip| model.plan_at(tip.id))
        .map(plan_steps)
        .filter(|s| !s.is_empty());
    for n in &nodes {
        let mut push = |items: &mut Vec<Item>, it: Item| {
            d.node_of_item.insert((id, items.len()), n.id);
            items.push(it);
        };
        match n.role {
            Role::User => {
                if !n.content.text.is_empty() {
                    let mut blocks = parsed(n.id, &n.content.text, false);
                    // What was attached rides on the bubble (refs from the daemon, not the bytes).
                    if !n.content.attachments.is_empty() {
                        let names: Vec<_> = n
                            .content
                            .attachments
                            .iter()
                            .map(|a| a.name.as_str())
                            .collect();
                        blocks.extend(markdown::paragraph(vec![markdown::Inline::plain(format!(
                            "Attached: {}",
                            names.join(", ")
                        ))]));
                    }
                    push(&mut items, Item::User(blocks));
                }
            }
            Role::Assistant => {
                let streaming = n.status == NodeStatus::Streaming;
                push(
                    &mut items,
                    Item::Assistant {
                        blocks: parsed(n.id, &n.content.text, streaming),
                        attachments: n
                            .content
                            .tools
                            .iter()
                            .filter_map(|t| attach_kind(&t.name))
                            .map(|kind| Attachment {
                                kind,
                                opens: None,
                                active: false,
                            })
                            .collect(),
                        streaming,
                    },
                );
                let mine: Vec<&PermissionRequest> = model
                    .permissions
                    .iter()
                    .filter(|r| Some(r.project_id) == model.project && r.node_id == n.id)
                    .collect();
                let plan = plan.as_deref().filter(|_| plan_anchor == Some(n.id));
                for it in tool_items(n, ctx.ui, plan, &mine, ctx.now_ms) {
                    push(&mut items, it);
                }
            }
        }
        if n.status == NodeStatus::Error {
            let it = if was_cancelled(n) {
                Item::Stopped(turn_ms(n).map(format_duration))
            } else {
                Item::Failed(failure_text(n))
            };
            push(&mut items, it);
        }
    }
    // Pending requests for this thread's nodes (current project only).
    let mut waiting = false;
    for req in &model.permissions {
        if Some(req.project_id) != model.project || !nodes.iter().any(|n| n.id == req.node_id) {
            continue;
        }
        waiting = true;
        d.node_of_item.insert((id, items.len()), req.node_id);
        d.request_of_item
            .insert((id, items.len()), req.request_id.clone());
        let front = model.front_request() == Some(req.request_id.as_str());
        items.push(Item::Permission(card(model, req, front, ctx.now_ms)));
    }

    // A branch (a thread forked from another) can be renamed; a root chat cannot.
    let key = TitleKey::Branch(id);
    if chain
        .first()
        .is_some_and(|&i| model.nodes[i].parent_id.is_some())
    {
        d.title_key.insert(id, key.clone());
    }
    if let Some(root) = chat_root {
        d.title_key.insert(id, TitleKey::Chat(root.id));
    }
    let stored = ctx
        .ui
        .titles
        .get(&key)
        .cloned()
        .or_else(|| chat_root.and_then(|n| n.content.title.clone()));
    // An empty branch is named like its slug ("branch"); only a chat starts as "New chat".
    let unnamed = if head.is_some() && chat_root.is_none() {
        slug("")
    } else {
        "New chat".to_string()
    };
    let title = stored.unwrap_or_else(|| {
        nodes
            .iter()
            .find(|n| n.role == Role::User && !n.content.text.trim().is_empty())
            .map_or(unnamed, |n| title_of(&n.content.text))
    });
    // Every chat's own chain is its "main" (rows = chats); a branch is named after its title.
    let branch = if head.is_none() || chat_root.is_some() {
        "main".to_string()
    } else {
        slug(&title)
    };
    let composer = if ctx.selected_win == Some(id) {
        // The daemon's snapshot at the end of the thread's last finished turn (exact total and
        // window); without one, the header-only meter from the last `result` event.
        let snapshot = nodes.iter().rev().find_map(|n| model.context.get(&n.id));
        let tokens = snapshot
            .map(|u| u.total_tokens)
            .or_else(|| head.and_then(|h| ctx.ui.context_tokens.get(&h)).copied());
        let window = snapshot.map_or(CONTEXT_MAX, |u| u.max_tokens as f64);
        Composer::Full {
            branch: branch.clone(),
            placeholder: "Reply, or press / for commands".into(),
            mode: match model.mode {
                Mode::Normal => "normal",
                Mode::Insert => "insert",
                Mode::Modal => "request",
                Mode::AddProject => "add-project",
            }
            .into(),
            context_tokens: tokens.map(format_tokens).unwrap_or_default(),
            context_fill: tokens.map_or(0., |t| (t as f64 / window).min(1.) as f32),
            context_rows: context_rows(snapshot, tokens),
            model: model.model_label().unwrap_or_else(|| "default".into()),
        }
    } else {
        Composer::Compact {
            placeholder: format!("Reply on {branch}"),
        }
    };
    Win {
        id,
        section: Some(layout::MAIN),
        kind: WinKind::Thread,
        title,
        meta: None,
        status: tab_status(&nodes, waiting, ctx.now_ms),
        // The daemon creates the reply node when the turn starts, so its age is the turn's.
        turn_time: nodes
            .iter()
            .find(|n| n.status == NodeStatus::Streaming)
            .map(|n| format_duration(ctx.now_ms - n.created_at)),
        folded: false,
        stack: None,
        dimmed: false,
        // Live threads grow at the bottom: show the newest part.
        scroll_end: true,
        picked: false,
        linked: false,
        tabs: vec![],
        scale: 1.0,
        branch: Some(branch),
        rect,
        body: Body::Thread { items, composer },
    }
}

/// What a chat's tab says. A pending request wins; a streaming node is one of the four live
/// states, guessed from what it holds so far; otherwise how the last node ended, or its age.
pub(super) fn tab_status(nodes: &[&Node], waiting: bool, now_ms: i64) -> TabStatus {
    if waiting {
        return TabStatus::Waiting;
    }
    if let Some(n) = nodes.iter().find(|n| n.status == NodeStatus::Streaming) {
        return match n.content.tools.last() {
            None if n.content.text.is_empty() => TabStatus::Thinking,
            Some(t) if t.result.is_none() => match t.name.as_str() {
                "Read" | "Grep" | "Glob" => TabStatus::Reading,
                _ => TabStatus::Running,
            },
            _ => TabStatus::Writing,
        };
    }
    match nodes.last() {
        Some(n) if n.status == NodeStatus::Error => {
            if was_cancelled(n) {
                TabStatus::Stopped
            } else {
                TabStatus::Failed
            }
        }
        Some(n) if n.status == NodeStatus::Draft && nodes.len() == 1 => TabStatus::None,
        Some(n) => TabStatus::Idle(relative_time(n.created_at, now_ms)),
        None => TabStatus::None,
    }
}
